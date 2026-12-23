# Windows PC 端 UI（已由 apps/desktop 取代）

> 状态：**已废止（历史占位）**。按用户决策“PC 端前端使用跨平台框架，后端使用 Rust”，PC 端（Windows / Linux）正式前端统一改为 **Flutter Desktop**，工程位于 [`apps/desktop`](../desktop/README.md)，后端继续使用 Rust；不再新建 WinUI 3 工程，也不再维护本目录中的 C# 方案。决策见 [`docs/adr/0003-pc-flutter-rust.md`](../../docs/adr/0003-pc-flutter-rust.md)。

原 WinUI 3 规划中的能力（托盘、连接页、控制窗口、设置、被控确认弹窗、全屏/多屏）已迁移到 Flutter Desktop + Rust 方案：

- UI：Flutter Desktop（Dart），`apps/desktop/`
- 核心：Rust（`mz-win-core`、`mz-host`、`mz-lan`、`mz-core`），经 `flutter_rust_bridge` FFI 调用
- 画面：Rust 解码后通过共享纹理/平台纹理交给 Flutter 渲染