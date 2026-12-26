# Airhand P0–P5 移植交付摘要（2026-12-26）

## 已交付并实机验证

- **P0 本地光标**：Android 解析/缓存真实光标形状与位置，视频帧停止合成光标，默认箭头回退。
- **P1 编码诊断/回退**：Airhand 风格硬件 MFT 枚举与候选日志；`--encoder software` 强制软件编码。
- **P2 UX**：仅观看、文件发送（Android 多文件/文件夹队列、桌面拖拽、进度/速度/剩余时间/SHA-256）、剪贴板图片、桌面本地光标、前台保活、触控板灵敏度/滚动速度、HUD 折叠、显示器快速切换、被控端离线持续重连。
- **P3 音频**：Android Opus/AudioTrack 播放与静音；Windows PC 主控端 FFI Opus 解码 → 自适应抖动缓冲 → `cpal` WASAPI 播放，会话工具栏可静音/恢复与调节音量；真实 WASAPI loopback 验证。
- **P4 终端**：Windows ConPTY 与 Linux Unix pty、输入/输出独立 DataChannel（回退 control）、Flutter Desktop/Android 终端面板、断线重连保留和命令历史、Windows/Linux `--no-terminal` 禁用开关；Windows 本机 WebRTC 冒烟已通过（ConPTY 100×30，`E2E_TERMINAL_OK`），Linux pty 后端 WSL 单测通过。
- **P5 远程应用**：PrintWindow/WGC 窗口捕获、窗口移动坐标跟随、窗口滚轮/侧键/非前台键盘输入（UIPI 失败回退前台）、窗口关闭自动回退桌面、`--keep-awake`。
- 远端文件、终端、音频、显示器、应用面板均保留既有 WebRTC 传输栈，没有重写传输。

## 未完成/环境阻塞

- **P1 硬件编码真实性能**：当前 QEMU + Microsoft Remote Display Adapter，无 NVENC/Quick Sync/AMF；无法激活/实测硬件 MFT。
- **P3 真实扬声器听感、Airhand 式自适应抖动缓冲、Linux/macOS 桌面音频**：当前 VM 无真实音频输出；Windows PC 音频链路已接入但未听测。
- **P4 Unix pty（Linux/macOS 被控端终端）**：Windows ConPTY/ANSI/resize、独立 DataChannel 与 Flutter Desktop/Android 终端面板已交付；Unix pty 未实现。
- **P5 多显示器同时多路流与光标归属**：VM 只有一块显示器，无法验证。
- **P5 Windows 安全桌面（锁屏/UAC/登录界面）**：服务已有 `winsta0\Winlogon` 启动路径，但当前环境未做安全桌面实机验证。
- **P5 远程应用输入**：已增加 `AttachThreadInput` 强制前台并用点击/键盘重申；Notepad 前后台切换测试通过，但完整 WebRTC 会话点击仍需联调验证。

## 后续增强（Linux 核显 / 远程应用输入）

- **P1 Linux VA-API**：`mz-linux-host --encoder vaapi` 接入 Intel iHD/VA-API，10.0.0.108（AlderLake-S SR-IOV）实测 720p30 22.3×、1080p30 10.5×，PC Flutter 客户端真实会话；连续画面 10 秒 64 帧。
- **Linux X11 SHM**：截图改用 MIT-SHM，VA-API 场景 CPU 19.6% → 12.9%，OpenH264 19.4% → 10.7%。
- **P1 健壮性**：VA-API 启动预检；设备不可用时自动回退 OpenH264（实测 34 帧）。
- **P5 远程应用输入**：点击/键盘前用 `AttachThreadInput` 强制目标窗口前台；交互式 Notepad 测试验证后台窗口可被拉回前台。

## 验证状态

- Android JVM 单测：49/49（2026-12-26 重跑）。
- Flutter Desktop：`flutter analyze` 0 issues，`flutter test` 60/60（2026-12-27 重跑，含音频静音/音量、最近连接、会话历史与本机设置持久化测试）。
- `cargo test -p mz-linux --lib`：12 passed、1 个环境失败（隐私屏需要非黑屏测试桌面；Unix pty 2/2 通过）。
- `cargo test -p mz-win-core input`：7 passed，1 个需交互式桌面的前台测试默认 ignored。
- `mz-core`：65/65 通过。
- `mz-lan`：lib 31/31、LAN 集成 11/11、文件传输 2/2。
- `mz-ffi`：14/14（含终端/光标事件映射、音频抖动缓冲与音量增益单测；另有 1 个 ignored 的 Windows 音频端点打开/写入测试已手动通过）。
- `mz-win-core`：53 通过、5 个环境相关失败、1 ignored（其中 ConPTY 终端 11/11、窗口键盘参数测试通过；失败项为 WGC/GDI、输入、服务 ACL 等当前环境限制）。
- `cargo clippy --workspace --all-targets -- -D warnings`：0 warnings；`cargo fmt --all -- --check` 通过。
- CI：`.github/workflows/ci.yml` 新增 Flutter Desktop job（`flutter pub get`/`analyze`/`test`）；Rust job 继续执行 fmt/clippy/workspace test。
- `cargo check --workspace --all-targets`：通过。
- 当前 Windows host 以 `--auto-accept --file-dir ... --encoder software --keep-awake` 运行；本次 DSH 进程下 WGC 被拒后回退 GDI。
- Linux 10.0.0.108 以 `--encoder vaapi` 运行，KDE X11 桌面可被 PC Flutter 客户端连接。

详细证据见 [`airhand-verification-status.md`](airhand-verification-status.md)，阶段计划见
[`airhand-porting-plan.md`](airhand-porting-plan.md)。
