import 'dart:io';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import '../widgets/diagnostics_panel.dart';
import '../widgets/file_transfer_dialog.dart';
import '../widgets/native_remote_view.dart';
import '../widgets/overlays.dart';
import '../widgets/remote_desktop.dart';
import '../widgets/terminal_dialog.dart';
import '../widgets/text_input_dialog.dart';

Future<void> _showAudioVolumeDialog(BuildContext context, AppState state) {
  return showDialog<void>(
    context: context,
    builder: (context) => StatefulBuilder(
      builder: (context, setDialogState) => AlertDialog(
        title: const Text('远端音量'),
        content: SizedBox(
          width: 320,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text('${state.audioVolume}%'),
              Slider(
                value: state.audioVolume.toDouble(),
                min: 0,
                max: 100,
                divisions: 20,
                label: '${state.audioVolume}%',
                onChanged: (value) {
                  state.setAudioVolume(value.round());
                  setDialogState(() {});
                },
              ),
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(),
            child: const Text('关闭'),
          ),
        ],
      ),
    ),
  );
}

/// 远程会话：顶部状态条 + 远端画面 + 底部悬浮工具栏。
class SessionPage extends StatelessWidget {
  const SessionPage({super.key, required this.state});

  final AppState state;

  Future<void> _handleDrop(AppState state, DropDetails details) async {
    final paths = <String>[];
    for (final item in details.items) {
      if (item is DropFileItem && item.localPath != null) {
        paths.add(item.localPath!);
      } else if (item is DropDirectoryItem && item.localPath != null) {
        try {
          await for (final entry in Directory(
            item.localPath!,
          ).list(recursive: true, followLinks: false)) {
            if (entry is File) paths.add(entry.path);
            if (paths.length >= 100) break;
          }
        } catch (error) {
          state.addToast('读取拖入文件夹失败：$error');
        }
      }
      if (paths.length >= 100) break;
    }
    if (paths.isEmpty) {
      state.addToast('拖入内容中没有可发送的文件');
      return;
    }
    await state.sendFilesToHost(paths);
  }

