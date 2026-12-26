# PC 客户端前端（Flutter Desktop + Rust）

PC 端（Windows / Linux）统一使用 **Flutter Desktop** 作为正式前端，Rust 作为后端，通过 `flutter_rust_bridge` 进行 FFI 桥接。决策见 [ADR-0003](../../docs/adr/0003-pc-flutter-rust.md)。

当前已按 `design/maozhua-ui-demo.html` 完成 PC 端界面首版（Windows / Linux 共用一套 Dart 代码），窗口标题「猫爪远程」，默认 1320×820。

## 运行

前置：Flutter SDK（stable）+ Rust 后端暂未接入，当前可独立运行前端。

```bash
cd apps/desktop
flutter pub get
flutter run -d windows          # 或 flutter run -d linux

flutter analyze                 # 静态检查
flutter test                    # 界面冒烟测试
flutter build windows --debug   # 构建 Windows 桌面包
```

## 已实现界面

| 页面 | 内容 | 交互 |
| --- | --- | --- |
| 连接设备 | 设备码连接 / 域名·IP 直连两种模式、主机地址 + 临时密码表单、最近连接设备列表、P2P/加密/双栈卖点 | 设备码：输入校验失败内联错误 + Toast、连接 → 四步握手动画 → 远程会话、最近设备一键连接、查看连接诊断弹窗；直连（T4.7）：输入 `wss://域名:8443/ws`/IP 与密码 → 解析 A/AAAA 并显示解析结果 → 只读 TLS 探测叶证书 SHA-256 指纹 → 首次弹出指纹确认弹窗 / 已信任直接连接 / 指纹变化拒绝并可清除信任记录 |
| 本机被控 | 本机设备码、临时密码、允许被控开关、连接安全策略、本机网络 | 复制设备码、刷新临时密码、暂停/恢复被控、模拟收到连接请求 → SAS 确认码弹窗 → 接受/拒绝 |
| 历史记录 | 会话列表（设备、时长、延迟、状态），断开会话后自动在首部新增「刚刚」记录（当前内存保存，上限 20 条） | 按 Windows/Linux/macOS 筛选、一键重连 |
| 设置 | 画面与性能、连接与体验、网络与直连、关于 | 画质/帧率/解码分段选择，硬件编码/剪贴板/声音/自动重连/直连网关/DDNS 开关 |
| 远程会话 | 远端桌面模拟画面（支持多显示器分辨率与适配布局）、顶部动态状态条（显示器切换、路径/RTT/分辨率·fps）、底部悬浮工具栏 | 鼠标移动更新远端光标与坐标；顶部显示器徽标点击循环切换（T4.6）；工具栏「全屏/退出全屏」（隐藏顶部状态条进入沉浸布局）、「适配」（适应窗口 ↔ 铺满窗口）、诊断、画质、剪贴板（切换双向剪贴板文本同步，T3.5/T4.4）、文本（打开文本输入面板，T4.4）、文件（打开文件传输弹窗，T4.8）、终端（打开远程终端面板，P4）、截图、断开 |

另含：连接握手遮罩（雷达动画 + 四步进度）、收到的连接请求弹窗（SAS 6 位确认码）、连接诊断面板/弹窗（`SessionDiagnostics` 模型）、底部 Toast、窄窗口自适应布局。

### 输入校验与诊断（T4.5）

- 连接码：6 位临时数字连接码，或 `MZP1.` 开头、最长 512 字符的 AES-256-GCM 加密永久连接码（结构预检前缀、base64url 字符集与密文最小长度）。校验失败停留在连接页，显示具体中文错误提示。
- 会话诊断：`state/session_diagnostics.dart` 定义 RTT、码率、fps、丢包、路径、传输、本地/远端候选、IP 族、编解码、分辨率、重连次数、信令可达、加密、ICE 完成、NAT 类型，并生成信令/ICE/路径/延迟/丢包/加密 6 条排查建议（按阈值动态判定）。
- 当前诊断统计由前端每秒确定性模拟（`SessionDiagnostics.preview` + 1 秒定时波动），历史记录仅存在于内存；接入 Rust FFI 后替换为真实 `session.stats`/WebRTC 统计并再评估持久化。

### 多显示器 / 全屏 / 分辨率适配（T4.6）

- `AppState` 维护 `remoteMonitors`（显示器 1 主显示器 1920×1080、显示器 2 扩展显示器 2560×1440）、`selectedMonitorIndex`、`fullscreen` 与 `fitMode`（`fit` 适应窗口保持比例 / `fill` 铺满窗口）。
- 会话顶部状态条新增显示器徽标，点击循环切换显示器并同步更新诊断分辨率；工具栏新增「适配」按钮（Toast 提示当前模式与分辨率）、「全屏/退出全屏」（全屏时隐藏顶部状态条并去内边距进入沉浸布局）。
- `RemoteDesktopMock` 按所选显示器宽高比与适配模式布局（`fit` 居中留黑边 / `fill` 拉伸铺满），鼠标坐标按实际内容区域映射并以所选显示器物理分辨率显示读数；右上角徽标显示 `显示器 … · 分辨率 · 适应窗口/铺满窗口`。
- 当前显示器列表与切换为前端演示数据；真实远端显示器枚举/切换与 OS 级窗口全屏待 T4.2/T4.3 Rust FFI 与窗口控制接入。

### 域名/IP 直连入口（T4.7）

- [state/direct_endpoint.dart](lib/state/direct_endpoint.dart)：`DirectEndpoint.parse`（默认 `wss://`、端口 8443、路径 `/ws`；支持域名/IPv4/方括号 IPv6；拒绝非 `wss://`、用户名密码、查询参数/片段、非法主机/端口）、`HostResolution.resolve`（`InternetAddress.lookup`，过滤 IPv6 link-local 并去重，可注入测试替身）、`probeCertificateFingerprint`（只读 TLS 握手读取叶证书 DER + 纯 Dart SHA-256，测试可注入替身）、`normalizeFingerprint`/`fingerprintRows`（每 8 位分组、每行 4 组）、`evaluateTofu`（firstSeen/trusted/mismatch）。
- 连接页新增「设备码 / 域名/IP 直连」模式切换：直连模式显示主机地址输入、解析结果条（`解析结果 · A … · AAAA …` + IP 族）与 `连接直连主机` 按钮（解析/探测期间显示 `正在解析并探测证书…`）。
- 证书弹窗 [widgets/direct_prompt_dialog.dart](lib/widgets/direct_prompt_dialog.dart)：首次连接展示主机地址、A/AAAA 与分组 SHA-256 指纹供与被控端终端指纹逐位核对，按钮「取消 / 信任并连接」；已信任主机再次连接直接开始握手（TOFU 命中 Toast）；指纹变化弹出「证书指纹已变化，已拒绝连接」，展示期望/实际指纹，仅可「取消 / 清除信任记录」。
- TOFU 持久化：`DirectTrustStore`（`MemoryDirectTrustStore` / `FileDirectTrustStore`）以 JSON `{"version":1,"hosts":{"host:port":"<64位SHA-256>"}}` 保存；默认路径 Windows `%LOCALAPPDATA%\CatClawRemote\direct-trust.json`、Linux `$XDG_CONFIG_HOME/catclaw-remote/direct-trust.json` 或 `~/.config/catclaw-remote/direct-trust.json`、macOS `~/Library/Application Support/CatClawRemote/direct-trust.json`；临时文件 + 原子重命名写入，损坏文件/非法指纹条目 fail-closed（重新要求确认），保存时规范化指纹并跳过非法条目；`main()` 注入平台默认文件存储，未注入/无法确定路径时使用内存存储。`AppState.confirmDirectTrust` 记录后持久化，`clearDirectTrustAndClose` 删除并持久化；写入失败保留内存记录并 Toast 提示。确认信任后的会话在动态库可用时走 T4.3 真实 FFI 会话（否则仍为前端模拟）。

