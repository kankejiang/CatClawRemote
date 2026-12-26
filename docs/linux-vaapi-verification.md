# Linux 核显 / VA-API H.264 编码验证（10.0.0.108）

日期：2026-12-26  
环境：Debian 13 LXC（10.0.0.108，PVE 宿主 10.0.0.100），Intel AlderLake-S GT1 核显（SR-IOV）

## 硬件与驱动

```text
00:02.0 VGA compatible controller: Intel Corporation AlderLake-S GT1 [8086:4680]
00:02.1 ... 00:02.7  VGA compatible controller (SR-IOV VF)
```

- 容器可见 `/dev/dri/renderD128`（root/render 可写）
- `vainfo` 使用 Intel iHD driver 25.2.3 / libva 2.22.0
- H.264 编码入口存在：

```text
VAProfileH264Main                : VAEntrypointEncSliceLP
VAProfileH264High                : VAEntrypointEncSliceLP
VAProfileH264ConstrainedBaseline : VAEntrypointEncSliceLP
```

## ffmpeg VA-API 测试

### 720p 合成画面

```bash
ffmpeg -vaapi_device /dev/dri/renderD128 \
  -f lavfi -i testsrc2=size=1280x720:rate=30 \
  -frames:v 300 -vf format=nv12,hwupload \
  -c:v h264_vaapi -b:v 4M -f null -
```

结果：`300 frames`，`speed=22.3x`（编码器本身远高于实时）。

### 1080p 合成画面

```bash
ffmpeg -vaapi_device /dev/dri/renderD128 \
  -f lavfi -i testsrc2=size=1920x1080:rate=30 \
  -frames:v 300 -vf format=nv12,hwupload \
  -c:v h264_vaapi -b:v 6M -f null -
```

结果：`300 frames`，`speed=10.5x`。

### Xvfb 桌面抓屏 + 硬件编码

```bash
ffmpeg -vaapi_device /dev/dri/renderD128 \
  -f x11grab -video_size 1280x720 -framerate 10 -i :96 -t 5 \
  -vf format=nv12,hwupload -c:v h264_vaapi -b:v 3M -f null -
```

结果：5 秒 50 帧，稳定 `10 fps`，`speed≈1x`（受 x11grab 10fps 采集限制）。

### 输出码流校验

720p / 4 Mbps / 2 秒输出到 `/tmp/mz-vaapi-test.h264`，`ffprobe`：

```text
codec_name=h264
profile=High
width=1280
height=720
pix_fmt=yuv420p
has_b_frames=0
level=31
```

编码速度 `21.7x`，码流约 1.18 MiB / 2 秒（4.8 Mbps）。

## 结论

- 该 SR-IOV 核显在 Linux 容器中可通过 `/dev/dri/renderD128` 使用 Intel iHD + VA-API 做 H.264 硬件编码。
- 720p/1080p 合成画面编码性能充足；Xvfb 桌面抓屏路径也正常。
- 当前 `mz-linux` 被控端仍使用 OpenH264 软件编码；后续可增加 VA-API 编码后端（例如通过 ffmpeg 子进程或 libavcodec/VA-API FFI），再用本机做真实 WebRTC 会话验证。
- Windows P1 硬件编码仍需带 GPU 的 Windows 环境；本机验证的是 Linux 侧核显能力。

## 与 mz-linux 集成（2026-12-26）

- `mz-linux-host` 已增加 `--encoder vaapi`，通过 ffmpeg `h264_vaapi` 子进程支持 VA-API 编码；默认仍为 OpenH264。
- 在 10.0.0.108 的 KDE `:0`（3200×1440，编码 1280×576）上用 PC Flutter 客户端建立真实 WebRTC 会话：
  - host 日志 `Linux H.264 视频轨已就绪 ... encoder="VA-API"`
  - 客户端显示远端 KDE 桌面（Konsole/Dolphin），Rust FFI 纹理正常
  - 截图见 `docs/screenshots/linux-vaapi/session.png`
- 关键帧：收到 PLI 后下一次编码前重启 ffmpeg 编码器，输出新的 SPS/PPS/IDR；已用 headless 控制器验证首帧解码成功。
- 连续画面：KDE 内 Konsole 持续刷新文本，10 秒会话收到 **64 帧**（HUD ≈7.0 fps、≈1.7 Mbps），H.264 硬件编码持续输出。
- 初始化健壮性：启动时执行 VA-API 预检；设备不可用时 host 回退 OpenH264。用 `MZ_VAAPI_DEVICE=/dev/dri/does-not-exist` 实测日志出现回退，控制器仍收到 34 帧 H.264。
- CPU 对比（同一 KDE 连续文本画面，10 秒会话，1280×576，host + ffmpeg 子进程合计）：
  - XGetImage 路径：VA-API 约 **19.6%**，OpenH264 约 **19.4%**
  - MIT-SHM 路径：VA-API 约 **12.9%**（44 帧），OpenH264 约 **10.7%**（66 帧）
- SHM 截图使总 CPU 明显下降；VA-API 仍略高于 OpenH264，因为 RGB→NV12 与 ffmpeg 管道转换占主导
- 回归：`cargo test -p mz-linux --lib` → **11/11 通过**（含 SHM/X11 剪贴板/隐私屏/VAAPI 切分用例）。
- 已知限制：动态码率更新不会在进程内生效；头部两帧存在固定延迟。
