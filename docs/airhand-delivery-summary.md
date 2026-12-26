# Airhand P0–P5 移植交付摘要（2026-12-26）

## 已交付并实机验证

- **P0 本地光标**：Android 解析/缓存真实光标形状与位置，视频帧停止合成光标，默认箭头回退。
- **P1 编码诊断/回退**：Airhand 风格硬件 MFT 枚举与候选日志；`--encoder software` 强制软件编码。
- **P2 UX**：仅观看、文件发送（进度/速度/剩余时间/SHA-256）、前台保活、触控板灵敏度/滚动速度、HUD 折叠、显示器快速切换。
- **P3 Android 音频**：Opus 接收与 AudioTrack 播放；真实 WASAPI loopback 验证；静音/恢复。
- **P4 终端**：PowerShell 管道终端、断线重连保留、命令历史。
- **P5 远程应用**：PrintWindow/WGC 窗口捕获、窗口移动坐标跟随、窗口关闭自动回退桌面、`--keep-awake`。
- 远端文件、终端、音频、显示器、应用面板均保留既有 WebRTC 传输栈，没有重写传输。

## 未完成/环境阻塞

- **P1 硬件编码真实性能**：当前 QEMU + Microsoft Remote Display Adapter，无 NVENC/Quick Sync/AMF；无法激活/实测硬件 MFT。
- **P3 真实扬声器听感、Airhand 式自适应抖动缓冲、Flutter Desktop 音频**：当前 VM 无真实音频输出/桌面音频接入。
- **P4 ConPTY/ANSI/resize、独立终端 DataChannel、桌面终端 UI**：当前为管道终端 MVP；嵌套控制台环境 ConPTY 验证失败。
- **P5 多显示器同时多路流与光标归属**：VM 只有一块显示器，无法验证。
- **P5 Windows 安全桌面（锁屏/UAC/登录界面）**：服务已有 `winsta0\Winlogon` 启动路径，但当前环境未做安全桌面实机验证。
- **P5 远程应用输入**：已增加 `AttachThreadInput` 强制前台并用点击/键盘重申；Notepad 前后台切换测试通过，但完整 WebRTC 会话点击仍需联调验证。

## 后续增强（Linux 核显 / 远程应用输入）

- **P1 Linux VA-API**：`mz-linux-host --encoder vaapi` 接入 Intel iHD/VA-API，10.0.0.108（AlderLake-S SR-IOV）实测 720p30 22.3×、1080p30 10.5×，PC Flutter 客户端真实会话；连续画面 10 秒 64 帧。
- **Linux X11 SHM**：截图改用 MIT-SHM，VA-API 场景 CPU 19.6% → 12.9%，OpenH264 19.4% → 10.7%。
- **P1 健壮性**：VA-API 启动预检；设备不可用时自动回退 OpenH264（实测 34 帧）。
- **P5 远程应用输入**：点击/键盘前用 `AttachThreadInput` 强制目标窗口前台；交互式 Notepad 测试验证后台窗口可被拉回前台。

## 验证状态

- Android JVM 单测：37/37（2026-12-26 重跑）。
- `cargo test -p mz-linux --lib`：11/11。
- `cargo test -p mz-win-core input`：7 passed，1 个需交互式桌面的前台测试默认 ignored。
- `mz-core`：55 通过、10 个因受限测试进程无法写 `%TEMP%` 失败。
- `mz-win-core`：42 通过、3 个环境相关失败（WGC/GDI、服务 ACL、管道终端）。
- `cargo check -p mz-host -p mz-win-core`：通过。
- 当前 Windows host 以 `--auto-accept --file-dir ... --encoder software --keep-awake` 运行；本次 DSH 进程下 WGC 被拒后回退 GDI。
- Linux 10.0.0.108 以 `--encoder vaapi` 运行，KDE X11 桌面可被 PC Flutter 客户端连接。

详细证据见 [`airhand-verification-status.md`](airhand-verification-status.md)，阶段计划见
[`airhand-porting-plan.md`](airhand-porting-plan.md)。