### Rust FFI 边界（T4.2，`mz-ffi` + flutter_rust_bridge 2.13.0）

- Rust 侧新增 `crates/mz-ffi`（cdylib/staticlib/rlib），由 `flutter_rust_bridge_codegen 2.13.0` 生成 `crates/mz-ffi/src/frb_generated.rs` 与 `lib/src/rust/api.dart`、`frb_generated.dart`、`frb_generated.io.dart`。
- 暴露 API：`initApp()`（版本/协议/平台/能力，含 `file-transfer`/`clipboard`）、`connectSession(request)`（生成 `Stream<FfiSessionEvent>`：connecting/connected/info/frame/stats/clipboard/file_progress/error/closed）、`readLatestFrame(sessionId)`（最新 JPEG 回退帧或 OpenH264 软件解码后的 RGBA 帧 + 帧缓冲区序号句柄）、`sendInput(sessionId, input)`（mouse_move/mouse_button/wheel/key 校验后经控制 DataChannel 发送）、`sendClipboard(sessionId, text)`（T3.5/T4.4：经控制 DataChannel 发送纯文本，8000 UTF-16 码元上限）、`sendFile(sessionId, path, fileId?)`（T4.8/L11：经独立加密 `file` DataChannel 分块发送本地文件，120ms 节流上报 `file_progress` 事件，返回 `FfiFileSendResult`）、`cancelFileTransfer(sessionId, fileId)` / `pauseFileTransfer(sessionId, fileId, paused)`（取消/暂停当前发送）、`closeSession(sessionId)`。
- 会话引擎在独立 Tokio 运行时中运行真实 `mz_lan::connect_session_with_media`（支持直连 `tls_fingerprint`、身份/配对文件路径、可选视频/音频 transceiver）；事件流包含 SAS、配对状态、远端屏幕尺寸、帧通知与每秒统计；关闭时发送 `session_end` 并清理会话注册表。
- Dart 封装 [lib/state/native_bridge.dart](lib/state/native_bridge.dart)：`NativeSessionTransport` 抽象（测试可注入替身）、`FrbNativeTransport.initialize({libraryPath})`（`RustLib.init(externalLibrary: ExternalLibrary.open(...))`）、`NativeSessionConnection`（订阅事件、记录 `session_id`、读取最新帧、转发输入/关闭）与 `NativeBridge`。
- 动态库定位：显式路径 → `MZ_FFI_LIB_PATH` → 可执行文件同目录（非 Windows 优先 `lib/` 子目录的 `libmz_ffi.so`，如 Linux bundle 的 `bundle/lib/libmz_ffi.so`）→ Windows 可执行文件同目录 `mz_ffi.dll`（不搜索当前工作目录/相对开发路径）；Linux runner 已通过 CMake `mz_ffi_build` 自动 `cargo build -p mz-ffi` 并安装动态库到 bundle，Windows runner 已配置 `mz_ffi_build.cmake` 自动构建/复制 `mz_ffi.dll`（未实跑 Flutter Windows 构建）。
- 重新生成绑定（`api.rs` 变更后；稳定工具链下 `cargo expand` 需设置 `RUSTC_BOOTSTRAP=1`；Windows 无 nasm 时 OpenH264 构建自动回退纯 C++，亦可设 `OPENH264_NO_ASM=1`）：
  ```powershell
  $env:RUSTC_BOOTSTRAP='1'; $env:OPENH264_NO_ASM='1'
  flutter_rust_bridge_codegen generate --rust-root crates/mz-ffi --rust-input crate::api `
    --dart-output apps/desktop/lib/src/rust --dart-root apps/desktop --no-web --no-build-runner --no-deps-check --type-64bit-int
  ```
- 当前边界：`crates/mz-ffi/src/c_api.rs` 另导出 C ABI `mz_ffi_copy_latest_rgba`（`MzFfiFrameInfo`：宽/高/序号/字节数；返回 0/1/-1/-2，校验指针/会话/缓冲区）供原生平台纹理回调直接拉取最新 RGBA 帧；`FfiFrame.handle` 仍为帧缓冲区序号句柄。T4.3 阶段三已接入 Flutter 原生平台纹理（Linux `FlPixelBufferTexture` 已实测；Windows 软件像素缓冲纹理桥已实现并 `cl /W4 /WX` 语法检查，未实跑 Flutter Windows 构建）；Linux runner 已自动构建/打包 `libmz_ffi.so`；Windows D3D11VA/GPU 共享纹理与 Linux DMA-BUF 零拷贝纹理、音频轨解码播放、真实被控端长时性能基准仍未实现；`AppState` 在动态库可用且使用「域名/IP 直连」时连接真实 FFI 会话，T4.5 起设备码模式在动态库可用时也通过设置页信令地址（仅内存）启动真实 FFI 会话，未加载动态库时仍为模拟；直连 TOFU 信任记录已通过 `DirectTrustStore` 文件持久化（见 T4.7）。真实 H.264 视频轨端到端（被控端 OpenH264 编码 → WebRTC RTP/SRTP → FFI 解包/解码 RGBA）已由 `mz-ffi` 本地 HostRuntime 集成测试覆盖（Windows/Debian），并在 Debian 双 Xvfb 真实直连端到端中验证（见 `docs/screenshots/desktop-platform-texture/verification.txt`）；Dart 冒烟已验证真实 `mz_ffi.dll` 加载、`platform-texture` 能力与 C ABI 符号导出，Dart 侧真实会话以 fake transport 测试覆盖。

### 真实 FFI 会话接入、JPEG 回退帧显示与键鼠采集（T4.3 阶段一 / T4.4）

- 启动时若 `locateNativeLibrary()` 找到 `mz_ffi` 动态库（显式路径 / `MZ_FFI_LIB_PATH` / 可执行文件同目录），`main()` 加载 `NativeBridge` 并注入 `AppState`；未找到或加载失败时回退 T4.5–T4.7 模拟会话。
- 「域名/IP 直连」在注入 `NativeBridge` 时连接真实 Rust FFI 会话：表单含主机地址、被控端设备码、临时密码；A/AAAA 解析与证书指纹确认/TOFU 后以 `FfiConnectRequest { wsUrl, deviceId, password, tlsFingerprint, enableVideo:true, enableAudio:false }` 启动会话（H.264 视频轨优先，被控端不支持时回退 JPEG DataChannel）；`connecting/connected/info/frame/stats/error/closed` 事件驱动连接遮罩、会话页、真实诊断（RTT/码率/fps/丢包/路径/候选/IP 族/编解码）与历史记录；设备码模式在动态库可用时使用 `signalingUrl` 启动真实 FFI 会话（未加载动态库仍为模拟，详见下文「设备码模式真实会话与信令服务器配置」）。
- `NativeRemoteView`：显示 `read_latest_frame` 返回的 JPEG 回退帧（`Image.memory` 软件解码）或 Rust OpenH264 软件解码后的 RGBA 帧（T4.3 阶段三优先经平台纹理 `Texture` 显示；原生桥不可用时回退 `ui.decodeImageFromPixels` + `RawImage`；支持适应窗口/铺满窗口、首帧等待提示、SAS 摘要、帧序号/分辨率徽标；真实 FFI 直连请求默认 `enableVideo: true` 优先 H.264 视频轨，被控端不支持视频时回退 JPEG DataChannel）；诊断 codec 随帧格式更新为 `H.264 (FFI 平台纹理)`/`H.264 (FFI 软件解码)` 或 `JPEG 回退 (DataChannel)`。
- T4.4 键鼠采集：鼠标悬停/移动/左中右键/滚轮按画面内容区域换算归一化坐标发送 `mouse_move`/`mouse_button`/`wheel`；会话工具栏「相对指针/绝对指针」切换相对模式（按 `event.delta / 内容区域` 增量累加远端归一化坐标并钳位，开启时远端指针重置 0.5/0.5）与「快捷键」说明弹窗（含 Ctrl+Alt+Del 不可捕获注入说明）；`Focus` 捕获键盘事件并映射为 X11 keysym（ASCII 可打印字符、Escape/Tab/Enter/Backspace/Delete/Insert/Home/End/PageUp/PageDown/方向键/Shift/Ctrl/Alt/Meta/F1–F24、CapsLock/NumLock/ScrollLock/PrintScreen/Pause/ContextMenu、数字小键盘 0–9 与 `+ - * / .`）发送 `key`；单码点非 ASCII 字符发送 X11 Unicode keysym（`0x01000000 + 码点`，含代理对 emoji），多码点组合忽略；Ctrl+Alt+Del 为 Windows 安全注意序列，应用无法捕获/注入（UAC/锁屏见 T3.8 L13）。
- 当前限制：**尚未实现** Windows D3D11VA/GPU 共享纹理与 Linux DMA-BUF/GL 零拷贝纹理；当前平台纹理为软件 RGBA 像素缓冲上传（Linux 已实测；Windows 纹理桥仅语法检查、未实跑 Flutter Windows 构建）；未做真实被控端长时帧率/时延/CPU/大分辨率基准（真实 H.264 视频轨端到端由 `mz-ffi` 本地 HostRuntime 集成测试以 64×48 合成帧与 Debian 双 Xvfb 1280×720@10fps 直连验证覆盖，Flutter 以 fake transport RGBA 帧与真实 Linux 应用验证覆盖）；键盘支持 CapsLock/NumLock/小键盘/F13–F24 与单码点 Unicode（Windows SendInput Unicode / Linux X11 空闲 keycode 临时映射），仍不支持远端画面内联输入法（已提供本地输入法组合的文本输入面板，见下文）；鼠标支持相对指针模式，多指手势未支持；真实远端多显示器枚举与 OS 级窗口全屏仍为前端演示；设备码模式真实会话与信令服务器地址配置已完成（见下文），`wss://` 信令真实联调待后续，真实会话意外断开自动重连已完成（见下文）；文件传输面板、进度/暂停/取消、图形文件选择器与接收端磁盘空间预检已完成（见下文），仍缺被控端到主控端文件回传与逐文件确认。

