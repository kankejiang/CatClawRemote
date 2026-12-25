# Android 主控端（Kotlin + Jetpack Compose）

Android 主控端按 `design/maozhua-ui-demo.html` 完成界面，并已接入真实局域网会话：**OkHttp WebSocket 信令 + WebRTC Android SDK（H.264 视频轨 + DataChannel）+ 真实 Windows 画面显示 + 触控/虚拟键盘输入**，可直接控制 `mz-host`（Windows 被控端）。

## 技术栈

- 语言：Kotlin 2.4.20（AGP 9.4.1 内置 Kotlin 支持）+ Jetpack Compose（Compose BOM 2026.09.00，Material 3）。
- 最低 API：Android 8.0（API 26）；compileSdk 37.2，targetSdk 36。
- 构建：Gradle Wrapper 9.8.0。
- 会话依赖：OkHttp 4.12.0（局域网信令 WebSocket）、`io.github.webrtc-sdk:android:125.6422.07`（libwebrtc H.264 视频轨 + DataChannel + `SurfaceViewRenderer`，含 arm64-v8a/armeabi-v7a/x86/x86_64）。
- **不引入 Rust/JNI**；与 PC 端共享 `docs/protocol.md` 的信令 JSON 与 `mz-core::stream` 的 DataChannel 协议（`hello`/`frame`/`frame_ack`/`input`/`config`/`ping`/`pong`/`clipboard`）。
- 局域网明文 `ws://` 与直连 `wss://`（TLS + 自签名证书 + TOFU 指纹固定）均支持；Manifest 中 `usesCleartextTraffic=true` 仅用于兼容 `ws://` PoC。
- 设备身份（T6.1）：`net/Ed25519.kt`（纯 Kotlin/JVM BigInteger RFC 8032 实现，无新增第三方依赖）与 `net/DeviceIdentity.kt`；首次启动生成 32 字节种子并保存到 `filesDir/device-identity.key`（Base64），`hello`/`connect_request` 携带真实 Ed25519 公钥，offer 对 DTLS 指纹签名，收到 answer 后校验主机签名（失败发送 `fingerprint_verify_failed` 并断开），通过后计算 6 位 SAS 确认码。
- 最近连接（本机持久化）：`net/RecentConnectionStore.kt`（`SharedPreferences` `recent_connections`，键为 `recent:<Base64Url(url)>:<Base64Url(code)>`，值 `Base64(name).Base64(url).Base64(code).lastConnectedAt`，最多 8 条；`InMemoryRecentConnectionStore` 供单测）。仅在真实会话 `onConnected` 成功后记录地址、设备码、主机名与时间（**不保存临时密码**）；启动时用最新一条回填地址与设备码，没有记录时输入框为空，首页与设备页不展示任何演示设备。
- 首次配对与配对记录（T6.2）：`net/PairingStore.kt`（`SharedPreferences` `device_pairings`，键 `peer:<主机公钥>`，值 `Base64(name).Base64(sas).pairedAt`；`InMemoryPairingStore` 供单测）与 `ui/screens/PairingSheet.kt`；首次连接未配对主机弹出 SAS 确认弹层（展示主机名、格式化 6 位确认码与主机公钥短标识），核对后「信任此设备」写入配对记录并继续设置远端 answer，取消/点击遮罩发送 `session_end{reason:"user_rejected"}` 并返回首页；已配对主机重连自动跳过弹层但仍验签；「我的」与「设备」页展示已配对电脑列表并可「忘记」。
- 防诈骗与隐私（T6.5）：首页常驻「防诈骗提示」横幅（公检法/客服/银行不会要求开启远程控制或共享屏幕；索要转账/验证码/下载不明 App 请停止并拨打 96110）；「我的」页新增防诈骗提示卡片，并将「隐私与安全」副标题更新为 `端到端加密 · 本地保存身份/配对 · 不采集业务数据`；Android 清单设置 `android:allowBackup="false"`，身份种子/配对记录/TOFU 指纹不进入系统云备份；日志不输出密码与剪贴板文本（剪贴板日志仅字符数）。截图见 `docs/screenshots/android-windows/android-antifraud-banner.png`、`android-antifraud-settings.png`，完整说明见 `docs/privacy.md` 与 `docs/security-review.md`。

## 构建与测试

前置：Android SDK（platform 37.2、build-tools、JDK 17+）。本机 SDK 路径写在 `apps/android/local.properties`（已被 `.gitignore` 忽略，不提交）。

