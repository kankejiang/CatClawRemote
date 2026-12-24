# 猫爪远程 v0.1.0 技术预览

猫爪远程（CatClawRemote）首个公开技术预览版，采用 MIT 协议。当前版本聚焦**局域网直连**与**域名/IP 直连（WSS + 证书指纹 TOFU）**，覆盖 Android 主控端、Windows 被控端/Windows 桌面主控端与 Linux 被控端/Linux 桌面主控端。

> 这是技术预览版，不是生产级正式版。公网 Cloudflare Tunnel 穿透、真实 DDNS/ACME 账号联调尚未完成，请先在受信局域网或自己的测试网络中试用。

> 2026-12-24 修订：Android 端已移除全部硬编码演示数据（首页/设备页的示例设备、默认示例设备码、假连接请求与未实现的扫码/发现入口），最近连接与已配对电脑改为本机真实持久化记录；`CatClawRemote-0.1.0-android.apk` 与校验和已同步更新，请重新下载 Android 包。

> 2026-12-24 连接方案修订：三端主控界面统一简化为「IP/域名 + 连接码」，支持 IPv4 / IPv6 与域名（含 DDNS）。被控端提供永久连接码与临时连接码：永久连接码升级为 `MZP1.` 开头的 AES-256-GCM 加密长令牌（内含签发时间、设备码与设备名，由本机 Ed25519 设备身份派生密钥加密，仅本机可生成/校验，可重复使用，旧 6 位永久码自动迁移）；临时连接码为每次启动随机生成的 6 位数字，本次会话结束后立即失效且不能再连接。被控端启动后发布本机状态文件，PC 桌面端「本机被控」页展示真实连接码，点击连接码弹出详情弹窗并提供「复制连接码」按钮；未启动被控端时提示启动方式。三端安装包与校验和已同步更新，请重新下载。

## 下载文件

| 平台 | 文件 | 说明 |
| --- | --- | --- |
| Android | `CatClawRemote-0.1.0-android.apk` | Android 8.0+（API 26+）主控端，使用测试证书签名的 release 构建，可直接安装 |
| Windows x64 | `CatClawRemote-0.1.0-windows-x64.zip` | Flutter 桌面主控端 `mz_desktop.exe` + Windows 被控端 `mz-host.exe` + 文档 |
| Linux x64 | `CatClawRemote-0.1.0-linux-x64.tar.gz` | Flutter Linux 桌面端 + `mz-linux-host` 等 Rust 工具 + 文档（X11/Xorg，Ubuntu 22.04 构建） |

每个压缩包同目录提供 `.sha256` 校验文件，全部产物另附 `SHA256SUMS.txt`。

## 主要功能

### PC 桌面端（Flutter Desktop + Rust FFI）

- 真实 FFI 远程会话：IP/域名 + 连接码直连（6 位临时码或 `MZP1.` 加密永久长令牌），支持局域网 `ws://`（默认 8080）与 `wss://`（8443 + SHA-256 证书指纹 TOFU）
- 连接页仅保留 IP/域名与连接码两个输入框，支持 IPv4 / IPv6 裸地址与 DDNS 域名
- 「本机被控」页读取被控端发布的本机状态文件，展示设备信息、运行状态与真实连接码；点击连接码卡片弹出详情弹窗并支持一键复制
- 远端画面：H.264 视频轨（OpenH264 软件解码 RGBA，经平台纹理显示；原生桥不可用时回退 `RawImage`）与 JPEG 回退
- 输入：鼠标移动/按键/滚轮、键盘扩展键位、Unicode 字符、相对/绝对指针、中文文本输入面板
- 会话能力：剪贴板文本双向同步、文件传输（图形选择器、进度、暂停/取消、断点续传、磁盘空间提示）、自动重连、诊断面板与历史记录
- 远程会话内可切换显示器、适配/铺满、全屏与快捷键说明

### Windows 被控端（`mz-host.exe`）

- Windows.Graphics.Capture（WGC）截屏并自动回退 GDI；Media Foundation H.264 硬件优先/软件回退，PLI/FIR 按需关键帧，TWCC/GCC 自适应码率
- SendInput 键鼠与 Unicode 输入、剪贴板同步、文件接收（`--file-dir`）、隐私屏（`--privacy-screen`）
- 多显示器枚举/选择与 Per-Monitor V2 DPI 感知、系统音频采集后端（`--audio`，主控端播放尚未接入）
- WSS 直连网关（自签证书/TOFU 或 ACME）、DDNS 更新器配置、Windows 服务/Agent 服务化安装

### Linux 被控端（`mz-linux-host`）

- X11/Xorg 截屏 + XTEST 键鼠注入，OpenH264 H.264 视频轨（JPEG 回退）与自适应码率
- 剪贴板文本双向同步、文件接收（`--file-dir`）与逐文件终端确认、隐私屏（`--privacy-screen`）
- WSS 直连网关、DDNS/ACME 配置入口