### 平台纹理渲染与 runner 自动构建（T4.3 阶段三 / FD-6）

- [lib/state/native_texture.dart](lib/state/native_texture.dart)：`NativeTextureBridge` 与 `MethodChannelNativeTextureBridge`（通道 `catclaw/texture`：`registerTexture({sessionId}) -> int?`、`markFrame({textureId})`、`unregisterTexture({textureId})`；通道缺失/平台异常时安全回退，`AppState` 可注入测试替身）。
- `AppState`：首个 RGBA 帧到达后按事件 `sessionId` 尝试注册平台纹理；成功后 `nativeTextureId` 置位、清空 `nativeFrameBytes`、诊断 codec 更新为 `H.264 (FFI 平台纹理)`，后续 RGBA 帧**跳过 `readLatestFrame`**（仅更新序号/宽高并 `markFrame`）；注册失败保留 `RawImage` 回退；断开/关闭/新会话注销纹理并重置状态；输出 `MZ_PLATFORM_TEXTURE register/unregister/unavailable` 日志。
- `NativeRemoteView`：平台纹理激活时以 `Texture(textureId, filterQuality: low)` 显示（释放旧 `ui.Image`），徽标 `Rust FFI · RGBA 纹理 #seq · 宽×高 · 适应/铺满`；键鼠采集与布局逻辑不变，无纹理时沿用 `RawImage`/`Image.memory`。
- Linux runner：[linux/runner/mz_texture_bridge.c](linux/runner/mz_texture_bridge.c) 实现 `FlPixelBufferTexture` 子类（`copy_pixels` 经 `dlopen` 解析 `mz_ffi_copy_latest_rgba`，顺序 `MZ_FFI_LIB_PATH` → 可执行文件 `lib/libmz_ffi.so` → `libmz_ffi.so`；按 `-2` 扩容、失败复用上一帧、无帧 1×1 透明占位、`GMutex` 同步）并在 [my_application.cc](linux/runner/my_application.cc) 注册 `catclaw/texture` 通道；[linux/CMakeLists.txt](linux/CMakeLists.txt) 的 `mz_ffi_build` 在构建时执行 `cargo build -p mz-ffi` 并把 `libmz_ffi.so` 安装到 `bundle/lib/`（Debug→debug、其余→`--release`，尊重 `CARGO_TARGET_DIR`）。
- Windows runner：[windows/runner/mz_texture_bridge.cpp](windows/runner/mz_texture_bridge.cpp) 使用 `FlutterDesktopTextureRegistrarRegisterExternalTexture(kFlutterDesktopPixelBufferTexture)` / `MarkExternalTextureFrameAvailable` / `UnregisterExternalTexture` 与 C++ `MethodChannel<EncodableValue>` 实现等价桥（`LoadLibraryW` 解析符号、互斥锁、扩容/复用/透明占位），`FlutterWindow::OnCreate` 注册；[windows/CMakeLists.txt](windows/CMakeLists.txt) 经 `windows/mz_ffi_build.cmake` 自动构建并复制 `mz_ffi.dll`。该文件已通过 `cl /W4 /WX` 语法/类型检查，但本机缺少 VS CMake/工具链组件，未执行 `flutter build windows` 实机验证。
- 真实端到端（Debian + 双 Xvfb + `mz-linux-host --direct`）：Flutter 主控应用经首次 TOFU 确认连接 Linux 被控端，窗口显示远程桌面并带徽标 `Rust FFI · RGBA 纹理 #109 · 1280×720 · 适应窗口`；应用日志 `MZ_PLATFORM_TEXTURE register ... id=...` / 断开后 `unregister id=...`；被控端记录 H.264 视频轨就绪、鼠标/按键输入注入（远程指针 `x:600 y:235`、xev 收到 Button/KeyPress）与会话结束；断开后回到连接页且进程存活。

