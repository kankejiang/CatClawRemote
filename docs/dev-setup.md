# 开发环境搭建

> 对应开发计划 T0.3。当前仓库骨架可在任意平台阅读；实际构建 Windows 客户端与 Android 客户端需要对应的开发机。

## 1. 通用

- Git
- Rust stable（`rustup show` 应识别 `rust-toolchain.toml`）
- 一个代码编辑器（VS Code / RustRover 均可）

验证 Rust 工作区（当前只有骨架与一个单测）：

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 2. Windows 开发机（Windows 10/11 x64）

1. **Visual Studio 2022**（17.9+）
   - 工作负载：`.NET 桌面开发`、`使用 C++ 的桌面开发`、`Windows 应用开发`
   - 组件：Windows App SDK / Windows 10 SDK（10.0.19041+）
2. **Rust 工具链**：安装 `x86_64-pc-windows-msvc` 目标，链接器使用 VS 的 MSVC。
3. **WinUI 3 工程**：在 Visual Studio 中新建 `Blank App, Packaged (WinUI 3 in Desktop)`，放到 `apps/windows/`（见该目录 README）。
4. **WebView/RTC 依赖**：P0 起逐步引入 `webrtc-rs`、`windows` 等；引入前检查许可（MIT/Apache-2.0）。
5. **cloudflared**：安装后按 `infra/cloudflare/README.md` 配置 Named Tunnel。

## 3. Android 开发机

1. **Android Studio**（最新稳定版即可），Android SDK API 26+ 平台与构建工具。
2. JDK 17（Android Studio 自带）。
3. 真机一台（Android 10+，开启 USB 调试）；模拟器可用于 UI，WebRTC 硬解与性能需真机验证。
4. 工程目录：`apps/android/`（见该目录 README）。

## 3.1 Linux PC 端（X11 局域网首版）

- 系统：Ubuntu 22.04+ 等 X11/Xorg 桌面（或 Xvfb）；需要 `DISPLAY` 可用、X 服务器启用 XTEST 扩展（`xdpyinfo | grep XTEST`）。
- Rust stable 即可构建 `mz-linux`（`cargo run -p mz-linux --bin mz-linux-host` / `mz-linux-controller`）；无需 GTK/Qt 开发包，主控窗口使用 `minifb`（X11）。
- 中文界面/日志建议安装 `fonts-noto-cjk`；自动化验证可用 `Xvfb :100 -screen 0 1280x720x24 -ac` + `xdotool`。
- 本地验证：`cargo test -p mz-linux --lib`（协议/JPEG/按键映射单测）与 `crates/mz-linux/README.md` 中的 Xvfb 端到端步骤。
- Wayland 支持尚未实现（计划 xdg-desktop-portal + PipeWire），当前请切换到 Xorg 会话测试。

## 4. 信令/TURN 联调

- 本地运行信令服务（P0 阶段先最小 WebSocket 回显）监听 `127.0.0.1:8080`。
- `cloudflared tunnel --config config.yml run` 暴露为 `wss://signal.<domain>/ws`。
- STUN：`stun.cloudflare.com:3478`。
- TURN：Cloudflare Realtime TURN（信令服务签发短期凭证）或本地/自建 coturn：
  ```bash
  docker run -d --network=host coturn/coturn
  ```

## 5. 常见问题

- **`cargo fmt` 找不到**：`rustup component add rustfmt clippy`。
- **Windows 上 `cloudflared` 连接不稳**：在配置中加 `protocol: http2`。
- **Android 依赖下载慢**：配置 Gradle 镜像，但不要提交 `local.properties`。