```bash
cd apps/android
./gradlew assembleDebug          # 产出 app/build/outputs/apk/debug/app-debug.apk
./gradlew testDebugUnitTest      # 状态机/直连 TOFU/设备身份与 Ed25519/配对记录/失败原因映射单元测试（共 35 项）
```

Windows 下使用 `gradlew.bat`，并确保 `JAVA_HOME` 指向 JDK 17 或 21。

## 已实现界面

| 页面 | 内容 | 交互 |
| --- | --- | --- |
| 连接（首页） | 品牌头部、P2P 加密卖点、主机地址/设备码/临时密码输入、本机最近连接记录 | 填写被控端打印的地址（`ws://` 或 `wss://域名:8443/ws`）、设备码、密码，点击「连接电脑」拉起真实会话；`wss://` 探测后显示「解析结果 · A … · AAAA …」；点击最近连接记录会回填地址与设备码并返回首页（密码需重新输入）；没有记录时显示空状态提示 |
| 证书确认弹层 | 首次连接 `wss://` 时展示主机、信令 URL、A/AAAA 解析结果与分组 SHA-256 指纹；主机证书变化时展示已保存期望指纹与当前实际指纹并拒绝连接 | 首次核对后「信任并连接」（按 `host:port` 持久化 TOFU）或「取消」；指纹变化弹层可「关闭」或明确「清除信任记录」后重新确认 |
| 设备 | 本机最近连接记录（地址、设备码、上次连接时间）、已配对电脑列表 | 点击最近连接记录回填连接页；已配对电脑可「忘记」；「去连接电脑」返回首页 |
| 我的 | 本机信息卡片、画质模式分段、剪贴板同步/屏幕常亮开关、已配对设备列表、防诈骗提示卡片、隐私与关于 | 画质模式切换会保存并在会话中动态下发被控端；剪贴板同步与屏幕常亮在会话中生效；已配对设备显示主机名、公钥标识与配对时间，可点「忘记」移除记录（下次连接重新核对 SAS）；防诈骗卡片列出三条要点与 96110 |
| 连接中 | 雷达扩散动画 + 四步连接进度 | 真实连接时由信令步骤推进，首次连接失败回首页并 Toast 原因 |
| 远程会话 | 进入即横屏沉浸式全屏，真实被控端画面铺满屏幕（优先 WebRTC H.264 视频轨 + `SurfaceViewRenderer`，回退时用 `BitmapFactory` 解码 DataChannel JPEG 帧；左上角 HUD：fps/kbps/RTT/远端尺寸/缩放倍率/H.264 标识 + 坐标叠加 + 光标）、底部悬浮控制栏（鼠标/触屏模式切换、左键/右键/修饰键/键盘/断开）、居中虚拟键盘 | **鼠标模式（默认）**：触控板式相对移动光标（单指滑动/轻点左键/双击双击/长按后拖动拖拽/长按松手右键），双指上下滑动滚轮、双指捏合本地缩放；**触屏模式**：底栏点「触屏」后单指按下/移动/抬起按 Windows 触摸事件注入（`touch` 事件，触点 0），双指仍为本地缩放/滚轮；点击 HUD 循环切换画质（自动/高清/流畅）并下发 `config`（被控端重建 H.264 编码器）；剪贴板纯文本自动双向同步（可在「我的」关闭）；会话意外断线时保持会话页并显示「连接中断，正在重连（n/3）…」，退避重连最多 3 次，网络恢复/回到前台立即重试；底栏左键/右键按钮作为备用；虚拟键盘含 Shift、Fn（F1–F12）、123 数字符号层与 Ctrl/Alt/Del/Win/Tab/Esc 组合键；断开后恢复竖屏与系统栏并关闭 DataChannel/PeerConnection |