### 设备码模式真实会话与信令服务器配置（T4.5 / T4.3）

- `AppState.signalingUrl`（默认 `ws://127.0.0.1:8080/ws`，仅内存、不写入磁盘/日志）与 `validateSignalingUrl`/`parseSignalingUrl`：仅允许 `ws://` 或 `wss://`，拒绝空值、非法格式、用户名/密码、查询参数/片段；无路径规范化为 `/ws`，IPv6 方括号保持；设置页「网络与直连」新增「信令服务器地址（设备码模式）」`MzTextField`，实时更新并提示「修改即时生效并用于下一次设备码连接，不写入磁盘」。
- `tryConnect`：校验设备码/密码后，动态库可用时校验 `signalingUrl` 并以 `FfiConnectRequest { wsUrl, deviceId, password, controllerName:'猫爪远程 PC 主控', enableVideo:true, enableAudio:false, tlsFingerprint:null }` 启动真实 Rust FFI 会话；信令地址非法时展示中文错误且不发起 FFI 连接；未加载动态库时保持模拟握手；直连模式（WSS + TOFU）不受影响。诊断 `ipFamily` 按信令主机标记 `IPv4`/`IPv6`/`信令服务器`，`remoteCandidate` 为信令主机；`stats` 事件不再覆盖 `H.264 (FFI 平台纹理)`/`H.264 (FFI 软件解码)` 标记。
- 真实端到端（Debian + 双 Xvfb）：设置页将信令地址改为 `ws://127.0.0.1:18080/ws` 后，设备码 `MZ-CODE-LX`/`123456` 连接 `mz-linux-host --bind 0.0.0.0:18080`（明文本地网关），会话顶栏 `远端电脑 MZ-CODE-LX · Rust FFI`、`P2P 直连 54 ms`、`1280×720 · 10 fps`，画面徽标 `Rust FFI · RGBA 纹理 #87 · 1280×720 · 适应窗口`；被控端 `password_ok=true`、H.264 视频轨就绪、鼠标/按键注入（远程指针 `x:600 y:235`）、断开后会话结束；应用日志 `MZ_PLATFORM_TEXTURE register/unregister`；截图与日志见 `docs/screenshots/desktop-device-code/verification.txt`。
- 限制：信令地址不持久化（重启恢复默认）；`wss://` 信令真实部署/证书联调未做（Rust 侧走系统信任根 TLS 校验，直连模式仍为 TOFU 指纹固定）；真实 FFI 会话意外断开自动重连已支持（最多 3 次、固定 2 秒间隔，见下文「会话意外断开自动重连」）。

### 文件传输面板（T4.8 / L11）

