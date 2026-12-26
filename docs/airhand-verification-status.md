# Airhand 移植验证状态（截至 2026-12-26）

本文只记录**当前代码与实机验证事实**，阶段计划见 `docs/airhand-porting-plan.md`。

## 已验证

| 阶段 | 能力 | 证据 |
| --- | --- | --- |
| P0 | Android 本地光标模式 | 真机解析 `cursor/cursor_shape`，视频帧不再合成光标，形状未到达时回退箭头；Android 端已实机使用 |
| P1 | 编码器枚举/诊断 + 软件回退 | 日志记录候选/最终 MFT；VM 无 GPU 时选择 `H264 Encoder MFT`；`--encoder software` 强制跳过硬件 MFT |
| P1 | Linux 核显 VA-API 编码 | 10.0.0.108 Intel AlderLake-S（SR-IOV）iHD/VA-API：720p30 22.3×、1080p30 10.5×；`mz-linux-host --encoder vaapi` + Flutter 客户端真实会话；连续画面 10s 收到 64 帧；X11 SHM 后 CPU VAAPI 12.9% / OpenH264 10.7%；VA-API 设备不可用时自动回退 OpenH264（实测 34 帧） |
| P2 | 仅观看、文件发送、前台保活、灵敏度/滚动速度、HUD 折叠 | 文件选择器真实路径 37B + SHA-256 通过；打开系统选择器 40s 不断连；HUD 可折叠 |
| P2 | 显示器列表与热切换 | Android 列表显示当前显示器；切换时 host 重建捕获/编码器且会话不中断（VM 单显示器路径） |
| P3 | Android Opus 播放 | 440Hz 测试音下 AudioTrack 活跃；真实 WASAPI loopback 44.1kHz → 48kHz Opus，Android 持续消费帧 |
| P3 | Android 静音/恢复 | 底栏「声音/静音」，按钮状态与 toast 正常 |
| P4 | PowerShell 管道终端 + 重连保留 | 终端执行 `ping`，强制停止 App 8s 后重连可看到断线期间缓冲输出并继续命令 |
| P4 | 终端命令历史 | 最近 50 条，↑/↓ 回看，单测覆盖 |
| P4 | Windows ConPTY / ANSI / resize | `cargo test -p mz-win-core --lib terminal` 11/11：ConPTY 启动、PowerShell 命令与中文 UTF-8 输出、`ResizePseudoConsole(100×30)`、ANSI 过滤、后端上报、UTF-8 字符边界分片、管道回退和低层管道读写均通过；输出经 `TerminalManager` 过滤后再发送，本机纯文本终端面板不显示 ESC 序列 |
| P4 | 终端输入/输出独立 DataChannel | Android/Rust 主控端创建 `terminal` 通道，host 在 Answerer 暂存/转发并按 OnOpen 切换；输出与输入/关闭/尺寸均优先走该通道，未建立或关闭时回退 `control`，打开请求仍走 control；`mz-lan` 新增 `host_receives_terminal_datachannel` 集成测试通过，Android `:app:testDebugUnitTest` 通过，端到端待真机 |
| P4 | Flutter Desktop 终端面板 | 会话工具栏「终端」打开面板；`NativeSessionTransport` 新增 open/send/resize/close，FFI 解析 `terminal_opened`/`terminal_output`/`terminal_exit` 并轮询 `terminal` DataChannel；支持清空/复制输出；Flutter `flutter analyze` 0 issues、`flutter test` 60/60；Windows 被控端真实端到端待桌面构建验证 |
| P4 | 终端 WebRTC 真实冒烟 | `mz-lan/examples/terminal_smoke` 连接本机 `mz-host`，ConPTY 100×30 打开，经 control 发送 `echo E2E_TERMINAL_OK`，terminal DataChannel 收到输出与标记；见 `docs/screenshots/terminal-e2e/verification.txt`（2026-12-26） |
| P4 | Linux Unix pty | `mz-linux` 新增 `posix_openpt` PTY 后端（shell、输入、resize、读取线程、UTF-8 分片、ANSI 过滤）；WSL `cargo test -p mz-linux --lib terminal` 2/2 通过；Linux host 已接入 terminal_open/input/output/resize/close，并读取 `terminal` DataChannel 输入、优先在该通道回传输出；真实 X11 host 端到端待 Xvfb/实机 |
| P4 | 远程终端禁用开关 | Windows/Linux host `--no-terminal` 设置 `terminal_enabled=false`；terminal_open 直接返回 `terminal_exit` 拒绝且不启动 shell；Windows 本机 WebRTC 冒烟通过（`terminal disabled ok`，见 `docs/screenshots/terminal-e2e/no-terminal-verification.txt`）；Linux 编译通过 |
| P3 | Windows PC 主控端音频 | FFI 在 Windows 使用 `cpal` 优先选择 48kHz 立体声输出（默认设备不匹配时枚举支持配置），Opus 轨解码后经自适应抖动缓冲（80ms 目标/400ms 上限）播放；会话工具栏支持静音/恢复与 0–100 音量；无默认设备时只发 info 不崩溃；默认音频端点打开/写入 440Hz 测试音手动通过（ignored 测试），真实听感仍待人工确认；`cargo test -p mz-ffi` 14/14、clippy 通过 |
| P5 | 远程应用窗口捕获 | PrintWindow 与 WGC 均可用；Agent2API 1022×718 / 1008×711、记事本 638×430 捕获成功；窗口移动后坐标同步 |
| P5 | 远程应用窗口关闭回退 | 捕获期间关闭猫爪影视窗口，host 自动回退 1024×768 桌面并重建编码器，WebRTC 会话保持 |
| P5 | 远程应用滚轮/侧键 | 窗口模式 `Wheel` 映射为 `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL`，鼠标 4/5 键映射为 `WM_XBUTTON*`；`wheel_notches_map_to_windows_delta` 单测通过 |
| P5 | 非前台远程应用键盘 | 非前台目标窗口的 `Key` 事件经 `GetGUIThreadInfo` 定位焦点子窗口并投递 `WM_KEYDOWN`/`WM_CHAR`，前台仍走 SendInput；PostMessage 被 UIPI/权限拒绝时回退前台 SendInput；`window_key_lparam_marks_keyup_and_scan_code` 单测通过 |
| P5 | keep-awake | `powercfg /requests` 显示 `mz-host.exe` 持有 DISPLAY/SYSTEM 请求 |

