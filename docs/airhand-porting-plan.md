# Airhand → CatClawRemote 分阶段移植计划

参考仓库：[sqlpxc/airhand](https://github.com/sqlpxc/airhand)（MIT）。

CatClawRemote 保留 WebRTC（SRTP/DTLS）+ WSS 信令 + TURN 的现有传输栈，不整仓移植
Airhand 的 QUIC 链路；按“算法/交互/平台能力”逐项移植。

## 已完成

### 媒体送帧（2026-12-24）

见 [airhand-inspired-optimizations.md](airhand-inspired-optimizations.md)：静止画面跳帧、
不漂移调度、RTP 时间戳对齐、FFI 解码失败后的 PLI 恢复、访问单元缓冲区复用。

## P0：本地光标同步与绘制

目标：鼠标/触控板移动时，光标反馈不依赖视频帧率。

- [x] 协议新增 `cursor_mode`（主控 → 被控）、`cursor`、`cursor_shape`（被控 → 主控）
- [x] Windows 被控端读取 `GetCursorInfo`/`GetIconInfo` 光标形状与热点，按变化发送 RGBA/base64
- [x] 被控端在 `cursor_mode(local=true)` 下停止 WGC/GDI 视频帧内光标合成
- [x] Android 解析并缓存形状，在远端画面层按本地刷新率绘制真实光标；形状未到达时画默认箭头
- [x] Flutter Desktop 接入形状/位置叠加绘制（真实会话连接后发送 `cursor_mode(local=true)`，按热点/分辨率缩放绘制，系统指针隐藏）
- [ ] 多显示器时按光标所在画面归属（参考 Airhand `SharedCursor`）

## P1：Windows 硬件 H.264 编码

- 当前开发机限制：QEMU Standard PC + Microsoft Remote Display Adapter（`DVServerUMD`），没有
  NVENC / Quick Sync / AMF 物理编码器；硬件 MFT 只能验证枚举/失败回退，无法实测硬件编码性能。
- [x] 对齐 Airhand `client/src-tauri/src/host/encoder/mf.rs`：硬件 MFT 只按输出类型枚举（不再限定 NV12 输入），硬件枚举不再强制 `ASYNCMFT`，并记录候选/最终编码器
- [x] `--encoder auto|software` 选择策略（software 强制跳过硬件 MFT，便于驱动问题排查）
- [x] Linux 核显 VA-API 编码后端（`mz-linux-host --encoder vaapi`，ffmpeg h264_vaapi；Intel AlderLake-S SR-IOV 上已用 PC Flutter 客户端建立真实 H.264 会话）
- [ ] 修复 Quick Sync/AMF/NVENC 的 MFT 激活失败（当前 VM 无 GPU，需真实显卡机器验证）
- [ ] 校验低延迟、无 B 帧、CBR/缓冲/GOP 参数并补充硬件编码基准
- [ ] 视情况提供 HEVC/AV1 实验开关（不改变默认 H.264 兼容路径）

## P2：客户端 UX 与轻量功能

- [x] 仅观看模式（Android 底栏切换 + `watch_only` 协议，被控端拒绝输入/剪贴板）
- [x] Android → Windows 单文件发送（复用 `file` DataChannel、64KB 分块 + SHA-256；真实系统文件选择器路径已实测接收成功）
- [x] 文件发送实时速度/剩余时间显示
- [x] 会话期间前台服务保持网络，避免打开系统文件选择器时 MIUI 后台断网
- [x] 触控板光标灵敏度/双指滚动速度设置（0.5×–2.0×）
- [x] 被控端离线持续重连：快速重试 3 次后进入 10–30s 退避等待，会话页显示等待状态并可取消
- [ ] 多会话标签页/最近设备增强
- [x] 多显示器快速切换（不等同于同时多路流）
- [x] 最近连接持久化、单条删除与清空（仅地址/名称/时间，不保存连接码；Flutter Desktop `FileRecentConnectionStore`，操作前确认）
- [x] 会话历史持久化、搜索、单条删除与清空（设备/ID/系统/时长/延迟/状态，最多 20 条；Flutter Desktop `FileHistoryStore`，操作前确认）
- [x] 本机设置持久化与恢复默认值（画质/fps/解码/硬件加速/剪贴板/音频/自动重连/记住设备/音频音量，Flutter Desktop `FileSettingsStore`）
- [x] 剪贴板图片（Windows ↔ Android，JPEG ≤160KB，Android 通过 FileProvider 写入图片剪贴板）
- [x] 文件/文件夹批量选择与顺序发送（Android `OpenMultipleDocuments` / `OpenDocumentTree`，递归收集文件并显示剩余队列）
- [x] 桌面拖拽/多文件顺序发送（`desktop_drop` + FFI `sendFilesToHost` 队列，支持拖入文件夹）
- [x] Flutter Desktop 本地光标绘制（`cursor`/`cursor_shape` FFI 事件 + `NativeRemoteView` 叠加层）

## P3：音频播放与抖动缓冲

- [x] Android 协商 recvonly Opus 音频轨并由 WebRTC AudioTrack 自动播放（WebRTC 自带抖动缓冲；440Hz 测试音实测 AudioTrack 活跃）
- [x] 真实 WASAPI loopback 系统音频验证（VM 虚拟音频端点 44.1kHz → 48kHz Opus，Android AudioTrack 持续消费帧）
- [x] Android 远端音频静音/恢复（不中断音频轨）
- [x] Windows PC 主控端基础自适应抖动缓冲（80ms 目标、欠载增长、400ms 上限）
- [ ] 真机扬声器听感与 Airhand 式抖动缓冲参数调优
- [x] Windows PC 主控端音频输出：FFI 解码 Opus 后经 `cpal` WASAPI 播放 48kHz 立体声；会话工具栏静音/恢复与 0–100 音量；默认音频端点打开/写入 440Hz 测试音通过；无默认音频设备时只发送 info，不影响会话
- [ ] Linux/macOS 主控端音频输出、音画同步与麦克风回传
- [ ] 音画同步与麦克风回传

## P4：远程终端

- [x] Windows PowerShell 管道终端 MVP（`terminal_open/input/output/exit/close` 控制消息）
- [x] Android 终端面板（命令输入、输出滚动、复制、粘贴、清屏、关闭、仅观看模式拦截）
- [x] 终端跨主控重连保留：终端管理器在 host 进程内缓存 shell，断线期间输出暂存，重连后继续同一终端
- [x] Android 终端本地命令历史（最近 50 条，↑/↓ 回看）
- [x] Windows ConPTY 伪终端（ANSI/VT 输出、输入行编辑、`ResizePseudoConsole`；创建失败自动回退管道；现有纯文本 UI 在 host 侧过滤 ANSI）
- [x] 终端输入/输出独立 DataChannel：Android / Rust 主控端创建 `terminal` 通道，host 优先把 `terminal_output`/`terminal_opened`/`terminal_exit` 发到该通道，输入/关闭/尺寸也从该通道接收，未建立/关闭时回退 `control`；打开请求仍走 control 便于统一回执（`mz-lan` 集成测试与 Android 编译通过，端到端待真机）
- [x] Unix pty（Linux/macOS 被控端终端：`posix_openpt` + shell + resize + UTF-8 分片 + ANSI 过滤；WSL pty 2/2 单测通过，Linux X11 host 端到端待 Xvfb/实机）
- [x] 桌面端终端 UI（Flutter 终端面板：打开/输入/输出/清空/复制/关闭，经 FFI 使用 `terminal` DataChannel）
- [x] Windows/Linux 被控端 `--no-terminal` 禁用远程终端（terminal_open 直接返回拒绝，不启动 shell）

## P5：多显示器/远程应用/Windows 安全桌面

- [x] Android 显示器列表与单路热切换（`monitor_list` / `select_monitor`，重建 capture/encoder；VM 单显示器路径已实测）
- [x] 远程应用窗口捕获 MVP（`window_list` / `select_window`，PrintWindow + 窗口坐标输入映射；记事本窗口实测）
- [x] 远程应用窗口移动跟踪：每帧检查窗口矩形，变化时同步输入坐标映射
- [x] 窗口级 WGC 捕获（优先 WGC 客户区，失败回退 PrintWindow）
- [x] 远程应用窗口关闭/捕获失效时自动回退完整桌面，避免会话直接结束（已用猫爪影视窗口关闭实测）
- [x] 切换远程应用时调用 `BringWindowToTop` + `SetForegroundWindow`（Windows 前台锁/被其他窗口遮挡时仍可能无法点击）
- [x] 窗口模式鼠标/触摸输入改用 `PostMessage` 直接投递到目标窗口（规避前台遮挡；待继续验证 Chromium 窗口交互）
- [x] 窗口点击前投递 `WM_ACTIVATE`/`WM_SETFOCUS`（Notepad/Chromium 菜单点击仍未完全验证）
- [x] 窗口模式滚轮与鼠标 4/5 侧键直接投递到目标窗口（`WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL`/`WM_XBUTTON*`），不再回退全局输入
- [x] Android HUD 折叠/恢复，避免状态条遮挡远端窗口标题栏与顶部菜单
- [x] 非前台远程应用键盘输入：按目标线程焦点子窗口投递 `WM_KEYDOWN`/`WM_CHAR`，前台仍走 SendInput 以保留 IME 行为
- [ ] 前台锁/UIPI/管理员窗口遮挡场景增强
- [ ] 多显示器同时多路流与光标归属
- [ ] Windows 服务安全桌面（锁屏/UAC/登录界面）
- [ ] 虚拟显示器/不熄屏等平台能力
- [x] `--keep-awake`：host 运行期间阻止 Windows 休眠/显示器熄屏（`powercfg /requests` 可见 DISPLAY/SYSTEM 请求）

## 原则

- 先复用 Airhand 的算法、消息语义和 UI/UX，不整体替换传输栈。
- Airhand 代码为 MIT；改写时保留来源与许可说明。
- 每阶段必须补充单测/真实设备验证，再更新本文件状态。