- [widgets/file_transfer_dialog.dart](lib/widgets/file_transfer_dialog.dart)：`showFileTransferDialog(context, state)` 模态弹窗，展示「本地文件路径」`MzTextField`（提示 `/tmp/report.pdf` 或 `C:\Users\me\report.pdf`）与「选择文件」按钮（调用 `state.pickLocalFile()` 打开原生文件选择器，非空路径回填输入框、取消保持原值）、「发送文件/正在发送…」按钮、发送中显示「暂停发送/继续发送」与「取消发送」按钮、说明文案（经加密 DataChannel 发送到被控端，64KB 分块 + SHA-256 校验 + 断点续传，可暂停/取消；接收端文件回传待后续）、本次记录列表（发送中显示 `发送中 N% / 已暂停`、`已发送 x / total · n 个分块` 与 `LinearProgressIndicator` 进度条；已完成显示大小 · 分块数 · SHA-256 前 8 位 · 断点续传起点；已取消显示续传提示；失败显示原因）与「关闭」按钮；会话工具栏「文件」按钮打开该弹窗。
- [state/native_file_picker.dart](lib/state/native_file_picker.dart)：`NativeFilePicker`（`Future<String?> pickFile({String title})`）与 `MethodChannelNativeFilePicker`（通道 `catclaw/file_dialog`、方法 `pickFile`、参数 `{'title': ...}`、空/空白归一化为 `null`，可注入 `channel`）；`AppState` 构造可注入 `filePicker` 与 `pickLocalFile()`（`MissingPluginException` → Toast `当前平台不支持图形文件选择器，请手动输入路径`；`PlatformException` → Toast `打开文件选择器失败：...`；取消返回 `null`）；选择器只返回路径字符串，不读取文件内容/目录内容、不写日志或磁盘。
- 原生 runner 桥：[linux/runner/mz_file_dialog.c](linux/runner/mz_file_dialog.c)（GTK `gtk_file_chooser_dialog_new` + `gtk_dialog_run`，`transient_for` 绑定当前可见顶层窗口，确认返回绝对路径、取消返回 `null`；`my_application.cc` 注册 `mz_file_dialog_register`，`linux/runner/CMakeLists.txt` 加入源文件）；[windows/runner/mz_file_dialog.cpp](windows/runner/mz_file_dialog.cpp)（`GetOpenFileNameW`，`OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER`，UTF-8↔UTF-16 转换；`flutter_window.cpp` 调用 `RegisterMzFileDialog`，`windows/runner/CMakeLists.txt` 链接 `comdlg32.lib`；MSVC `/W4 /WX` 语法检查通过，未实跑 `flutter build windows`）。
- `AppState`：`FileTransferEntry { id, path, name, status(sending/done/cancelled/failed), size, sentBytes, sha256, chunksSent, resumedFrom, message }` 与 `fileTransfers`（仅进程内存、会话级）、`sendingFile` 并发保护、`fileTransferPaused`、`formatFileSize`、`sendFileToHost(rawPath)`（空路径 Toast、非真实会话拒绝、并发拒绝、使用 `f-<微秒>` 文件 ID 插入 sending 记录 → 调用 `connection.sendFile(path, fileId: fileId)` → 成功替换为 done 并 Toast `文件已发送：名称（大小）`；`_onFileProgress` 更新进度字段；取消错误标记 `cancelled` 并 Toast `已取消发送文件：名称`；`finally` 复位 `sendingFile`/暂停状态）；`cancelFileTransfer()`、`toggleFileTransferPause()`（Toast 暂停/继续）；新会话/设备码连接/断开时清空记录。
- Rust FFI：`FfiFileSendResult { fileId, name, size, sha256, resumedFrom, chunksSent }`、`sendFile`、`cancelFileTransfer`/`pauseFileTransfer`、`FfiSessionEvent` 的 `fileId/fileSentBytes/fileTotalBytes/fileChunksSent` 与 `file_progress` 事件（120ms 节流、首末必发）；`NativeSessionTransport`/`FrbNativeTransport`/`NativeSessionConnection` 新增 `sendFile`/`cancelFileTransfer`/`setFileTransferPaused`（无会话或已关闭抛 `StateError`）。
- 真实端到端（Debian + 双 Xvfb）：
  * 文件传输面板（`--file-dir /tmp/t437_recv`）：发送 `/tmp/t437_send.txt` 完成，接收文件 SHA-256 一致，记录 `已完成`、`97.7 KB · 2 个分块 · SHA-256 172a853e…`，详见 `docs/screenshots/desktop-file-transfer/verification.txt`；
  * 进度/暂停/取消（`--file-dir /tmp/t441_recv`）：384MB 稀疏文件显示 `已发送 75.8 MB / 384.0 MB · 1207 个分块 · 已暂停`（Toast `文件发送已暂停`），暂停后接收端 `.part` 79101952 字节在 1.5 秒内稳定；继续后 `.part` 增长；取消后显示 `已取消` 与续传提示、Toast `已取消发送文件：t441_big.bin`，接收端保留 `.mz-3201548f…part`（88145920 字节）；24MB 文件完成且 SHA-256 一致，重复发送显示 `断点续传 @ 24.0 MB · 0 个分块` 幂等完成；详见 `docs/screenshots/desktop-file-progress/verification.txt`；
  * 图形文件选择器（`--file-dir /tmp/t442_recv`）：点击「选择文件」弹出 GTK 原生文件对话框（标题 `选择要发送的文件`），`xdotool` `Ctrl+L` 输入 `/tmp/t442_picked.txt` 回车后路径回填，点击发送完成显示 `本次记录 (1)`、`t442_picked.txt`、`已完成`、`49 B · 1 个分块 · SHA-256 1c2cbed9…`；接收端 `/tmp/t442_recv/t442_picked.txt` SHA-256 与源一致（`1c2cbed929a83f4bb61fcf590f262230de95b8dc645e595921b3624e7c38f3b5`）；详见 `docs/screenshots/desktop-file-picker/verification.txt`；
  * 接收端磁盘空间预检（`--file-dir /tmp/t443_small`，4 MiB tmpfs）：发送 8 MiB `/tmp/t443_big.bin` 被拒，记录 `失败` 与 `发送文件失败: 接收端磁盘空间不足（insufficient_space）`，host 日志 `接收端磁盘空间不足，拒绝 file_offer ... needed=8388608 available=4194304 min_free=0` 与 `file_reject`，目录为空；随后发送 46 字节 `/tmp/t443_small_ok.txt` 完成 `46 B · 1 个分块 · SHA-256 d1f109db…`，接收端 SHA-256 与源一致；详见 `docs/screenshots/desktop-file-space/verification.txt`；
  * 逐文件确认（`--file-dir /tmp/t445_recv`，host `--auto-accept --file-confirm` + Python PTY）：发送 `t445_deny.txt` 终端回答 `n` → 主控端记录 `失败` 与 `发送文件失败: 接收端用户拒绝接收文件（user_rejected）`、接收目录为空；发送 `t445_allow.txt` 回答 `y` → 记录 `已完成`、`51 B · 1 个分块 · SHA-256 d91b01c1…`、Toast `文件已发送：t445_allow.txt（51 B）`，接收端 SHA-256 与源一致；详见 `docs/screenshots/desktop-file-confirm/verification.txt`。
- 限制：仅支持「主控端路径输入/图形选择器 → 被控端 `--file-dir` 目录」单向发送；进度按 120ms 节流且暂停时间计入 120 秒总超时；取消后接收端保留 `.part` 不自动清理；文件发送期间会话循环仍独占控制通道 `poll()`；接收端磁盘空间预检为 best-effort（查询失败跳过、`min_free_bytes` 默认 0 且 host CLI 未暴露余量参数）；被控端可启用逐文件确认（拒绝时记录/Toast 显示 `接收端用户拒绝接收文件（user_rejected）`，仅终端形态确认）；取消对话框保持原值由 widget 测试覆盖；Linux 对话框依赖 GTK3 与 `DISPLAY`（无显示环境 Toast 提示并保留手动输入）；Windows 对话框未执行 `flutter build windows` 实机验证；未实现被控端到主控端文件回传与 GUI 被控端确认弹窗；Android 文件面板未接入；Windows 应用 E2E 未重跑。

### 会话意外断开自动重连（T4.5/T5.6）

