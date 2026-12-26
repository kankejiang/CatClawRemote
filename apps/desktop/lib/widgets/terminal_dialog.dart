import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import 'common.dart';

Future<void> showTerminalDialog(BuildContext context, AppState state) {
  return showDialog<void>(
    context: context,
    builder: (_) => TerminalDialog(state: state),
  );
}

class TerminalDialog extends StatefulWidget {
  const TerminalDialog({super.key, required this.state});

  final AppState state;

  @override
  State<TerminalDialog> createState() => _TerminalDialogState();
}

class _TerminalDialogState extends State<TerminalDialog> {
  final TextEditingController _input = TextEditingController();
  final ScrollController _outputScroll = ScrollController();

  @override
  void initState() {
    super.initState();
    widget.state.addListener(_onStateChanged);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && !widget.state.terminalOpen) {
        widget.state.openTerminal();
      }
    });
  }

  @override
  void dispose() {
    widget.state.removeListener(_onStateChanged);
    _input.dispose();
    _outputScroll.dispose();
    super.dispose();
  }

  void _onStateChanged() {
    if (!mounted || !_outputScroll.hasClients) return;
    _outputScroll.jumpTo(_outputScroll.position.maxScrollExtent);
  }

  void _send() {
    final text = _input.text;
    if (text.trim().isEmpty) return;
    widget.state.sendTerminalLine(text);
    _input.clear();
    _onStateChanged();
  }

  @override
  Widget build(BuildContext context) {
    return Dialog(
      backgroundColor: const Color(0xFF0A0F18),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(color: MzColors.line),
      ),
      child: SizedBox(
        width: 780,
        height: 560,
        child: ListenableBuilder(
          listenable: widget.state,
          builder: (context, _) {
            final state = widget.state;
            final output = state.terminalOutput;
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(18, 14, 12, 10),
                  child: Row(
                    children: [
                      const Icon(
                        Icons.terminal_outlined,
                        color: MzColors.accent,
                        size: 20,
                      ),
                      const SizedBox(width: 8),
                      const Text(
                        '远程终端',
                        style: TextStyle(
                          color: MzColors.text,
                          fontSize: 15,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const SizedBox(width: 10),
                      Text(
                        state.terminalOpen
                            ? '${state.terminalBackend.isEmpty ? '运行中' : state.terminalBackend} · 运行中'
                            : state.terminalError.isEmpty
                            ? '未打开'
                            : '已退出',
                        style: const TextStyle(
                          fontSize: 11,
                          color: MzColors.muted,
                        ),
                      ),
                      const Spacer(),
                      MzButton(
                        label: '复制',
                        size: MzButtonSize.sm,
                        onPressed: () => state.copyText(
                          state.terminalOutput,
                          toastText: '终端输出已复制',
                        ),
                      ),
                      const SizedBox(width: 8),
                      MzButton(
                        label: '清空',
                        size: MzButtonSize.sm,
                        onPressed: state.clearTerminal,
                      ),
                      const SizedBox(width: 8),
                      MzButton(
                        label: state.terminalOpen ? '关闭终端' : '重新打开',
                        size: MzButtonSize.sm,
                        variant: MzButtonVariant.danger,
                        onPressed: state.terminalOpen
                            ? state.closeTerminal
                            : state.openTerminal,
                      ),
                      const SizedBox(width: 8),
                      MzButton(
                        label: '关闭面板',
                        size: MzButtonSize.sm,
                        onPressed: () => Navigator.of(context).pop(),
                      ),
                    ],
                  ),
                ),
                Divider(height: 1, color: MzColors.line),
                Expanded(
                  child: Container(
                    color: const Color(0xFF05080E),
                    padding: const EdgeInsets.all(12),
                    child: output.isEmpty
                        ? const Center(
                            child: Text(
                              '等待终端输出…',
                              style: TextStyle(
                                color: MzColors.dim,
                                fontSize: 12,
                              ),
                            ),
                          )
                        : SingleChildScrollView(
                            controller: _outputScroll,
                            child: SelectableText(
                              output,
                              style: const TextStyle(
                                color: Color(0xFFD9E2F0),
                                fontFamily: 'monospace',
                                fontSize: 12,
                                height: 1.35,
                              ),
                            ),
                          ),
                  ),
                ),
                Padding(
                  padding: const EdgeInsets.fromLTRB(12, 10, 12, 12),
                  child: Row(
                    children: [
                      Expanded(
                        child: TextField(
                          controller: _input,
                          autofocus: true,
                          enabled: state.terminalOpen,
                          style: const TextStyle(
                            color: MzColors.text,
                            fontFamily: 'monospace',
                            fontSize: 13,
                          ),
                          decoration: const InputDecoration(
                            isDense: true,
                            hintText: '输入命令，回车发送',
                          ),
                          onSubmitted: (_) => _send(),
                        ),
                      ),
                      const SizedBox(width: 8),
                      MzButton(
                        label: '发送',
                        icon: Icons.send_outlined,
                        onPressed: state.terminalOpen ? _send : null,
                      ),
                    ],
                  ),
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}
