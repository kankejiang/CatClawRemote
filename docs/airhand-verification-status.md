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
| P5 | 远程应用窗口捕获 | PrintWindow 与 WGC 均可用；Agent2API 1022×718 / 1008×711、记事本 638×430 捕获成功；窗口移动后坐标同步 |
| P5 | 远程应用窗口关闭回退 | 捕获期间关闭猫爪影视窗口，host 自动回退 1024×768 桌面并重建编码器，WebRTC 会话保持 |
| P5 | keep-awake | `powercfg /requests` 显示 `mz-host.exe` 持有 DISPLAY/SYSTEM 请求 |

## 未完成/受限

| 项目 | 状态 | 原因 |
| --- | --- | --- |
| P1 硬件 H.264 真实性能 | 未验证 | 当前 QEMU + Remote Display Adapter 无 NVENC/QSV/AMF；需真实 GPU |
| P1 硬件参数/B 帧/GOP 基准 | 未验证 | 同上 |
| P2 多会话标签页、桌面本地光标、剪贴板图片/拖拽 | 未实现 | 需要较大客户端重构或新协议 |
| P3 Flutter Desktop 音频、音画同步、麦克风 | 未实现 | 桌面端播放/回传链路未接入 |
| P4 ConPTY/ANSI/resize、独立 DataChannel、桌面终端 UI | 未实现 | 当前为管道终端 MVP；VM 嵌套控制台环境下 ConPTY 验证失败 |
| P5 多显示器同时多路流、光标归属 | 未实现 | 仅支持单路显示器切换；VM 只有一块屏 |
| P5 远程应用输入 | 部分 | WGC/PrintWindow 画面正常，窗口移动可跟随；已增加 `AttachThreadInput` 强制前台路径后再投递点击，并在远程应用键盘输入前重申目标窗口前台；手工测试中目标 Notepad 被第二个 Notepad 置前时，点击后目标窗口成功成为前台（`window_click_forces_foreground`）；仍需完整 WebRTC 会话点击验证 |
| P5 Windows 安全桌面（锁屏/UAC/登录界面） | 未验证 | 服务已有 `winsta0\Winlogon` 启动路径，但未在安全桌面实机验证 |

## 环境限制

- 开发 VM：QEMU、Microsoft Remote Display Adapter，无真实 GPU/硬件编码器。
- 只有一块显示器，无法验证多显示器归属/同时多路流。
- 无真实扬声器听感；音频仅通过 AudioTrack 统计与 WASAPI 帧计数验证。
- 远程桌面/锁屏切换会改变显示设备（`WinDisc`），WGC 可能回退 GDI 或失败；需要恢复活动控制台会话。
- `cargo test -p mz-win-core --lib` 在非交互/受限测试进程中会出现 WGC/GDI、服务 ACL、管道终端等环境相关失败；这些用例不代表产品路径回归。

## 最终集成快照（2026-12-26）

- host：`mz-host.exe` 由当前 `main` 构建，启动参数
  `--auto-accept --file-dir ... --encoder software --keep-awake`
- Android：debug APK 由当前 `main` 构建并安装；本轮设备离线，历史验证为 1024×768 画面可连
- Android JVM 单测：37/37（2026-12-26 重跑 `:app:testDebugUnitTest`）
- host 单测：42 通过、3 个环境相关失败、1 个需交互式桌面测试默认 ignored
- Linux：`mz-linux` 11/11；10.0.0.108 KDE + VA-API host 运行中

### 最终回归检查

- `cargo check -p mz-host -p mz-win-core`：通过
- 当前 Windows host 在本任务进程下 WGC 被拒，回退 GDI（2300×1080）；产品路径不依赖该测试进程
- host 日志确认 `远程会话已阻止系统休眠/熄屏`
- `git status`：工作区干净