| P2 | 最近连接持久化 | Flutter Desktop `FileRecentConnectionStore` 仅保存地址/名称/最后连接时间（不保存连接码）；损坏文件安全回退空列表；支持单条删除与确认后清空并同步落盘；Flutter 单测覆盖保存/读取/损坏回退/AppState 恢复/删除/清空 |
| P2 | 会话历史持久化 | Flutter Desktop `FileHistoryStore` 保存设备/ID/系统/时长/延迟/状态与 recordedAt，最多 20 条；加载时生成相对时间，损坏文件回退空列表；支持名称/地址搜索、单条删除与确认后清空并同步落盘；Flutter 单测覆盖保存/读取/损坏回退/AppState 恢复/过滤/删除/清空 |
| P2 | 本机设置持久化 | Flutter Desktop `FileSettingsStore` 保存画质/fps/解码/硬件加速/剪贴板/音频/自动重连/记住设备/音频音量；损坏文件回退默认值；支持确认后恢复默认设置并写回；Flutter 单测覆盖保存/读取/损坏回退/AppState 恢复/写回/恢复默认 |
## 未完成/受限

| 项目 | 状态 | 原因 |
| --- | --- | --- |
| P1 硬件 H.264 真实性能 | 未验证 | 当前 QEMU + Remote Display Adapter 无 NVENC/QSV/AMF；需真实 GPU |
| P1 硬件参数/B 帧/GOP 基准 | 未验证 | 同上 |
| P2 多会话标签页 | 未实现 | 需要较大客户端状态重构 |
| P2 文件/文件夹队列发送 | 已实现（编译验证） | Android 文件选择器支持多选和 `OpenDocumentTree` 文件夹递归收集，`pendingFiles` 队列逐个发送并在完成后自动继续；`fileQueueCount` 显示剩余数量，取消/断线清空队列；Android 单测通过，真机连续发送待验证 |
| P2 桌面拖拽/多文件发送 | 已实现（Flutter 测试） | Flutter Desktop 使用 `desktop_drop` 接收 OS 文件/文件夹拖拽，`sendFilesToHost` 按队列顺序调用 FFI；`flutter analyze` 0 issues，`flutter test` 60/60（新增批量队列、终端面板与本地光标测试） |
| P2 桌面本地光标 | 已实现（Flutter 测试） | 真实会话连接后发送 `cursor_mode(local=true)`；FFI 解析 `cursor`/`cursor_shape`，`NativeRemoteView` 按热点/分辨率缩放叠加 RGBA 光标并隐藏系统指针；`flutter test` 覆盖位置/可见性/形状；Windows 被控端真实端到端待桌面构建验证 |
| P2 被控端离线持续重连 | 已实现 | 断开后快速重连 3 次，仍失败则进入 10–30s 退避等待并在会话页显示「被控端离线，等待上线」，可取消；`reconnectDelay_fastPhaseThenOfflineWait`、`cancelWaitingForHost_returnsHomeAndClearsState` 单测通过 |
| P2 剪贴板图片 | 已实现（编译验证） | Windows `CF_DIB` 24/32bpp 读取/写入、JPEG 缩放与 160KB 上限、主机去回声；Android 读取本地图片 URI 并压缩发送，收到后通过 FileProvider URI 写入剪贴板；`clipboard_image_roundtrip`/`dib_roundtrip_preserves_rgb_pixels` 单测通过，设备端粘贴待验证 |
| P3 Flutter Desktop 音频、音画同步、麦克风 | 未实现 | 桌面端播放/回传链路未接入 |
| P4 Unix pty | 未实现 | Windows ConPTY/ANSI/resize、独立输入/输出通道与 Flutter Desktop/Android 终端面板已交付；Linux/macOS 被控端终端待后续 |
| P5 多显示器同时多路流、光标归属 | 未实现 | 仅支持单路显示器切换；VM 只有一块屏 |
| P5 远程应用输入 | 部分 | WGC/PrintWindow 画面正常，窗口移动可跟随；已增加 `AttachThreadInput` 强制前台路径后再投递点击，并在远程应用键盘输入前重申目标窗口前台；手工测试中目标 Notepad 被第二个 Notepad 置前时，点击后目标窗口成功成为前台（`window_click_forces_foreground`）；仍需完整 WebRTC 会话点击验证 |
| P5 Windows 安全桌面（锁屏/UAC/登录界面） | 未验证 | 服务已有 `winsta0\Winlogon` 启动路径，但未在安全桌面实机验证 |