- `AppState` 新增 `maxReconnectAttempts = 3`、`reconnecting`、`reconnectAttempt`、`reconnectDelay`（构造可注入，默认 2 秒）、`_reconnectTimer` 与仅内存保存的 `_lastConnectRequest`（保存本次 `FfiConnectRequest` 用于重放，含密码但 `Debug` 脱敏；主动断开/最终失败/退出/新连接时清除）。
- 真实 FFI 会话已连接后意外收到 `closed`（如 `connection_lost`）且设置项 `autoReconnect` 开启：记录本次会话历史，保留会话页并显示 `_ReconnectingView`（`连接中断，正在重连（n/3）…`、最近错误与「断开可取消」提示，顶部状态条显示「正在重连」），2 秒后重放原连接请求；重连尝试失败按 `error`+`closed` 递增计数并继续重试（`正在重连（2/3）…`、`（3/3）…`）；重连成功后 Toast `已重新连接 <对端> · SAS <6 位>`、清除重连状态并恢复平台纹理与诊断；3 次全部失败后清理状态返回连接页并显示 `自动重连失败：<原因>`。
- 重连期间 `connecting` 事件只更新状态文案，不弹出初次连接四步握手遮罩；`error` 事件不切回连接页；点击「断开」调用 `disconnect()` 取消定时器与当前连接；`autoReconnect=false` 时意外断开保持原行为（记录历史并返回连接页）；未加载动态库的模拟会话不自动重连。
- 真实端到端（Debian + 双 Xvfb + `mz-linux-host`）：设备码模式连接后杀宿主并重启，约 17 秒检测到连接丢失显示重连界面，2 秒后第 1 次重连成功（Toast `已重新连接 Linux 工作站 · SAS 462214`、`RGBA 纹理 #3`、新宿主日志第二个 `收到主控连接请求`）；宿主不可达时 3 次失败后返回连接页显示 `自动重连失败：连接失败`；详见 `docs/screenshots/desktop-reconnect/verification.txt`。
- 限制：仅真实 FFI 会话；固定 2 秒间隔/最多 3 次，无指数退避与 ICE restart；意外断开检测依赖 WebRTC/DataChannel 超时（本地杀宿主约 17 秒）；`wss://` 信令真实部署联调与跨网络/弱网重连稳定性未验证。

### 剪贴板文本双向同步（T3.5/T4.4）

- `state/native_bridge.dart`：`NativeSessionTransport.sendClipboard`、`FrbNativeTransport.sendClipboard`、`NativeSessionConnection.sendClipboard(text)`（无会话/已关闭抛 `StateError`）；`FfiSessionEvent.clipboard` 承载远端 `clipboard` 事件文本。
- `state/app_state.dart`：构造可注入 `readClipboard`/`writeClipboard`（默认使用 Flutter `Clipboard.getData`/`Clipboard.setData`）；真实 FFI 会话 `connected`（含自动重连成功）时读取当前本地剪贴板作为基线（连接前已有内容不主动发送）并启动 700ms 轮询；本地变化且设置开启、与上次本地/远端文本不同时调用 `connection.sendClipboard(text)`；收到 `clipboard` 事件时设置开启且与本地不同时写入本地剪贴板并更新追踪值去回声；关闭同步时仅跟踪本地变化不发送、忽略远端文本；断开/重连/退出时停止轮询并清空追踪状态。
- `pages/session_page.dart`：底部工具栏「剪贴板」按钮调用 `toggleClipboardSync()` 切换开关并 Toast「剪贴板同步已开启/已关闭」；设置页「剪贴板同步」开关同样生效。剪贴板内容仅内存传递，不写日志/不落盘。
- 真实端到端（Debian + 双 Xvfb + `mz-linux-host` + `xclip`）：主控端写入 `来自主控剪贴板 2026-12-24` → 被控端剪贴板读回一致（host 日志 `已应用主控端剪贴板文本到 Linux CLIPBOARD chars=18`）；被控端写入 `来自被控端剪贴板 2026-12-24` → 主控端读回一致（host 日志 `已发送 Linux 剪贴板文本到主控端 chars=19`）；点击工具栏「剪贴板」关闭后，被控端变化不再写入主控端（主控端保持原文本）；再次开启后恢复同步（读回 `重新开启后的远端剪贴板`）；详见 `docs/screenshots/desktop-clipboard/verification.txt`。
- 限制：仅纯文本（单条上限 8000 UTF-16 码元，超长截断）；Windows 被控端沿用 T3.5 剪贴板逻辑（本轮以 FFI 本地 HostRuntime 集成测试验证收发通道），未重跑 Windows 应用 E2E；Wayland/真实桌面剪贴板管理器未验证。

### 文本输入面板（T4.4）

- [widgets/text_input_dialog.dart](lib/widgets/text_input_dialog.dart)：`showTextInputDialog(context, state)` 多行文本输入弹窗（3–5 行 `TextField`、自动聚焦、支持本地系统输入法组合与粘贴、发送文本/关闭按钮、空文本提示 `请输入要发送的文本`、未连接提示、发送后清空并保持焦点，说明 US 布局/Shift、中文 Unicode keysym、换行/制表符、4096 上限与 Ctrl 组合键限制）；会话工具栏「文本」按钮打开该弹窗。
- `AppState.sendNativeText(text)`：真实 FFI 会话已连接时逐 Unicode 标量生成键事件经 `sendInput` 发送，单次上限 `maxTextInputRunes = 4096`（超长截断提示），Toast `已发送 N 个字符到远端`；`\n` → Return（0xff0d）、`\t` → Tab（0xff09）、`\r` 与控制字符忽略；ASCII 按 US 布局，大写字母与 `! " # $ % & ( ) * + : < > ? @ ^ _ { | } ~` 发送 `Shift_L + 未 Shift 键位`（按下 Shift→键，释放逆序）；非 ASCII（中文/全角标点/emoji）发送 X11 Unicode keysym（`0x01000000 + 码点`）。
- 真实端到端（Debian + 双 Xvfb + `xev`）：点击「文本」打开面板，输入 `Hi!` + Return + `ok` 发送后 xev 按序收到 `Shift_L`、`H`（state 0x1）、`i`、`Shift_L`、`exclam`（state 0x1）、`Return`、`o`、`k`；剪贴板粘贴 `你好！中文` 发送后 xev 经空闲 keycode 248 收到 Unicode keysym `0x1004f60/0x100597d/0x100ff01/0x1004e2d/0x1006587`，Toast `已发送 5 个字符到远端` 且输入框清空；详见 `docs/screenshots/desktop-text-input/verification.txt`。
- 限制：输入法组合在主控端弹窗内完成（本地输入法/粘贴提交后整段发送），不支持远端画面内联候选词/组合输入与 Ctrl 组合键文本（实体键盘继续负责快捷键）；ASCII 假设 US 布局；非 ASCII 依赖被控端/应用支持 X11 Unicode keysym（Windows SendInput Unicode 已实现，Linux XTEST 临时键位映射经 xev 验证 keysym 到达，具体桌面应用兼容性未逐一验证）；Windows 应用 E2E 未重跑。

## 验证

