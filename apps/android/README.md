# Android 主控端（Kotlin 原生）

当前仅占位，尚未生成 Gradle 工程。P1 第 4 周在 Android Studio 中生成后提交。

## 技术选型

- 语言：Kotlin，UI 用 Jetpack Compose。
- 最低 API：Android 8.0（API 26）。
- 与 Windows 的互通：标准 WebRTC（`io.github.webrtc-sdk:android` 或官方 `org.webrtc:google-webrtc` 的维护镜像，引入前核对许可与维护状态）。
- 视频解码：WebRTC SDK 内部 MediaCodec 硬解，渲染到 `SurfaceView`（或 `SurfaceViewRenderer`）。
- 网络：信令 WebSocket（OkHttp）+ WebRTC ICE（STUN/TURN）。
- **不引入 Rust/JNI**；两端共享的只是 `docs/protocol.md` 中的信令 JSON 与 H.264 码流。

## 工程建议

```
apps/android/
  settings.gradle.kts
  build.gradle.kts
  app/
    src/main/java/com/maozhua/remote/
      ui/            # Compose：连接页、控制页、设置
      signaling/     # WebSocket 信令客户端、信封编解码
      rtc/           # PeerConnection、DataChannel
      input/         # 触控板模式、直接触控、虚拟键盘、组合键
      session/       # 会话状态机、重连、统计
```

## 功能要点

- 连接页：输入 9 位设备码 + 密码、扫码（可选）、最近连接。
- 控制页：全屏渲染、触控板（相对移动 + 双指滚动 + 长按右键）、直接触控、捏合缩放、虚拟键盘、快捷键栏。
- 设置：画质档位（流畅/均衡/高清）、剪贴板开关、统计 HUD（RTT/码率/FPS/直连或中继）。
- 稳定性：切网（Wi-Fi ↔ 5G）自动 ICE restart，3 秒内恢复。

## 验收要点

- 1080p30 在主流 Android 10+ 真机稳定 30 FPS。
- 触控操作跟手，鼠标点击/滚轮/右键/文本输入/中文输入法（被控端本机输入法）可用。
- 无被控能力、不申请 MediaProjection/无障碍权限。

> 开发计划见 `docs/development-plan.md`（E5）。