首页「连接电脑」的真实链路：`RemoteSession.connect` → OkHttp WebSocket 连 `ws://<主机IP>:8080/ws` → `hello` / `connect_request` → `session_started` → WebRTC `PeerConnection`（显式添加 recvonly 视频 transceiver）+ `control` DataChannel → 收 `hello(2300x1080)` 进入会话 → 收到远端 `VideoTrack` 后用 `SurfaceViewRenderer` 渲染 H.264 视频（`onFirstFrameRendered` 后隐藏 JPEG 回退层），同时通过 `getStats()` 读取 `inbound-rtp` 更新 HUD fps/kbps；若被控端回退 JPEG，则继续收分片帧解码显示并回 `frame_ack` → 发送 `input` / `config` / `ping` / `clipboard` 事件。`PeerConnectionFactory` 必须注入 `DefaultVideoEncoderFactory`/`DefaultVideoDecoderFactory`（否则 offer 无视频编解码器），并与 `SurfaceViewRenderer` 共享同一 `EglBase` 上下文（否则画面黑屏）。`RemoteSession` 每秒 `ping` 并由 `pong` 计算 RTT，5 秒无远端数据触发心跳超时；`AppState` 负责自动重连、退避调度、剪贴板监听/写入与前后台切换（`AppRoot` 监听生命周期与 `ConnectivityManager`）。

`wss://` 域名直连链路（T5.7）：`DirectEndpoint.parse` 解析域名/IPv4/带方括号 IPv6 与缺省端口、路径；`AppState.connectRemote` 对 `wss://` 在后台线程执行 `DirectTls.probe`——`resolveDirectHost` 通过 OkHttp `Dns`（默认 `Dns.SYSTEM`，可注入替换）解析并分离 A/AAAA，再逐地址建立只读 TLS 探测（带 SNI、不发送凭据）捕获服务器叶证书并计算 SHA-256 指纹。`DirectTls.evaluateTofu` 对比 `SharedPreferencesTofuStore`（按 `host:port` 持久化）中的记录：首次连接弹 `DirectCertSheet` 展示解析结果与分组指纹，用户核对后写入 TOFU 并继续；已信任则直接连接；指纹变化则弹出 `Mismatch` 弹层拒绝连接（不自动覆盖，需用户明确清除信任记录）。真正建立 WebSocket 时 `DirectTls.pinnedClient` 使用自定义 `PinnedTrustManager`（仅当叶证书 SHA-256 等于固定指纹时通过）与 `HostnameVerifier`（身份由 TOFU 指纹保证），`RemoteSession.connect(url, code, password, tlsFingerprint, dns)` 在后续连接与自动重连中复用该固定指纹，握手时发现证书变化会抛出「证书指纹不匹配」并拒绝连接。

首次配对与信任链路（T6.2）：`RemoteSession` 在 answer DTLS 指纹验签通过后计算 6 位 SAS，暂存待处理 answer 并通过 `onSasReady(sas, peerName, peerPubkey)` 通知 `AppState`；`AppState` 查询 `PairingStore`（`SharedPreferencesPairingStore`）——已配对公钥直接 `resolvePairing(true)` 继续 `setRemoteDescription`，未配对则弹 `PairingSheet`（显示 `123 456` 格式 SAS、主机名与 `DeviceIdentity.keyIdForPubkey(peerPubkey)`）；用户点击「信任此设备」写入 `PairedHost(pubkey, name, sas, pairedAt)` 并刷新已配对列表后继续建连，点击取消/遮罩调用 `resolvePairing(false)` 发送 `session_end{reason:"user_rejected"}` 并回到首页；「我的」页可查看/忘记配对记录。

连接失败原因映射（T6.3）：`translateConnectionFailureReason` 将 `connect_failed.reason` 转为中文提示（`bad_password` → 临时密码错误、`password_expired` → 临时密码已过期、`user_rejected` → 主机拒绝了连接、`busy` → 主机正忙、`rate_limited` → 尝试过于频繁请稍后再试、`peer_offline` → 主机不在线、`fingerprint_verify_failed` → 主机身份验签失败），由 `ConnectionReasonTest` 覆盖；配合被控端终端确认/拒绝、忙碌拒绝与密码错误退避联调。

> debug 构建包含 `debug/.../ClipboardTestReceiver`（仅用于 adb 注入/读取剪贴板做端到端验证，release 构建不包含）。

另含：底部导航（连接/设备/我的）、全局深色渐变网格背景、底部 Toast（2.2 秒自动消失）、会话期间屏幕常亮。

## 目录结构