## 环境限制

- 开发 VM：QEMU、Microsoft Remote Display Adapter，无真实 GPU/硬件编码器。
- 只有一块显示器，无法验证多显示器归属/同时多路流。
- 无真实扬声器听感；音频仅通过 AudioTrack 统计与 WASAPI 帧计数验证。
- 远程桌面/锁屏切换会改变显示设备（`WinDisc`），WGC 可能回退 GDI 或失败；需要恢复活动控制台会话。
- `cargo test -p mz-win-core --lib` 在非交互/受限测试进程中会出现 WGC/GDI、服务 ACL 等环境相关失败；这些用例不代表产品路径回归。

## 最终集成快照（2026-12-26）

- host：`mz-host.exe` 由当前 `main` 构建，启动参数
  `--auto-accept --file-dir ... --encoder software --keep-awake`
- Android：debug APK 由当前 `main` 构建并安装；本轮设备离线，历史验证为 1024×768 画面可连
- Android JVM 单测：49/49（2026-12-26 重跑 `:app:testDebugUnitTest`）
- host 单测：53 通过、5 个环境相关失败、1 个需交互式桌面测试默认 ignored（其中 ConPTY 终端 11/11 通过）
- `mz-ffi`：14/14（含终端/cursor 事件映射与音频 jitter buffer；另有 ignored 音频端点测试手动通过）
- Linux：`mz-linux` 12 passed / 1 个环境失败（隐私屏测试桌面为黑屏；Unix pty 2/2）；10.0.0.108 KDE + VA-API host 运行中
- 静态检查：`cargo clippy --workspace --all-targets -- -D warnings` 0 warnings；`cargo fmt --all -- --check` 通过
- Flutter Desktop：`flutter analyze` 0 issues，`flutter test` 60/60（Flutter 3.50.4 / Dart 3.14.4）
- CI：新增 Flutter Desktop job（Flutter 3.50.4，`pub get`/`analyze`/`test`）和 Linux Unix pty job（`cargo test -p mz-linux --lib terminal`），Rust job 保留 fmt/clippy/test

### 最终回归检查

- `cargo check -p mz-host -p mz-win-core`：通过
- 当前 Windows host 在本任务进程下 WGC 被拒，回退 GDI（2300×1080）；产品路径不依赖该测试进程
- host 日志确认 `远程会话已阻止系统休眠/熄屏`
- `git status`：工作区干净
