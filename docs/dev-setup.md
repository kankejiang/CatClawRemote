# 开发环境搭建

> 对应开发计划 T0.3。当前仓库骨架可在任意平台阅读；实际构建 PC 客户端（Flutter Desktop + Rust）与 Android 客户端需要对应的开发机。PC 端技术栈已按 ADR-0003 统一为 Flutter Desktop 前端 + Rust 后端。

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
   - 工作负载：`使用 C++ 的桌面开发`（提供 MSVC 链接器、Windows SDK 与 Flutter Windows 构建工具链）
   - 组件：Windows 10 SDK（10.0.19041+）
2. **Rust 工具链**：安装 `x86_64-pc-windows-msvc` 目标，链接器使用 VS 的 MSVC。
3. **Flutter SDK**（stable）：解压到无空格路径并加入 `PATH`，执行 `flutter doctor`；启用 Windows 桌面：`flutter config --enable-windows-desktop`，确认 `flutter devices` 能看到 Windows。PC 前端工程统一放在 `apps/desktop/`（见该目录 README）。
4. **flutter_rust_bridge**：`cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked`（与 `Cargo.toml`/`pubspec.yaml` 中的 `2.13.0` 保持一致，随工具链升级同步更新）；用于生成 `apps/desktop/lib/src/rust/` 与 `crates/mz-ffi/src/frb_generated.rs` 绑定（`api.rs` 变更后需重新运行 codegen，命令见 `apps/desktop/README.md`；稳定工具链下 `cargo expand` 需要 `$env:RUSTC_BOOTSTRAP='1'`）；引入前检查许可（MIT/Apache-2.0）。`mz-ffi` 的 H.264 软件解码使用 OpenH264 源码构建（`openh264 0.9.10`，BSD-2-Clause；需要 VS C++ 工具链，Windows 无 nasm 时自动回退纯 C++，可设 `OPENH264_NO_ASM=1`）。开发/运行需先 `cargo build -p mz-ffi` 并设置 `MZ_FFI_LIB_PATH` 或把 `mz_ffi.dll`/`libmz_ffi.so` 放到可执行文件同目录（Linux 也可放 `bundle/lib/libmz_ffi.so`）。Linux/Windows runner 已集成 CMake `mz_ffi_build` 自动构建与打包（Linux 已实测：`flutter build linux --debug` 会调用 `cargo build -p mz-ffi` 并把 `libmz_ffi.so` 安装到 `bundle/lib/`，需 `cargo` 在 PATH 或 `~/.cargo/bin`；Windows 经 `windows/mz_ffi_build.cmake` 构建并复制 `mz_ffi.dll` 到可执行文件目录，需完整 `使用 C++ 的桌面开发` 工作负载与 CMake tools）。平台纹理（Linux `FlPixelBufferTexture` / Windows 像素缓冲纹理）与真实端到端记录见 `docs/screenshots/desktop-platform-texture/verification.txt`。
5. **WebView/RTC 依赖**：P0 起逐步引入 `webrtc-rs`、`windows` 等；引入前检查许可（MIT/Apache-2.0）。
6. **cloudflared**：安装后按 `infra/cloudflare/README.md` 配置 Named Tunnel。

## 3. Android 开发机

1. **Android Studio**（最新稳定版即可），Android SDK API 26+ 平台与构建工具。
2. JDK 17（Android Studio 自带）。
3. 真机一台（Android 10+，开启 USB 调试）；模拟器可用于 UI，WebRTC 硬解与性能需真机验证。
4. 工程目录：`apps/android/`（见该目录 README）。

## 3.1 Linux PC 端（X11 局域网首版）

- 系统：Ubuntu 22.04+ 等 X11/Xorg 桌面（或 Xvfb）；需要 `DISPLAY` 可用、X 服务器启用 XTEST 扩展（`xdpyinfo | grep XTEST`）。
- Rust stable 即可构建 `mz-linux`（`cargo run -p mz-linux --bin mz-linux-host` / `mz-linux-controller`）；`minifb` 主控窗口仅作为过渡调试壳。H.264 编解码通过 `openh264`/`openh264-sys2` 在构建时编译 OpenH264 源码（BSD-2-Clause），需 C/C++ 工具链（`build-essential`/`clang`）与可选 `nasm`（缺失时仍可编译，编码性能较低）。
- 正式 PC 前端使用 Flutter Desktop（`apps/desktop/`）：Linux 构建需安装 `clang cmake ninja-build pkg-config libgtk-3-dev`，执行 `flutter config --enable-linux-desktop` 并用 `flutter doctor` 检查；中文字体建议安装 `fonts-noto-cjk`。
- 自动化验证可用 `Xvfb :100 -screen 0 1280x720x24 -ac` + `xdotool`；无窗口验证继续使用 `mz-linux-controller --headless --save-frame`。
- 本地验证：`cargo test -p mz-linux --release`（H.264 编解码/动态码率/关键帧、按键映射等单测）与 `crates/mz-linux/README.md` 中的 Xvfb 端到端步骤（主控默认视频 offer；`--no-video` 可验证 JPEG 回退）。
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