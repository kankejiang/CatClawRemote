# Airhand P0–P5 最终审计（2026-12-26）

## 结论

P0–P5 在可用环境内已交付并完成回归；以下项目因硬件/交互环境限制无法在当前会话完成实机验证，目标标记为 blocked。

## 阶段状态

| 阶段 | 状态 | 证据 |
| --- | --- | --- |
| P0 本地光标 | 已完成（Android） | 真机解析 `cursor/cursor_shape`，默认箭头回退；远程帧不再合成光标 |
| P1 Windows 硬件 H.264 | 未验证 | 仅 Microsoft Remote Display Adapter，无 NVENC/QSV/AMF；软件回退与 MFT 诊断已实现 |
| P1 Linux VA-API | 已完成 | 10.0.0.108 AlderLake-S SR-IOV：720p30 22.3×、1080p30 10.5×；连续画面 64 帧/10s；SHM 后 CPU VAAPI 12.9% / OpenH264 10.7%；设备异常自动回退 OpenH264 |
| P2 客户端 UX | 已完成（范围内） | 仅观看、文件/文件夹队列发送、桌面拖拽、剪贴板图片、桌面本地光标、前台保活、灵敏度/滚动、HUD 折叠、显示器切换、被控端离线持续重连 |
| P2 多会话标签页 | 未实现 | 需要客户端状态重构 |
| P3 Android 音频 | 已完成 | Opus + AudioTrack；WASAPI loopback 44.1→48kHz；静音/恢复 |
| P3 桌面音频/自适应抖动缓冲 | 部分完成 | Windows PC 主控端 FFI Opus→cpal/WASAPI 播放已接入；Linux/macOS 音频、自适应抖动缓冲与真实听测待后续 |
| P4 终端 | 已完成（Windows/Linux 后端） | Windows ConPTY（ANSI/VT、行编辑、resize）+ 管道回退、Linux Unix pty（posix_openpt/shell/resize）；终端输入/输出独立 DataChannel（回退 control）；Flutter Desktop 终端面板；Windows 本机 WebRTC 冒烟通过，Linux pty WSL 单测通过；重连保留、命令历史 |
| P5 远程应用窗口 | 已完成（部分） | PrintWindow/WGC 捕获、窗口移动跟随、滚轮/侧键与非前台键盘投递、关闭回退桌面；`AttachThreadInput` 点击/键盘前台激活，Notepad 前后台测试通过；完整 WebRTC 点击未联调 |
| P5 多显示器多路 | 未验证 | 环境只有一块显示器 |
| P5 Windows 安全桌面 | 未验证 | 服务有 `winsta0\Winlogon` 启动路径，缺少安全桌面交互验证条件 |

## 最终回归

- `cargo check --workspace --all-targets`：通过
- `cargo test -p mz-win-core --lib`：53 passed、5 环境相关失败、1 ignored
- `cargo test -p mz-linux --lib`：12 passed、1 个环境失败（隐私屏测试桌面为黑屏；Unix pty 2/2 通过）
- `cargo test -p mz-ffi --lib`：14/14（另 1 个 ignored 音频端点测试手动通过）
- Android `:app:testDebugUnitTest`：49/49
- `cargo clippy --workspace --all-targets -- -D warnings`：0 warnings
- Flutter Desktop：`flutter analyze` 0 issues，`flutter test` 60/60
- CI：Rust fmt/clippy/test + Flutter Desktop analyze/test 已纳入 `.github/workflows/ci.yml`
- `git status`：仍有未提交改动

## 阻塞条件

1. 无真实 Windows GPU，无法完成 P1 Windows 硬件编码实机验证。
2. 只有单显示器，无法验证 P5 多显示器同时多路流/光标归属。
3. 当前非安全桌面交互条件，无法验证 P5 锁屏/UAC/登录界面。
4. Android 设备离线，无法完成 P5 完整 WebRTC 远程应用点击联调。

P2 多会话、桌面音频（Linux/macOS/音画同步）等属于后续实现项，不属于当前环境阻塞。
