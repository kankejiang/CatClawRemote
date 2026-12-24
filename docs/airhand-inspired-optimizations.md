# 借鉴 Airhand 的主机侧送帧优化（2026-12-24）

参考项目：[sqlpxc/airhand](https://github.com/sqlpxc/airhand)（MIT）——其
`docs/architecture.zh-CN.md` 的「画面」「帧流与参考帧失效」两节，以及
`client/src-tauri/src/host/pace.rs`、`crates/airhand-link/src/flow.rs` 等实现。

Airhand 的关键做法包括：只在画面变化时产生帧、按画面时间而不是处理完成时间节流、静止后
补画质、用长期参考帧从丢帧中恢复、QUIC 每帧一条流 + 在途字节上限 + 慢网跳帧、硬件编解码
优先与 AV1/HEVC/H.264 协商、本地绘制光标。

本轮只采纳与猫爪远程现有 **WebRTC（webrtc-rs）传输兼容、风险低** 的送帧/恢复思路，
不更换传输、不新增依赖、不改协议。

## 背景（改动前的问题）

- Windows / Linux 被控端的 H.264 分支每个 tick 都会做：
  `capture → scale_down → crop_to_multiple_of_16 → RGB→NV12 → MF/OpenH264 encode → write_h264`，
  即使屏幕内容完全没变；JPEG over DataChannel 回退路径也是如此。
- Windows 主循环把下一拍设为 `Instant::now() + frame_interval`（在 tick 开头），处理耗时被
  算进周期，实际帧率低于设定帧率，高负载时会越来越慢。
- 桌面端 FFI（`mz-ffi`）的 H.264 解码循环只在解出第一帧之前发 PLI；此后解码报错只记
  `debug` 日志，不再向被控端请求关键帧。
- FFI 每帧用 `std::mem::take` 分配新的访问单元缓冲区。

## 本轮改动

### 1. 静止画面跳过缩放 / 编码 / 发送

- 新文件 `crates/mz-lan/src/frame_flow.rs`，新增 `FrameDeduper`：只记住**最近一次成功
  写入视频轨的完整 RGB 捕获帧**；相同（逐字节相等）的下一帧直接 `continue`，跳过
  `scale_down`、`crop_to_multiple_of_16`、RGB→NV12、编码器与 `write_h264`。
- 只在 `write_h264` / JPEG 分块发送**成功之后**才 `mark_sent(full)`；`encoded.is_empty()`
  或写入失败不会更新基准，下一拍会重试。
- 收到 RTCP PLI/FIR 时 `encoder.request_key_frame()` 并且 `force_next_frame = true`：
  即使画面静止也强制重编码并发送一帧 IDR（否则对端丢包后永远等不到可解码的帧）。
- `Config` 触发重建编码器时 `frame_dedupe.reset()` + `force_next_frame = true`：新编码器
  从关键帧重新开始。
- JPEG over DataChannel 回退路径也使用同一判断；静止后每 **5 秒**补发一帧，维持
  `frame_ack` 看门狗（15 秒）并让对端有刷新。首帧、变化帧照常发送。
- 改动位置：`crates/mz-win-core/src/host.rs`、`crates/mz-linux/src/host.rs` 的
  `handle_session` H.264 与 JPEG 两个分支。

### 2. 不漂移的帧调度

- `frame_flow::next_frame_deadline(previous, interval, now)`：以上一拍的计划时刻为基准
  `previous + interval` 推进；只有已经落后（`<= now`）时才改成 `now + interval`，即
  **跳过错过的槽位而不是连续补帧（burst）**。
- Windows 主循环的 `next_frame_at` 改用它（tokio `sleep_until`）；Linux 原来已使用
  `tokio::time::interval` + `MissedTickBehavior::Skip`，未改。
- Windows 收到 `Config` 后同时把 `next_frame_at` 重置为 `now + 新帧间隔`。

### 3. 跳帧后的 RTP 时间戳与真实时间对齐

- `webrtc-rs` 的 `TrackLocalStaticSample::write_sample` 用 `Sample.duration` 累加 RTP
  时间戳。原来固定传 `1000 / fps`，跳过静止帧后时间戳会落后于墙上时钟。
- 现在传「距上一次成功写入样本的真实间隔」（首帧用 `frame_interval`，至少 1ms）。
  接收端的抖动缓冲/音画同步换算不会因静态画面把后续帧当成过期帧。
- 这只影响 H.264 视频轨，与发送与否（静止跳过）独立。

### 4. 桌面 FFI：解码失败后请求关键帧（PLI）恢复

- `crates/mz-ffi/src/api.rs::video_track_loop`：`decode_access_unit` 返回 `Err` 时（丢包 /
  参考帧缺失 / 花屏后连续 P 帧解不出来）向被控端写 RTCP PLI，并做 **500ms 限频**。
- 之前逻辑只在 `decoded_any == false`（第一帧前）每 2 秒补发 PLI；第一帧解出后再出错
  不会请求关键帧。这一条对应 Airhand「丢帧后从参考帧/关键帧恢复」的兜底部分。
- 首帧前的 2 秒 PLI ticker 仍保留，并同步更新限频时间戳。

### 5. 访问单元缓冲区复用

- 同一个 `video_track_loop` 中，码流访问单元从「每帧 `std::mem::take` 一个新 `Vec`」改成
  `access_unit.clear()` 复用容量（解码结束后再清空，引用期安全）。

## 验证记录（本机，2026-12-24）

本机 Visual Studio MSVC 安装缺 x64 头文件/库（`vcruntime.h`、`msvcrt.lib`），因此本轮用
GNU-host Rust `1.100.1` + WinLibs MinGW 64（UCRT，gcc 16.1）做类型检查和单元测试；
rustup 官方源下载卡住，使用 rsproxy.cn 镜像。本轮构建在仓库内生成了 `target/` 目录
（已在 `.gitignore`）。

| 命令 | 结果 |
| --- | --- |
| `cargo test -p mz-core --lib` | 65 passed |
| `cargo test -p mz-lan --lib` | **31 passed**（改前 27，新增 4 个 `frame_flow` 单测） |
| `cargo test -p mz-win-core --lib` | 36 passed，5 failed（与改动前**完全相同**的 5 个环境性失败） |
| `cargo test -p mz-linux --lib` | 9 passed（无 DISPLAY 时 X11 相关用例提前返回；含 OpenH264 编解码与动态码率用例） |
| `cargo test -p mz-ffi --lib` | **10 passed**（含真实本地 HostRuntime 的 H.264 视频轨解码到 RGBA 用例） |
| `cargo check -p mz-ffi --lib` | 通过 |
| `cargo check -p mz-linux --lib` | 通过（Windows 上也能通过类型检查） |
| `cargo check --workspace --all-targets` | 通过 |
| `cargo clippy -p mz-lan -p mz-win-core -p mz-linux -p mz-ffi --lib -- -D warnings` | 通过 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 通过（顺手修了 `mz-linux` 4 处既有 clippy lint：`h264.rs` 的 `width <= 0 || height <= 0` → `== 0`，`x11.rs` 的 `1 \| 2 \| 3` → `1..=3` 以及测试里两处多余的 `as u8` / `as u32`） |

5 个既有失败（改动前基线也同样失败，非本轮回归）：

- `capture::tests::captures_screen_with_preferred_backend`（本机无可用交互桌面）
- `h264::tests::encodes_annexb_h264_with_sps_pps_and_idr`、
  `h264::tests::request_key_frame_forces_idr`、
  `h264::tests::set_bitrate_updates_target_and_keeps_encoding`（Media Foundation 编码
  返回 `0x8000FFFF`）
- `input::tests::mouse_move_updates_cursor_position`

新增的 4 个单测在 `crates/mz-lan/src/frame_flow.rs`：调度不漂移、落后跳槽、相同画面跳过
+ `reset` 强制重发、发送失败不更新基准。

## 尚未做 / 后续建议

- 未做真实 Windows 桌面 / Linux X11 被控端 + Android / Flutter 主控的端到端性能测量
  （本机缺交互桌面与可用 MF 编码器）。建议在真实环境对比静态桌面下的 CPU、发送字节数，
  以及动态场景的帧率/延迟有没有回退。
- 「静止 200ms 后再补几帧画质」未采纳：需逐编码器验证重复编码同一帧的输出是否有意义。
- 「长期参考帧恢复（LTR）」「每帧一条 QUIC 流」「在途字节上限 / 慢网跳帧」「AV1/HEVC
  协商」「GPU 零拷贝」「本地光标形状同步」「浏览器控制台」等是 Airhand 更大层面的设计，
  与 WebRTC / 现有编码器集成成本较高，留待后续专项。
- `AdaptiveBitrate` 的 GCC/RR 策略本轮未改。