```
apps/android/
  settings.gradle.kts / build.gradle.kts / gradle.properties
  gradle/libs.versions.toml                 # 依赖版本目录
  app/build.gradle.kts
  app/src/main/AndroidManifest.xml
  app/src/main/kotlin/com/maozhua/remote/
    MainActivity.kt                         # 入口：edge-to-edge + MzTheme + MzAppRoot
    net/RemoteProtocol.kt                   # JPEG 分片组装器（对齐 mz-core::stream）+ 虚拟按键 keysym 映射
    net/DirectTls.kt                        # 直连 URL 解析、A/AAAA 解析、TLS 证书指纹探测/TOFU 策略、Pinned TrustManager OkHttpClient
    net/Ed25519.kt                          # 纯 Kotlin/JVM Ed25519（RFC 8032）实现
    net/DeviceIdentity.kt                   # 设备身份持久化、SDP DTLS 指纹提取/签名/验签、SAS 6 位码、公钥短标识
    net/PairingStore.kt                     # 已配对主机记录（SharedPreferences device_pairings + 编码/内存实现）
    net/RecentConnectionStore.kt            # 最近成功连接记录（SharedPreferences recent_connections + 编码/内存实现；不保存密码）
    net/RemoteSession.kt                    # OkHttp 信令 + WebRTC PeerConnection/DataChannel + 帧解码/输入发送 + 身份签名/验签 + 配对等待/确认
    state/AppState.kt                       # 页面状态、真实会话接入、最近连接/配对、wss 探测/证书确认、输入转发、Toast
    ui/theme/MzTheme.kt                     # 配色、渐变、等宽字体
    ui/components/Common.kt                 # 按钮/开关/分段/输入框/面板/雷达/Toast 等
    ui/components/RealDesktop.kt            # 真实远端帧显示 + 分辨率/fps/坐标叠加 + 虚拟光标
    ui/screens/                             # Home / Devices / Settings / Connecting / Session / DirectCertSheet / PairingSheet
    ui/AppRoot.kt                           # 根组件、底部导航、生命周期/网络回调与 Toast 调度
  app/src/debug/kotlin/.../debug/ClipboardTestReceiver.kt  # debug-only：adb 剪贴板验证广播接收器
  app/src/debug/AndroidManifest.xml         # debug 专属 receiver 注册
  app/src/test/.../AppStateTest.kt          # 状态机/缩放坐标映射单元测试
  app/src/test/.../net/DirectTlsTest.kt     # URL 解析/指纹规范化/TOFU 决策/A+AAAA 分类/错误描述单元测试
  app/src/test/.../net/DeviceIdentityTest.kt # RFC 8032 向量、指纹签名/验签与篡改拒绝、SAS 跨端向量、公钥短标识、身份文件持久化
  app/src/test/.../net/PairingStoreTest.kt  # 配对记录编解码（含 Unicode/特殊字符）、非法记录拒绝、内存存储
  app/src/test/.../net/ConnectionReasonTest.kt # connect_failed/session_end 原因中文映射单元测试
```

## 连接 Windows 被控端

1. 在 Windows 上启动被控端：
   - 明文/局域网 PoC：`cargo run -p mz-host --release -- --bind 0.0.0.0:8080`（不指定 `--permanent-code` 时自动生成 `MZP1.` 加密永久连接码）
   - 直连 WSS（推荐，TLS + TOFU）：`cargo run -p mz-host --release -- --direct --tls-cert-dir <证书目录> --tls-san pc.example.com`（需交互式桌面；首次会生成并持久化自签名证书、尝试添加防火墙规则，终端打印 `wss://<主机IP>:8443/ws` 与「证书指纹 (SHA-256)」）。
2. 安装并打开 Android APK，在首页填写：
   - 主机地址：`ws://<Windows 局域网 IP>:8080/ws`，或直连模式 `wss://<域名或 IP>:8443/ws`
   - 设备码：默认 `MZ-8F3K-2Q`（或被控端 `--device-id` 指定值）
   - 临时密码：被控端 `--password` 指定值
   - `wss://` 首次连接：App 解析 A/AAAA 并探测服务器证书，弹出指纹确认弹层；请与被控端终端打印的「证书指纹 (SHA-256)」逐位核对后点击「信任并连接」。信任记录按 `host:port` 持久化，后续连接不再确认；若主机证书变化，App 将拒绝连接并展示期望/实际指纹（需明确「清除信任记录」后才可重新确认）。
