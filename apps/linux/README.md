# Linux PC 端（猫爪远程）

PC 端正式前端按 ADR-0003 统一为 **Flutter Desktop（`apps/desktop`）+ Rust 后端**。Linux 客户端后端首版实现位于 [`crates/mz-linux`](../../crates/mz-linux/README.md)，当前不需要单独的前端工程即可构建：

- 被控端：`cargo run -p mz-linux --bin mz-linux-host`
- 主控端：`cargo run -p mz-linux --bin mz-linux-controller -- --host <IP> --device-id MZ-LINUX --password <密码>`
- 无窗口验证：加 `--headless --seconds 5 --save-frame frame.jpg`

当前定位是 **X11 局域网后可用的后端首版**：X11 截屏 + JPEG over DataChannel + XTEST 键鼠注入 + `minifb` 过渡主控窗口；正式 GUI 由 `apps/desktop` 的 Flutter Desktop 前端替代，Wayland、H.264 视频轨、TLS/确认弹窗、多显示器、剪贴板/文件传输与更完整的桌面壳在后续任务中补齐；详见开发计划 E8 / 10.4 与 `crates/mz-linux/README.md`。
