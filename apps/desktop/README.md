# PC 客户端前端（Flutter Desktop + Rust）

PC 端（Windows / Linux）统一使用 **Flutter Desktop** 作为正式前端，Rust 作为后端，通过 `flutter_rust_bridge` 进行 FFI 桥接。决策见 [ADR-0003](../../docs/adr/0003-pc-flutter-rust.md)。

当前目录仅占位，尚未生成 Flutter 工程；待安装 Flutter SDK 后在此目录创建。

## 规划结构

```
apps/desktop/
  lib/                  # Dart/Flutter UI：连接页、控制窗口、被控设置、诊断 HUD
  rust/                 # flutter_rust_bridge 生成的 Dart/Rust 胶水（或由 tool 脚本生成）
  windows/              # flutter create --platforms=windows 生成
  linux/                # flutter create --platforms=linux 生成
  pubspec.yaml
```

## 与 Rust 的边界

- **UI（Flutter）**：连接页、设备码/历史记录、远端画面渲染、鼠标/键盘/触控采集、全屏与多屏切换、设置与 HUD。
- **核心（Rust，复用现有 crates）**：信令、WebRTC、屏幕捕获、H.264/JPEG 编解码、输入注入、TLS/DDNS。
- **桥接**：`flutter_rust_bridge` 生成 FFI 绑定；视频帧通过共享内存/平台纹理传给 Flutter，避免 JSON 或 WebView 中转。
- **被控端与主控端同属一个 App**：被控核心由 `mz-linux` / `mz-host`（Rust）承载，Flutter 只做配置与确认交互。

## 后续任务

- 在 Windows 开发机安装 Flutter SDK（Windows desktop 支持），在 `apps/desktop/` 初始化 Flutter 工程；
- 接入 `flutter_rust_bridge` 与最小示例调用；
- 将 `mz-linux-controller` 的收帧/输入能力暴露为 Dart API，替换 `minifb` 成为正式 PC 壳。