3. 点击「连接电脑」后自动横屏全屏并显示真实 Windows 桌面（被控端 WGC 捕获、失败回退 GDI；默认 H.264 视频轨，HUD 显示「H.264 视频」与实时 fps/kbps）：
   - **输入模式**：底栏左侧「鼠标｜触屏」分段切换。**鼠标模式**（默认）是触控板式：滑动屏幕只按相对位移移动光标，不把触点当绝对坐标；**触屏模式**把单指按下/移动/抬起作为真实 Windows 触摸事件发送（协议 `{"k":"touch","id":0,"phase":"down|move|up|cancel","x":..,"y":..}`），由被控端 `InjectTouchInput` 注入，适合触摸友好的 Windows 应用；触屏模式不显示模拟鼠标圆圈，切换模式/断开会取消未结束的触点；
   - 单指**滑动屏幕** = 触控板式相对移动光标（带轻度加速）；轻点 = 当前光标处左键单击（立即发送）；双击 = 左键双击；
   - 长按约 0.5 秒震动后**直接松开** = 当前光标处右键单击；
   - 长按约 0.5 秒震动后**滑动屏幕** = 当前光标处按住左键拖拽，松手抬起（滑动超过 touch slop 才进入拖拽，长按后的微小抖动仍判定为右键）；
   - **外接鼠标**：悬停即移动远端光标，左键/右键/中键按下与拖拽原样转发（不走触摸长按识别），滚轮与横向滚轮映射为远端 `Wheel`；Android 14 系统会占用鼠标后退侧键作为返回（退出会话）、丢弃前进侧键；
   - **双指上下滑动** = 远端滚轮（每 22dp 一格）；
   - **双指捏合** = 本地缩放画面（1×–4×，以双指焦点为中心；放大后双指拖动平移，缩到 1× 自动还原；缩放后点击/拖拽/右键仍映射到正确远端坐标）；
   - **仅观看模式**：底栏「观看」切换；进入后停止发送鼠标/触摸/键盘/滚轮/剪贴板输入，并在顶部显示「仅观看模式 · 远端输入已暂停」，被控端也会拒绝输入，适合演示或远程协助时只看不动；
   - **触控板手感**：「我的 → 触控板手感」可调光标灵敏度与双指滚动速度（0.5×–2.0×，默认 1.0×）；
   - **显示器切换**：底栏「显示器」列出被控端所有显示器，点击可热切换到对应显示器；当前项会显示「当前」；
   - **远程应用**：底栏「应用」列出被控端可见顶层窗口，可只捕获某个窗口（如记事本/Chromium 应用）；优先使用 WGC 窗口捕获，失败回退 PrintWindow；列表首项「完整桌面」返回全屏，面板内「刷新」可重新枚举窗口；应用窗口移动后输入坐标会自动跟随；
   - **HUD 折叠**：左上角状态条可点「−」收起为「▾ 状态」，露出远端窗口顶部标题栏/菜单，再点恢复；
   - **远程终端**：底栏「终端」打开 PowerShell 控制台；输入命令后点「发送」或使用键盘发送键，输出在终端面板内滚动显示；「↑/↓」可回看最近 50 条命令。当前为管道终端 MVP（无完整 ANSI 行编辑/光标控制，Windows 被控端暂只支持 PowerShell）；断线重连后终端 Shell 继续运行并回放缓冲输出；
   - **文件发送**：底栏「文件」打开文件面板，可从系统文件选择器选文件发送到被控端（需被控端以 `--file-dir` 启用文件接收）；64KB 分块、SHA-256 校验，显示发送进度、实时速度/剩余时间与结果。会话期间前台服务会保持连接，避免系统文件选择器导致后台断网；
   - **声音**：靠 Android WebRTC AudioTrack 自动播放被控端 Opus 音频轨；被控端以 `--audio` 启用系统声音采集（本机无音频设备时可使用诊断参数 `--audio-test-tone` 验证 440Hz 测试音）。底栏「声音/静音」可随时静音远端音频；
   - **鼠标箭头**：鼠标模式连接后发送 `cursor_mode(local=true)`，Windows 被控端停止把光标合成进视频帧，改用 `cursor` 位置 + `cursor_shape` RGBA 形状消息；Android 在画面上按本地刷新率叠加真实箭头，滑动/点击反馈不再等 15fps 视频帧。旧版被控端不支持该消息时自动回退为帧内光标（`GetCursorInfo`/`DrawIconEx` 合成）；触屏模式下 Windows 隐藏光标，切回「鼠标」即可看到标准箭头；
   - 剪贴板纯文本自动双向同步（手机复制 → Windows 剪贴板；Windows 复制 → 手机剪贴板），单条上限 8000 字，可在「我的」关闭；