- `flutter analyze` → `No issues found!`
- `flutter test` → 45/45 通过（11 项 `direct_endpoint_test.dart`：直连解析/解析结果/指纹与 TOFU/纯 Dart SHA-256 + 4 项 `DirectTrustStore` 文件/内存持久化与默认路径；4 项 `native_bridge_test.dart`：Dart 会话封装事件/帧/输入/剪贴板/文件发送/取消/暂停/关闭映射、closed 关闭事件流与关闭后发送抛 `StateError`、`MethodChannelNativeTextureBridge` 通道注册/通知/注销与异常回退、真实 DLL 加载冒烟（断言 `platform-texture`/`file-transfer`/`clipboard` 能力与 C ABI 符号 `mz_ffi_copy_latest_rgba`）；22 项 `native_session_test.dart`：真实 FFI 直连会话事件/JPEG 帧显示/统计/鼠标与键盘输入/断开、H.264 软件解码 RGBA 帧 `RawImage` 显示与诊断、平台纹理 `Texture` 切换与停止 Dart 字节拷贝、原生纹理不可用回退 RGBA 软件显示、连接错误、异常断开历史、信令地址校验与规范化、设备码模式真实 FFI+平台纹理+stats codec 保持、非法信令地址拒绝且不发起连接、设置页编辑信令地址、扩展键位/Unicode 映射、相对指针模式、快捷键说明弹窗、文件传输面板发送完成并展示记录、文件传输面板空路径提示与失败记录、文件传输面板进度/暂停/取消、文件传输面板图形文件选择器回填路径/取消保持原值/不可用 Toast、文件传输面板接收端磁盘空间不足失败原因、意外断开自动重连与 3 次失败退出、关闭自动重连/重连期间手动断开取消、剪贴板同步本地发送/远端写入/关闭忽略/重新开启、文本输入面板中文/ASCII/符号/换行键位序列；8 项 `widget_test.dart`：7 项既有回归 + TOFU 信任记录持久化/清除）。
- Rust：`cargo test -p mz-ffi` 10/10 通过（`init_app` 能力含 `h264-decode-rgba`/`platform-texture`/`file-transfer`/`clipboard`、C ABI `mz_ffi_copy_latest_rgba` 帧拷贝与错误码单测、OpenH264 编码→`decode_access_unit` 解码 RGBA 单测、输入校验、真实本地 `HostRuntime` 会话 JPEG/输入/关闭、真实本地 `HostRuntime` H.264 视频轨端到端解码 RGBA、真实本地 `HostRuntime` + `FileReceiver` 文件发送与 `file_progress` 断言、真实本地 `HostRuntime` 文件暂停/继续/取消保留分片并续传集成测试、真实本地 `HostRuntime` 接收端空间不足拒绝集成测试、真实本地 `HostRuntime` 剪贴板文本双向交换集成测试）；`cargo test -p mz-lan --lib` 26 项（含取消保留分片、控制标志与空间不足拒绝/原因映射测试）；`cargo test -p mz-lan --test file_transfer_flow` 2 项；`cargo test -p mz-core --lib` 56 项（含 `available_space` 测试）；`cargo test -p mz-win-core --lib` 40 项；`cargo clippy -p mz-core -p mz-lan -p mz-ffi -p mz-win-core --all-targets -- -D warnings` 通过。
- Linux 构建与端到端：`flutter build linux --debug`（Debian）成功并自动打包 `bundle/lib/libmz_ffi.so`；`flutter test` 在 Windows 通过 45 项；真实直连/设备码/输入/文件传输（含进度/暂停/取消、图形文件选择器与接收端磁盘空间预检）/自动重连/剪贴板同步/文本输入端到端验证见下。
- 详细记录：[docs/screenshots/desktop/verification.txt](../../docs/screenshots/desktop/verification.txt)（T4.5）、[docs/screenshots/desktop-t4-6-7/verification.txt](../../docs/screenshots/desktop-t4-6-7/verification.txt)（T4.6/T4.7）、[docs/screenshots/ffi/verification.txt](../../docs/screenshots/ffi/verification.txt)（T4.2）、[docs/screenshots/desktop-ffi-session/verification.txt](../../docs/screenshots/desktop-ffi-session/verification.txt)（T4.3 阶段一/T4.4）、[docs/screenshots/desktop-ffi-h264/verification.txt](../../docs/screenshots/desktop-ffi-h264/verification.txt)（T4.3 阶段二 H.264 软件解码/RGBA 显示）、[docs/screenshots/desktop-ffi-e2e-tofu/verification.txt](../../docs/screenshots/desktop-ffi-e2e-tofu/verification.txt)（T4.3 视频轨端到端/T4.7 TOFU 持久化）、[docs/screenshots/desktop-platform-texture/verification.txt](../../docs/screenshots/desktop-platform-texture/verification.txt)（T4.3 阶段三平台纹理/Linux runner 自动构建/真实直连端到端与截图）、[docs/screenshots/desktop-device-code/verification.txt](../../docs/screenshots/desktop-device-code/verification.txt)（设备码模式真实 FFI 会话与信令服务器配置/真实端到端与截图）、[docs/screenshots/desktop-input/verification.txt](../../docs/screenshots/desktop-input/verification.txt)（T4.4 扩展键位/Unicode/相对指针/快捷键说明与真实端到端）、[docs/screenshots/desktop-file-transfer/verification.txt](../../docs/screenshots/desktop-file-transfer/verification.txt)（T4.8/L11 文件传输面板与 Linux 被控端文件接收与真实端到端）、[docs/screenshots/desktop-reconnect/verification.txt](../../docs/screenshots/desktop-reconnect/verification.txt)（T4.5/T5.6 真实会话自动重连与真实端到端）、[docs/screenshots/desktop-clipboard/verification.txt](../../docs/screenshots/desktop-clipboard/verification.txt)（T3.5/T4.4 剪贴板文本双向同步与真实端到端）、[docs/screenshots/desktop-text-input/verification.txt](../../docs/screenshots/desktop-text-input/verification.txt)（T4.4 文本输入面板与真实端到端）、[docs/screenshots/desktop-file-progress/verification.txt](../../docs/screenshots/desktop-file-progress/verification.txt)（T4.8/L11 文件传输进度、暂停/继续与取消及真实端到端）、[docs/screenshots/desktop-file-picker/verification.txt](../../docs/screenshots/desktop-file-picker/verification.txt)（T4.8/L11 文件传输图形文件选择器及真实端到端）、[docs/screenshots/desktop-file-space/verification.txt](../../docs/screenshots/desktop-file-space/verification.txt)（T4.8/L11 接收端磁盘空间预检及真实端到端）、[docs/screenshots/desktop-file-confirm/verification.txt](../../docs/screenshots/desktop-file-confirm/verification.txt)（T4.8/L11 被控端逐文件确认及真实端到端）。
- 真实 FFI 冒烟需先构建动态库并设置 `MZ_FFI_LIB_PATH`（或放到可执行文件同目录）；未找到动态库时该用例跳过，其余用例仍通过。
- `flutter build windows --debug`：当前 Windows 验证机报 `Unable to find suitable Visual Studio toolchain. Please run flutter doctor for more details.`，未产出桌面包（环境/工具链识别限制）。