### Android 主控端

- Kotlin + Jetpack Compose 原生界面，接入真实 WebRTC 会话（OkHttp 信令 + WebRTC Android SDK）
- 连接页只填 IP/域名与连接码（`MZP1.` 加密永久长令牌或 6 位临时码）；临时连接码失效后自动停止重连并提示
- H.264 视频显示、直接触摸/双指滚轮/捏合缩放、虚拟键盘与 F1–F12、外接鼠标、剪贴板文本同步、断线自动重连
- 全新淡黄色纸底猫咪应用图标

### 网络与安全

- 局域网 `ws://` 与直连 `wss://`（自签证书指纹固定 TOFU）；双栈 DNS（A/AAAA）+ Happy Eyeballs v2
- Ed25519 设备身份、SDP DTLS 指纹签名/验签、首次配对 6 位 SAS 确认码
- 永久连接码与临时连接码：永久码为 `MZP1.` 加密长令牌（AES-256-GCM，设备身份派生密钥，内含设备信息，持久化并可自动迁移旧 6 位文件）；临时码每次启动随机生成 6 位数字，会话结束后立即失效
- 被控端连接/文件确认、连接码错误退避、日志脱敏、防诈骗提示
- MIT 许可证与第三方依赖许可清单

## 快速开始（局域网）

1. 在 Windows 上解压 `CatClawRemote-0.1.0-windows-x64.zip`，运行被控端：

   ```powershell
   .\mz-host.exe --bind 0.0.0.0:8080
   ```

   Linux 上解压 `CatClawRemote-0.1.0-linux-x64.tar.gz`，在 X11 会话中运行：

   ```bash
   ./bin/mz-linux-host --bind 0.0.0.0:8080
   ```

   不传 `--permanent-code` 时会自动读取或生成持久化的 `MZP1.` 加密永久连接码（旧 6 位文件自动迁移）。启动后终端会打印局域网地址、永久连接码和本次临时连接码（可用 `--help` 查看全部参数）。被控端同时把本机实时状态写入 `host-state.json`，供 PC 桌面端「本机被控」页展示。

2. 手机安装 `CatClawRemote-0.1.0-android.apk`，在连接页填写电脑 IP 或域名（如 `192.168.1.10` 或 `pc.example.com`）与连接码（`MZP1.` 加密永久长令牌或 6 位临时码）后连接。

3. 或运行桌面主控端：Windows 为 `mz_desktop.exe`，Linux 为 `./desktop/mz_desktop`，同样只需填写 IP/域名与连接码（可直接从「本机被控」页点击连接码弹窗复制）。永久连接码可重复使用；临时连接码在本次会话结束后失效，需向被控端获取新的临时码或改用永久连接码。

> `ws://` 为明文传输，仅建议在受信局域网内使用；跨网络或不可信网络请使用 `wss://` 直连模式（首次连接核对证书指纹），或等待后续版本支持 Cloudflare Tunnel 公网组网。更多参数见包内 `README.md` 与 `docs/`。

## 已知限制

- Cloudflare Tunnel 真实账号/域名部署、真实 DDNS/ACME 账号联调尚未验证；当前不提供公网打洞/中继。
- Windows 桌面端作为主控端使用，Windows 被控由独立进程 `mz-host.exe` 提供，尚未合并为同一窗口的双角色模式。
- Linux 仅支持 X11/Xorg，Wayland 未支持；Linux 桌面端无硬件编解码与多显示器支持。
- 音频目前仅完成 Windows 被控端采集与 WebRTC 音频轨后端，主控端音频播放 UI 尚未接入。
- 文件传输仅支持主控端 → 被控端，暂不支持回传；Android 文件面板尚未接入。
- Android 不包含演示数据：最近连接与已配对电脑均为本机真实持久化记录；扫码、局域网自动发现与应用内允许/拒绝连接请求尚未实现（对应入口已移除）；Android 仅为主控端，暂不支持被控。
- Windows 服务在已登录用户桌面会话与 UAC/锁屏安全桌面的端到端输入尚未验证。
- 本版本为技术预览，Android 包使用测试签名；后续版本签名可能变化，届时需要卸载重装。

## 许可与验证

- 许可证：MIT，详见仓库 `LICENSE` 与 `THIRD_PARTY_LICENSES.md`。
- 已知通过测试：Rust `mz-core` 65 项（含加密永久码/旧码迁移/状态文件）、`mz-lan` 10 项，Flutter 47 项（含本机被控状态读取、连接码弹窗复制与长令牌校验），Android 单元测试通过；Debian `mz-linux` 9 项及多轮双 Xvfb 端到端验证。完整记录见仓库 `docs/screenshots/` 与 `docs/development-plan.md`。

**完整变更记录：** https://github.com/kankejiang/CatClawRemote/commits/v0.1.0