  @override
  Widget build(BuildContext context) {
    void toolToast(String key) {
      if (key == 'file') {
        showFileTransferDialog(context, state);
        return;
      }
      if (key == 'clipboard') {
        state.toggleClipboardSync();
        return;
      }
      if (key == 'text') {
        showTextInputDialog(context, state);
        return;
      }
      if (key == 'terminal') {
        showTerminalDialog(context, state);
        return;
      }
      if (key == 'volume') {
        _showAudioVolumeDialog(context, state);
        return;
      }
      const messages = {
        'quality': '画质：均衡 · 1080p · 自动码率',
        'shot': '已保存远端截图到本地',
      };
      state.addToast(messages[key] ?? '已触发');
    }

    final monitor = state.selectedMonitor;
    return Container(
      color: MzColors.bg,
      child: Column(
        children: [
          if (!state.fullscreen) _SessionTopBar(state: state),
          Expanded(
            child: _NativeDropTarget(
              onDrop: (details) => _handleDrop(state, details),
              child: Container(
                color: const Color(0xFF05080E),
                padding: EdgeInsets.all(state.fullscreen ? 0 : 14),
                child: Stack(
                  children: [
                    Positioned.fill(
                      child: Container(
                        decoration: BoxDecoration(
                          borderRadius: BorderRadius.circular(
                            state.fullscreen ? 0 : 12,
                          ),
                          border: state.fullscreen
                              ? null
                              : Border.all(
                                  color: Colors.white.withValues(alpha: 0.1),
                                ),
                        ),
                        clipBehavior: Clip.antiAlias,
                        child: state.nativeSessionActive
                            ? NativeRemoteView(state: state)
                            : state.reconnecting
                            ? _ReconnectingView(state: state)
                            : RemoteDesktopMock(
                                cursorX: state.cursorX,
                                cursorY: state.cursorY,
                                onCursorMove: (offset) =>
                                    state.updateCursor(offset.dx, offset.dy),
                                resolutionWidth: monitor.width,
                                resolutionHeight: monitor.height,
                                monitorLabel: monitor.label,
                                fitMode: state.fitMode,
                              ),
                      ),
                    ),
                    Positioned(
                      left: 0,
                      right: 0,
                      bottom: 26,
                      child: Center(
                        child: _SessionToolbar(
                          fullscreen: state.fullscreen,
                          fitModeLabel: state.fitModeLabel,
                          relativePointer: state.relativePointer,
                          audioMuted: state.audioMuted,
                          onFullscreen: state.toggleFullscreen,
                          onFitMode: state.cycleFitMode,
                          onToggleRelativePointer: state.toggleRelativePointer,
                          onToggleAudio: state.toggleAudioMuted,
                          onShortcuts: () => showShortcutHelpDialog(context),
                          onTool: toolToast,
                          onDiagnostics: state.openDiagnostics,
                          onDisconnect: state.disconnect,
                        ),
                      ),
                    ),
                    if (state.diagnosticsOpen)
                      Positioned(
                        top: 12,
                        right: 12,
                        width: 340,
                        child: SessionDiagnosticsPanel(
                          state: state,
                          onClose: state.closeDiagnostics,
                        ),
                      ),
                  ],
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// 测试环境没有 desktop_drop 的原生动态库，避免在 widget test 中初始化插件。
class _NativeDropTarget extends StatelessWidget {
  const _NativeDropTarget({required this.child, required this.onDrop});

  final Widget child;
  final OnDropCallback onDrop;

  @override
  Widget build(BuildContext context) {
    if (Platform.environment['FLUTTER_TEST'] == 'true') return child;
    return DropTarget(onDrop: onDrop, child: child);
  }
}

/// 会话意外断开后的自动重连占位视图（T4.5/T5.6）。
class _ReconnectingView extends StatelessWidget {
  const _ReconnectingView({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final message = state.nativeStatusMessage;
    return Container(
      color: const Color(0xFF05080E),
      alignment: Alignment.center,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 28, vertical: 24),
        decoration: BoxDecoration(
          color: const Color(0xFF0D1420),
          borderRadius: BorderRadius.circular(14),
          border: Border.all(color: MzColors.line),
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const SizedBox(
              width: 22,
              height: 22,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: MzColors.mint,
              ),
            ),
            const SizedBox(height: 16),
            Text(
              '连接中断，正在重连（${state.reconnectAttempt}/${AppState.maxReconnectAttempts}）…',
              style: const TextStyle(
                fontSize: 14,
                fontWeight: FontWeight.w500,
                color: MzColors.text,
              ),
            ),
            const SizedBox(height: 8),
            Text(
              message != null && message.isNotEmpty
                  ? message
                  : '正在重新建立加密会话，点击「断开」可取消重连',
              textAlign: TextAlign.center,
              style: const TextStyle(fontSize: 12, color: MzColors.dim),
            ),
          ],
        ),
      ),
    );
  }
}

class _SessionTopBar extends StatelessWidget {
  const _SessionTopBar({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final endpoint = state.reconnecting
        ? '正在重连'
        : state.nativeSessionActive
        ? (state.directResolution?.preferredAddress ?? 'Rust FFI')
        : '10.0.0.108';
    return Container(
      height: 52,
      padding: const EdgeInsets.symmetric(horizontal: 16),
      decoration: BoxDecoration(
        color: const Color(0xFF0A0F17).withValues(alpha: 0.92),
        border: Border(bottom: BorderSide(color: MzColors.line)),
      ),
      child: Row(
        children: [
          _BackButton(onTap: state.disconnect),
          const SizedBox(width: 10),
          Container(
            width: 7,
            height: 7,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: MzColors.mint,
              boxShadow: [
                BoxShadow(
                  color: MzColors.mint.withValues(alpha: 0.14),
                  spreadRadius: 4,
                ),
              ],
            ),
          ),
          const SizedBox(width: 9),
          Flexible(
            child: Text(
              state.deviceName,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                fontSize: 13,
                fontWeight: FontWeight.w500,
                color: MzColors.text,
              ),
            ),
          ),
          const SizedBox(width: 9),
          Flexible(
            child: Text(
              state.deviceCode == endpoint
                  ? state.deviceCode
                  : '${state.deviceCode} · $endpoint',
              overflow: TextOverflow.ellipsis,
              style: mzMono(size: 11, color: MzColors.dim),
            ),
          ),
          const Spacer(),
          _MonitorChip(state: state),
          const SizedBox(width: 8),
          _StatChip(
            text: state.diagnostics.path,
            icon: state.diagnostics.isP2p ? Icons.bolt : Icons.route,
            good: state.diagnostics.isP2p,
          ),
          const SizedBox(width: 8),
          _StatChip(text: '${state.diagnostics.rttMs} ms'),
          const SizedBox(width: 8),
          _StatChip(
            text:
                '${state.diagnostics.resolution} · ${state.diagnostics.fps} fps',
          ),
        ],
      ),
    );
  }
}

/// 会话顶部显示器切换入口（T4.6）：多显示器时点击循环切换并更新诊断分辨率。
class _MonitorChip extends StatefulWidget {
  const _MonitorChip({required this.state});

  final AppState state;

  @override
  State<_MonitorChip> createState() => _MonitorChipState();
}

class _MonitorChipState extends State<_MonitorChip> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final monitor = widget.state.selectedMonitor;
    final canSwitch = remoteMonitors.length > 1;
    return MouseRegion(
      cursor: canSwitch ? SystemMouseCursors.click : SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: canSwitch ? widget.state.cycleMonitor : null,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 5),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(8),
            color: _hovered
                ? Colors.white.withValues(alpha: 0.07)
                : MzColors.white03,
            border: Border.all(color: MzColors.line),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(
                Icons.desktop_windows_outlined,
                size: 13,
                color: MzColors.muted,
              ),
              const SizedBox(width: 5),
              Text(
                monitor.label,
                style: const TextStyle(fontSize: 11, color: MzColors.muted),
              ),
              if (canSwitch) ...[
                const SizedBox(width: 2),
                const Icon(
                  Icons.arrow_drop_down,
                  size: 14,
                  color: MzColors.dim,
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _BackButton extends StatefulWidget {
  const _BackButton({required this.onTap});

  final VoidCallback onTap;

  @override
  State<_BackButton> createState() => _BackButtonState();
}

class _BackButtonState extends State<_BackButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 150),
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(8),
            color: _hovered
                ? Colors.white.withValues(alpha: 0.06)
                : Colors.transparent,
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                Icons.keyboard_arrow_left,
                size: 16,
                color: _hovered ? MzColors.text : MzColors.muted,
              ),
              const SizedBox(width: 4),
              Text(
                '断开',
                style: TextStyle(
                  fontSize: 12.5,
                  color: _hovered ? MzColors.text : MzColors.muted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _StatChip extends StatelessWidget {
  const _StatChip({required this.text, this.icon, this.good = false});

  final String text;
  final IconData? icon;
  final bool good;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 5),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(8),
        color: good ? MzColors.mint.withValues(alpha: 0.08) : MzColors.white03,
        border: Border.all(
          color: good ? MzColors.mint.withValues(alpha: 0.28) : MzColors.line,
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (icon != null) ...[
            Icon(
              icon,
              size: 13,
              color: good ? const Color(0xFF9AF3D8) : MzColors.muted,
            ),
            const SizedBox(width: 5),
          ],
          Text(
            text,
            style: good
                ? const TextStyle(fontSize: 11, color: Color(0xFF9AF3D8))
                : mzMono(size: 11, color: MzColors.muted),
          ),
        ],
      ),
    );
  }
}

class _SessionToolbar extends StatelessWidget {
  const _SessionToolbar({
    required this.fullscreen,
    required this.fitModeLabel,
    required this.relativePointer,
    required this.audioMuted,
    required this.onFullscreen,
    required this.onFitMode,
    required this.onToggleRelativePointer,
    required this.onToggleAudio,
    required this.onShortcuts,
    required this.onTool,
    required this.onDiagnostics,
    required this.onDisconnect,
  });

  final bool fullscreen;
  final String fitModeLabel;
  final bool relativePointer;
  final bool audioMuted;
  final VoidCallback onFullscreen;
  final VoidCallback onFitMode;
  final VoidCallback onToggleRelativePointer;
  final VoidCallback onToggleAudio;
  final VoidCallback onShortcuts;
  final ValueChanged<String> onTool;
  final VoidCallback onDiagnostics;
  final VoidCallback onDisconnect;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(6),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(15),
        color: const Color(0xFF0C121C).withValues(alpha: 0.82),
        border: Border.all(color: Colors.white.withValues(alpha: 0.13)),
        boxShadow: [
          BoxShadow(
            color: Colors.black.withValues(alpha: 0.45),
            blurRadius: 40,
            offset: const Offset(0, 16),
          ),
        ],
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          _ToolButton(
            icon: fullscreen ? Icons.fullscreen_exit : Icons.fullscreen,
            label: fullscreen ? '退出全屏' : '全屏',
            onTap: onFullscreen,
          ),
          Tooltip(
            message: '分辨率适配：$fitModeLabel',
            child: _ToolButton(
              icon: Icons.aspect_ratio,
              label: '适配',
              onTap: onFitMode,
            ),
          ),
          _ToolButton(
            icon: Icons.tune,
            label: '画质',
            onTap: () => onTool('quality'),
          ),
          _ToolButton(
            icon: Icons.content_paste_outlined,
            label: '剪贴板',
            onTap: () => onTool('clipboard'),
          ),
          _ToolButton(
            icon: Icons.text_fields_outlined,
            label: '文本',
            onTap: () => onTool('text'),
          ),
          _ToolButton(
            icon: audioMuted ? Icons.volume_off_outlined : Icons.volume_up_outlined,
            label: audioMuted ? '取消静音' : '静音',
            onTap: onToggleAudio,
          ),
          _ToolButton(
            icon: Icons.graphic_eq,
            label: '音量',
            onTap: () => onTool('volume'),
          ),
          _ToolButton(
            icon: Icons.monitor_heart_outlined,
            label: '诊断',
            onTap: onDiagnostics,
          ),
          _ToolButton(
            icon: Icons.folder_outlined,
            label: '文件',
            onTap: () => onTool('file'),
          ),
          _ToolButton(
            icon: Icons.terminal_outlined,
            label: '终端',
            onTap: () => onTool('terminal'),
          ),
          Tooltip(
            message: relativePointer
                ? '相对指针：按鼠标位移增量控制远端（点击切换绝对定位）'
                : '绝对指针：按画面坐标定位远端（点击切换相对位移）',
            child: _ToolButton(
              icon: Icons.mouse_outlined,
              label: relativePointer ? '绝对指针' : '相对指针',
              onTap: onToggleRelativePointer,
            ),
          ),
          _ToolButton(
            icon: Icons.keyboard_outlined,
            label: '快捷键',
            onTap: onShortcuts,
          ),
          _ToolButton(
            icon: Icons.photo_camera_outlined,
            label: '截图',
            onTap: () => onTool('shot'),
          ),
          Container(
            width: 1,
            height: 20,
            color: MzColors.line,
            margin: const EdgeInsets.symmetric(horizontal: 3),
          ),
          _ToolButton(
            icon: Icons.power_settings_new,
            label: '断开',
            danger: true,
            onTap: onDisconnect,
          ),
        ],
      ),
    );
  }
}

class _ToolButton extends StatefulWidget {
  const _ToolButton({
    required this.icon,
    required this.label,
    required this.onTap,
    this.danger = false,
  });

  final IconData icon;
  final String label;
  final VoidCallback onTap;
  final bool danger;

  @override
  State<_ToolButton> createState() => _ToolButtonState();
}

class _ToolButtonState extends State<_ToolButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final Color baseColor = widget.danger
        ? const Color(0xFFFFB3BA)
        : MzColors.muted;
    final Color color = _hovered
        ? (widget.danger ? const Color(0xFFFFB3BA) : Colors.white)
        : baseColor;

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 7),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(10),
            color: _hovered
                ? (widget.danger
                      ? MzColors.red.withValues(alpha: 0.15)
                      : Colors.white.withValues(alpha: 0.08))
                : Colors.transparent,
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(widget.icon, size: 15, color: color),
              const SizedBox(width: 7),
              Text(
                widget.label,
                style: TextStyle(fontSize: 11.5, color: color),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
