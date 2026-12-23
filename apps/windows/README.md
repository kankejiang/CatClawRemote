# Windows 主控端 / 被控端 UI（WinUI 3）

当前仅占位，尚未生成工程。P1 第 4 周在 Windows 开发机上用 Visual Studio 2022 生成后提交。

## 生成方式

1. 安装 Visual Studio 2022（17.9+），勾选「Windows 应用开发」工作负载与 Windows App SDK。
2. 新建项目 → **Blank App, Packaged (WinUI 3 in Desktop)**。
3. 解决方案结构建议：

```
apps/windows/
  MaozhuaRemote.sln
  MaozhuaRemote.App/          # WinUI 3（C#）UI：托盘、连接页、控制窗口、设置
  MaozhuaRemote.Core/         # 可选：C# 侧 P/Invoke 封装与业务编排
  native/                     # 构建脚本：拷贝 mz-win-core.dll / mz-host.exe 到输出目录
```

## 与 Rust 的边界

- Rust 侧：`mz-win-core` 编译为 `cdylib`（`mz_win_core.dll`），暴露窄 C ABI：
  - 初始化 / 销毁
  - 连接、断开、事件回调（注册回调函数指针）
  - 渲染表面句柄绑定（D3D11 共享纹理 / SwapChainPanel）
- C# 侧：`DllImport` / `LibraryImport`（`DisableRuntimeMarshalling` 视情况启用）调用。
- 解码与渲染放在 Rust（D3D11VA + 共享纹理），WinUI 3 只负责 UI 与输入事件。
- 被控端界面与主控端界面同属一个 App；被控核心由 `mz-host`（Rust）承载，P1 先用户态进程，P2 再拆 Service + 会话内 Agent。

## 验收要点

- 1080p30 解码渲染延迟 ≤ 50ms（局域网总延迟目标，含解码/渲染）。
- 托盘常驻；被控端可显示设备码、一次性密码与确认弹窗。
- 全屏控制窗口可用，支持多显示器切换（P1 完成基础版）。

> 开发计划见 `docs/development-plan.md`（E4）。