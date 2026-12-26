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
- [ ] Flutter Desktop 接入形状/位置叠加绘制（当前仍不发送 `cursor_mode`，使用帧内光标回退）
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
- [ ] 多会话标签页/最近设备/被控端上线自动重连
- [x] 多显示器快速切换（不等同于同时多路流）
- [ ] 剪贴板图片、文件/文件夹拖拽
- [ ] Flutter Desktop 本地光标绘制

## P3：音频播放与抖动缓冲

- [x] Android 协商 recvonly Opus 音频轨并由 WebRTC AudioTrack 自动播放（WebRTC 自带抖动缓冲；440Hz 测试音实测 AudioTrack 活跃）
- [x] 真实 WASAPI loopback 系统音频验证（VM 虚拟音频端点 44.1kHz → 48kHz Opus，Android AudioTrack 持续消费帧）
- [x] Android 远端音频静音/恢复（不中断音频轨）
- [ ] 真机扬声器听感与 Airhand 式自适应抖动缓冲参数调优
- [ ] Flutter Desktop 音频输出
- [ ] 音画同步与麦克风回传

## P4：远程终端

- [x] Windows PowerShell 管道终端 MVP（`terminal_open/input/output/exit/close` 控制消息）
- [x] Android 终端面板（命令输入、输出滚动、清屏、关闭、仅观看模式拦截）
- [x] 终端跨主控重连保留：终端管理器在 host 进程内缓存 shell，断线期间输出暂存，重连后继续同一终端
- [x] Android 终端本地命令历史（最近 50 条，↑/↓ 回看）
- [ ] Windows ConPTY / Unix pty（真正的终端、ANSI 行编辑与 resize）
- [ ] 终端独立 DataChannel、断线重连与桌面端终端 UI

## P5：多显示器/远程应用/Windows 安全桌面

- [x] Android 显示器列表与单路热切换（`monitor_list` / `select_monitor`，重建 capture/encoder；VM 单显示器路径已实测）
- [x] 远程应用窗口捕获 MVP（`window_list` / `select_window`，PrintWindow + 窗口坐标输入映射；记事本窗口实测）
- [x] 远程应用窗口移动跟踪：每帧检查窗口矩形，变化时同步输入坐标映射
- [x] 窗口级 WGC 捕获（优先 WGC 客户区，失败回退 PrintWindow）
- [x] 远程应用窗口关闭/捕获失效时自动回退完整桌面，避免会话直接结束（已用猫爪影视窗口关闭实测）
- [x] 切换远程应用时调用 `BringWindowToTop` + `SetForegroundWindow`（Windows 前台锁/被其他窗口遮挡时仍可能无法点击）
- [x] 窗口模式鼠标/触摸输入改用 `PostMessage` 直接投递到目标窗口（规避前台遮挡；待继续验证 Chromium 窗口交互）
- [x] 窗口点击前投递 `WM_ACTIVATE`/`WM_SETFOCUS`（Notepad/Chromium 菜单点击仍未完全验证）
- [x] Android HUD 折叠/恢复，避免状态条遮挡远端窗口标题栏与顶部菜单
- [ ] 远程应用输入的后台激活增强（前台锁、UIPI、管理员窗口遮挡场景）
- [ ] 多显示器同时多路流与光标归属
- [ ] Windows 服务安全桌面（锁屏/UAC/登录界面）
- [ ] 虚拟显示器/不熄屏等平台能力
- [x] `--keep-awake`：host 运行期间阻止 Windows 休眠/显示器熄屏（`powercfg /requests` 可见 DISPLAY/SYSTEM 请求）

## 原则

- 先复用 Airhand 的算法、消息语义和 UI/UX，不整体替换传输栈。
- Airhand 代码为 MIT；改写时保留来源与许可说明。
- 每阶段必须补充单测/真实设备验证，再更新本文件状态。