## 目录结构

```
apps/desktop/
  lib/
    main.dart                     # 应用入口与根壳（背景/侧边栏/页面/浮层/直连证书弹窗；支持注入 AppState）
    theme/mz_theme.dart           # 配色、渐变、等宽字体样式
    state/app_state.dart          # 页面状态、连接校验、直连与多显示器/全屏/适配、握手流程、历史记录、文件发送记录、Toast（未加载动态库时仍为模拟）
    state/direct_endpoint.dart    # 直连地址解析、A/AAAA 解析、TLS 指纹探测、TOFU 与持久化存储（DirectTrustStore）、纯 Dart SHA-256（T4.7）
    state/native_bridge.dart      # Rust FFI Dart 封装：NativeSessionTransport/NativeSessionConnection/NativeBridge（T4.2）
    state/native_file_picker.dart # 文件传输图形文件选择器通道封装：catclaw/file_dialog（T4.8/L11）
    state/native_texture.dart     # Flutter 平台纹理桥：catclaw/texture 注册/新帧通知/注销（T4.3 阶段三）
    state/session_diagnostics.dart # 会话诊断数据模型与排查建议（T4.5）
    src/rust/                     # flutter_rust_bridge 生成的绑定（api.dart/frb_generated*.dart，勿手改）
    pages/                        # 连接设备 / 本机被控 / 历史记录 / 设置 / 远程会话
    widgets/                      # 通用控件、侧边栏、连接遮罩、请求弹窗、直连证书弹窗、桌面模拟画面、原生远端画面/键鼠采集、诊断面板、文件传输弹窗（file_transfer_dialog.dart）、文本输入弹窗（text_input_dialog.dart）、快捷键弹窗
  test/direct_endpoint_test.dart  # 直连解析/解析结果/指纹 TOFU/SHA-256/TOFU 存储单元测试（11 项）
  test/native_bridge_test.dart    # Rust FFI Dart 封装/平台纹理通道与真实 DLL 加载冒烟（4 项）
  test/native_session_test.dart   # 真实 FFI 会话（fake transport）/JPEG 帧/统计/键鼠输入/错误/断开/H.264 RGBA 帧与平台纹理显示/设备码模式与信令地址/扩展键位与相对指针/快捷键弹窗/文件传输面板（含进度/暂停/取消、图形文件选择器与空间不足失败提示）/自动重连/剪贴板同步/文本输入面板（22 项）
  test/widget_test.dart           # 界面冒烟与交互测试（8 项，含 TOFU 持久化）
  windows/ linux/                 # flutter create 生成的平台工程（含平台纹理桥、原生文件选择对话框桥 mz_file_dialog 与 mz_ffi 自动构建集成）
```

## 与 Rust 后端的边界

- T4.2 已完成 Rust FFI 边界（`crates/mz-ffi`、生成的 Dart 绑定、`NativeBridge`/`NativeSessionConnection` 封装）与真实本地主机会话的 Rust 集成测试；T4.3 阶段一已完成「域名/IP 直连」在动态库可用时接入真实 FFI 会话与 JPEG 回退帧显示，阶段二已完成 OpenH264 软件解码 H.264 视频轨为 RGBA 帧并由 Flutter `RawImage` 显示，阶段三已完成 C ABI `mz_ffi_copy_latest_rgba`、原生平台纹理（Linux `FlPixelBufferTexture` 真实端到端验证、Windows 软件像素缓冲纹理桥语法检查）与 Linux runner 自动构建打包 `libmz_ffi.so`；T4.4 已完成 Flutter 鼠标/键盘采集 → `sendInput` → Rust 控制 DataChannel；T4.7 的直连解析/证书探测函数已实现真实系统 DNS 与只读 TLS 探测，TOFU 信任记录已通过 `DirectTrustStore` 文件持久化；T4.6 的显示器列表与全屏为前端演示。T4.5 设备码模式在动态库可用时使用设置页信令服务器地址（仅内存）接入真实 FFI 会话（未加载动态库时仍使用模拟会话）；T4.8 已完成文件传输面板与 `sendFile` FFI（主控端路径输入/图形文件选择器、发送记录仅内存、接收端磁盘空间预检、终端被控端逐文件确认、Linux 被控端 `--file-dir` 接收，Linux 真实端到端验证）；T4.5/T5.6 已完成真实 FFI 会话意外断开自动重连（最多 3 次、重连界面/失败提示、遵循 `autoReconnect`、Linux 真实端到端验证）；T3.5/T4.4 已完成剪贴板文本双向同步（FFI `sendClipboard`/`clipboard` 事件、700ms 轮询/基线/去回声/工具栏与设置开关、Linux 双 Xvfb + xclip 真实端到端验证）；T4.4 已完成文本输入面板（本地输入法组合后整段发送，ASCII US 布局/Shift、中文/全角标点 Unicode keysym、换行/制表符、4096 上限，Linux 双 Xvfb + xev 真实端到端验证）；Windows D3D11VA/GPU 共享纹理、Linux 零拷贝纹理、Windows runner 实机运行、`wss://` 信令真实联调与真实被控端长时 H.264 性能基准仍未完成。
- 下一步（T4.3 后续/T4.4/T4.8 完善）：文件传输增加 GUI 被控端逐文件确认、被控端到主控端文件回传与 Android 文件面板；在具备完整 VS “Desktop development with C++” 工具链的机器上实跑 `flutter build windows` 验证 Windows 平台纹理与 `mz_ffi_build.cmake` 并实现 D3D11VA/GPU 共享纹理；评估 Linux DMA-BUF/GL 零拷贝纹理；做真实被控端长时 H.264 帧率/时延/CPU/大分辨率基准；推进远端画面内联输入法与多指手势；完成 OS 窗口全屏、真实显示器枚举、`wss://` 信令真实联调与跨网络/弱网自动重连稳定性（固定间隔/次数与 ICE restart 待增强）；文件传输文件回传与 GUI 逐文件确认（图形文件选择器/进度取消/磁盘空间预检/终端逐文件确认已于 10.41/10.42/10.43/10.45 完成；剪贴板文本同步已于 10.39 完成；本地输入法组合的文本输入面板已于 10.40 完成）。
- UI（Flutter）：连接页、设备码/历史记录、远端画面渲染、鼠标/键盘采集、全屏与诊断 HUD。
- 核心（Rust，复用现有 crates）：信令、WebRTC、屏幕捕获、JPEG/H.264 编解码、输入注入、TLS/DDNS。
- 被控端与主控端同属一个 App：被控核心由 `mz-linux` / `mz-host` 承载，Flutter 只做配置与确认交互。
