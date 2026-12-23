# ADR-0003：PC 端统一采用 Flutter Desktop 前端 + Rust 后端

- 状态：已接受
- 日期：2026-12-23
- 关联：[ADR-0001](0001-architecture-decisions.md) · [总体架构](../architecture.md) · [开发计划](../development-plan.md)

## 背景

- 原方案 PC 端 Windows 使用 WinUI 3（C#），Linux 使用 `minifb` 临时窗口；两套 UI 需要分别维护，且 WinUI 3 仅限 Windows，无法覆盖 Linux PC 端。
- 用户要求：**PC 端前端使用跨平台框架，后端使用 Rust**；同一套 PC 前端覆盖 Windows 与 Linux。
- 远程桌面场景对画面渲染帧率、输入延迟、窗口/全屏/多屏交互要求较高，需要评估与 Rust 核心的衔接成本及跨平台一致性。

## 决策

1. **PC 端正式前端统一采用 Flutter Desktop（Dart + Flutter）**，放在 `apps/desktop/`，一套代码构建 Windows 与 Linux 客户端（Windows 优先，Linux 复用现有 `mz-linux` Rust 核心；macOS 不在当前范围）。
2. **后端保持 Rust**：复用 `mz-core`、`mz-lan`、`mz-linux`、`mz-win-core`、`mz-host` 等 crate，负责连接、信令、WebRTC、屏幕捕获、编解码、输入注入与安全。
3. **前后端桥接采用 `flutter_rust_bridge`（FFI）**：
   - UI 通过生成的 Dart/FFI 绑定调用 Rust 命令、订阅会话事件；
   - 视频帧不经过 WebView/JSON：由 Rust 解码后写入共享缓冲区或平台纹理，Flutter 通过纹理/自定义绘制直接上屏；
   - 输入事件由 Flutter 采集后经 FFI 交给 Rust 注入。
4. **原 `minifb` 主控窗口（`mz-linux-controller`）降级为无界面/调试验证工具**（保留 `--headless --save-frame` 用于 CI 与服务器验证）；正式 GUI 由 Flutter Desktop 替代。
5. **原 WinUI 3 方案（T4.1–T4.7 中依赖 UI 的部分）废止**，Windows 被控/主控核心仍由 Rust（`mz-win-core`、`mz-host`）提供。
6. Android 端保持既有方案不变：Kotlin 原生 + Jetpack Compose + WebRTC Android SDK。

## 理由

- Flutter 自带渲染引擎（Skia/Impeller），Windows 与 Linux 视觉与交互一致，不依赖系统 WebView（避免 WebKitGTK 在 Linux 上低延迟视频渲染短板）。
- 原生纹理支持较好，适合把 Rust 解码后的画面直接作为纹理上屏。
- `flutter_rust_bridge` 成熟，能把 Rust 异步任务、错误与事件流映射为 Dart API，避免手写大量 C ABI。
- 后端 Rust 可完全复用已有局域网 PoC 与 Linux X11 首版，桌面端只替换壳层。

## 备选方案

| 方案 | 未采用原因 |
| --- | --- |
| Tauri 2 | 依赖 WebView2/WebKitGTK；Linux 端 WebCodecs/硬件视频渲染能力弱，高帧率远控需要额外原生渲染桥 |
| Qt 6 / QML | 桌面与多媒体成熟，但 C++/QML 成本高、LGPL/商业授权复杂，与 Rust 仍需绑定层 |
| Compose Multiplatform | 可与 Android 共享 UI，但桌面视频/原生集成成熟度一般，JVM + Rust FFI 链路更复杂 |
| 纯 Rust UI（egui/Slint/iced） | 轻量，但复杂界面与控件生态弱于 Flutter |

## 后果

### 正面

- PC 端只维护一套 UI 代码，Windows/Linux 同步迭代。
- Rust 后端与前端职责清晰：Rust 负责性能敏感路径，Flutter 负责界面与交互。
- 与 Android 端彻底解耦，Android 继续使用 Kotlin/Compose。

### 负面与缓解

| 风险 | 缓解 |
| --- | --- |
| Flutter 与 Rust 之间传递高帧率视频的拷贝开销 | 优先使用共享内存/平台纹理（Windows D3D11 共享纹理、Linux DMA-BUF/软件纹理回退），避免逐帧复制与 JSON 序列化 |
| Flutter 桌面端打包体积较大（约 20–30 MB） | 可接受；后续按需裁剪图标字体与依赖 |
| `flutter_rust_bridge` 版本与 Rust/Flutter 工具链升级耦合 | 固定工具链版本，CI 同时跑 `cargo test` 与 `flutter test`/构建 |
| Linux 桌面环境差异（X11/Wayland、显卡驱动） | 首版以 X11 + 软件纹理回退兜底；Wayland 随 LX-8 推进 |