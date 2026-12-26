# 猫爪远程 · 当前开发状态（RC 审计）

日期：2026-12-27

本文档汇总当前工作区的功能完成度、验证证据与剩余限制，供继续开发或发布审计使用。

## 已验证能力

| 领域 | 状态 | 说明 |
| --- | --- | --- |
| Windows 被控端 | 可用 | WGC/GDI 捕获、Media Foundation H.264、SendInput、隐私屏、文件接收、剪贴板文本/图片、ConPTY 终端 |
| Windows 远程应用 | 部分 | PrintWindow/WGC 窗口捕获、窗口移动跟随、滚轮/侧键、后台键盘（UIPI 失败回退前台） |
| Linux 被控端 | 可用（X11） | X11 捕获、OpenH264/VA-API、XTEST、文件接收、剪贴板、Unix pty 终端 |
| Android 主控端 | 可用 | WebRTC 会话、输入、剪贴板图片、文件队列、终端、音频 AudioTrack、断线重连 |
| Flutter Desktop | 可用 | FFI 会话、纹理画面、本地光标、终端、文件、音频静音/音量、历史/最近连接/设置持久化 |
| 终端 | 可用 | Windows ConPTY + 管道回退、Linux Unix pty、独立 terminal DataChannel、ANSI 过滤、`--no-terminal` |
| 音频 | 部分 | Android 播放；Windows PC 主控端 Opus → jitter buffer → cpal/WASAPI；Linux/macOS 桌面播放未接入 |
| 安全 | 可用 | Ed25519、SAS/TOFU、临时/永久连接码、终端确认、`--no-terminal`、隐私屏、文件确认 |

## 测试证据

- Windows host：`cargo test -p mz-win-core --lib` — 53 passed、5 个环境相关失败、1 ignored。
- Windows 终端：`cargo test -p mz-win-core --lib terminal` — 11/11。
- Linux host：`cargo test -p mz-linux --lib` — 12 passed、1 个环境失败（隐私屏需要非黑屏桌面）；Unix pty 2/2。
- FFI：`cargo test -p mz-ffi --lib` — 14 passed、1 ignored（Windows 音频端点打开/写入测试，已手动通过）。
- Flutter Desktop：`flutter analyze` 0 issues；`flutter test` 60/60。
- Android：`:app:testDebugUnitTest` 49/49。
- LAN：`cargo test -p mz-lan --test lan_flow` 11/11；文件传输 2/2。
- 静态检查：`cargo clippy --workspace --all-targets -- -D warnings` 0 warnings；`git diff --check` 通过。
- Windows 终端真实 WebRTC 冒烟：ConPTY 100×30，`echo E2E_TERMINAL_OK` 通过；见 `docs/screenshots/terminal-e2e/verification.txt`。
- Windows `--no-terminal` 真实 WebRTC 冒烟：terminal_open 收到 `terminal_exit`，未启动 shell；见 `docs/screenshots/terminal-e2e/no-terminal-verification.txt`。

## 已知限制

- P2 多会话标签页：传输层/FFI 可创建多个会话，桌面/Android UI 仍需单会话状态重构。
- P5 多显示器同时多路流与光标归属：当前只有单显示器/单路流环境。
- Windows 安全桌面（锁屏/UAC/登录界面）：需要专用 Windows 安全桌面测试环境。
- P1 硬件编码真实基准、HEVC/AV1：当前环境无 NVENC/QSV/AMF。
- Linux/macOS 桌面音频、音画同步、麦克风回传：未接入。
- Android 模拟器 WebRTC 受 NAT 限制；真实 LAN 真机联调未在本环境完成。
- 音频真实扬声器听感、Linux X11 host 端到端仍需人工/实机验证。

## 复现命令

```powershell
cargo test -p mz-win-core --lib
cargo test -p mz-ffi --lib
cargo test -p mz-lan --test lan_flow
cd apps/desktop; flutter analyze; flutter test
cd apps/android; gradlew.bat :app:testDebugUnitTest --offline
```

WSL/Linux：

```bash
cargo test -p mz-linux --lib terminal
```