- 左上角 HUD 显示 `fps · kbps · RTT`（缩放时追加倍率），点击循环切换画质（自动 1600 宽/12fps/q80 → 高清 2560 宽/15fps/q92 → 流畅 1280 宽/10fps/q65；默认高清，2560×1080 被控端为 1:1），通过 `config` 消息动态下发被控端；
   - 会话中若连接意外中断（host 退出、网络断开等）：保持会话页并显示「连接中断，正在重连（n/3）…」，最多重连 3 次（1.5s/3s/4.5s 退避），网络恢复或回到前台立即重试；重连成功后恢复画面、画质配置与剪贴板同步；
   - 底部悬浮栏：鼠标/触屏模式、左键/右键（备用入口）、Ctrl/Alt/Del/Win/Tab/Esc、键盘、断开；
   - 虚拟键盘：⇧ 切换 Shift、`Fn` 切换 F1–F12、`123` 切换数字符号层、`ABC` 返回字母层，可配合修饰键发送组合键。
4. 点击底栏「断开」退出会话，自动恢复竖屏首页与系统状态栏。

## 当前状态与后续

- 已实现真实连接：Android 模拟器（`emulator-5554`）连接局域网 `mz-host`（Windows 10.0.0.110）实测通过；画面为真实 Windows 桌面（被控端 `Windows.Graphics.Capture` 捕获、失败回退 GDI；H.264 视频轨经 MediaCodec + `SurfaceViewRenderer` 渲染，`inbound-rtp` 统计约 8–12 fps / 1.2–1.6 Mbps；JPEG 回退保留），鼠标移动/点击/虚拟键盘输入、画质档位切换、双指捏合缩放、外接鼠标（悬停/左中右键与拖拽/纵横滚轮）、剪贴板双向同步与断线自动重连（含重连后 H.264 视频恢复）已在模拟器端到端验证（详见根目录 `docs/screenshots/android-windows/verification.txt`）。
- 已接入域名直连（T5.7）：`wss://` 输入、OkHttp `Dns`（默认系统 DNS，可替换）A/AAAA 解析展示、只读 TLS 探测获取叶证书 SHA-256、首次证书指纹确认弹层与 `SharedPreferences` 持久化 TOFU、自定义 `PinnedTrustManager`/`HostnameVerifier` 固定校验；已与 Windows `mz-host --direct` 在模拟器验证首次确认→H.264 会话与输入、二次连接/应用重启 TOFU 命中免确认、主机更换证书后探测拒绝与重连握手拒绝（详见 `docs/screenshots/android-windows/verification.txt` 第 14 节）。
- 被控端码率自适应已接入：host 优先跟随 Android libwebrtc 的 RTCP TWCC/GCC 带宽估计，缺失/过期时按 RR 丢包与发送阻塞回退，在线动态更新 Media Foundation H.264 目标码率（不重建编码器）；实测 15% 丢包下目标码率 2.6 Mbps → 300 kbps，移除丢包后逐级恢复 2.6 Mbps，HUD 实时 kbps 随之下调/回升（详见 `docs/screenshots/android-windows/verification.txt` 第 15 节）。
- 尚未实现（界面已移除对应演示入口）：真实扫码、局域网自动发现、应用内允许/拒绝连接请求；无音频、Android 文件传输/回传；单会话；自签证书 + TOFU（ACME/DDNS 待做）；剪贴板仅纯文本；重连为重新建立信令/WebRTC 会话（尚未做 ICE restart）；被控端 H.264 已优先硬件 MFT（不可用/失败回退软件 MFT）并响应 RTCP PLI/FIR 按需输出 IDR。
- 首页/设备页/我的页不再包含硬编码演示设备、示例设备码或假连接请求；最近连接来自真实 `onConnected` 记录，已配对电脑来自 `PairingStore`。默认连接输入为空，仅在存在最近连接记录时回填地址与设备码（临时密码永不落盘）。
- 下一步：直连方向 ACME/DDNS 与 Happy Eyeballs 双栈竞争、LX-9 Linux H.264 视频轨、局域网自动发现/真实扫码（CameraX + ML Kit）、音频/文件传输、允许/拒绝连接确认。
- 本端仅为**主控端**：无被控能力，不申请 MediaProjection / 无障碍权限。

> 开发计划见 `docs/development-plan.md`（E5）。
