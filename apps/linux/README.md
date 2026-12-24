# Linux PC 端（猫爪远程）

PC 端正式前端按 ADR-0003 统一为 **Flutter Desktop（`apps/desktop`）+ Rust 后端**。Linux 客户端后端首版实现位于 [`crates/mz-linux`](../../crates/mz-linux/README.md)，当前不需要单独的前端工程即可构建：

- 被控端：`cargo run -p mz-linux --bin mz-linux-host`（直连 WSS：加 `--direct [--direct-bind 0.0.0.0:8443] [--tls-cert-dir 目录] [--tls-san 名称]`，启动打印 WSS 地址与 TLS SHA-256 指纹）
- 主控端：`cargo run -p mz-linux --bin mz-linux-controller -- --host <IP> --device-id MZ-LINUX --password <密码>`
- 无窗口验证：加 `--headless --seconds 5 --save-frame frame.jpg`

当前定位是 **X11 局域网可用的后端首版（含 H.264 视频轨与直连 WSS）**：X11 截屏 + OpenH264 H.264 编码与 TWCC/GCC 码率自适应 + WebRTC H.264 视频轨 + XTEST 键鼠注入 + `minifb` 过渡主控窗口（OpenH264 解码 + HUD fps/kbps/RTT；`--no-video` 回退 JPEG over DataChannel）；设备身份已接入持久化 Ed25519 与 SDP DTLS 指纹签名/验签（T6.1，日志记录 SAS 6 位码）、配对记录与首次配对确认（T6.2）、被控端终端 `[y/N]` 确认/忙碌拒绝与密码错误退避联调（T6.3，`--auto-accept` 可跳过确认）；正式 GUI 由 `apps/desktop` 的 Flutter Desktop 前端替代（Linux 主控已通过 FFI 接入真实会话、H.264 解码与平台纹理 `FlPixelBufferTexture` 显示，见 `docs/screenshots/desktop-platform-texture/verification.txt`），Wayland、硬件编解码、图形确认弹窗、多显示器、剪贴板与音频、更完整的桌面壳在后续任务中补齐（文件传输已由 T4.8 PC 桌面文件面板 + Linux 被控端 `--file-dir` 接收接入）；详见开发计划 E8 / 10.4 / 10.14 / 10.16 / 10.18 / 10.34 / 10.37 与 `crates/mz-linux/README.md`。
