import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import 'common.dart';

/// T4.4：文本输入面板（本地输入法组合后整段发送到远端）。
Future<void> showTextInputDialog(BuildContext context, AppState state) {
  return showDialog<void>(
    context: context,
    builder: (_) => TextInputDialog(state: state),
  );
}

class TextInputDialog extends StatefulWidget {
  const TextInputDialog({super.key, required this.state});

  final AppState state;

  @override
  State<TextInputDialog> createState() => _TextInputDialogState();
}

class _TextInputDialogState extends State<TextInputDialog> {
  final TextEditingController _controller = TextEditingController();
  final FocusNode _focusNode = FocusNode();

  @override
  void dispose() {
    _controller.dispose();
    _focusNode.dispose();
    super.dispose();
  }

  void _send() {
    final text = _controller.text;
    if (text.trim().isEmpty) {
      widget.state.addToast('请输入要发送的文本');
      return;
    }
    final sent = widget.state.sendNativeText(text);
    if (sent <= 0) {
      widget.state.addToast('当前会话未连接，无法发送文本');
      return;
    }
    _controller.clear();
    _focusNode.requestFocus();
  }

  @override
  Widget build(BuildContext context) {
    return Dialog(
      backgroundColor: Colors.transparent,
      insetPadding: const EdgeInsets.all(20),
      child: Container(
        width: 560,
        padding: const EdgeInsets.all(24),
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(20),
          gradient: const LinearGradient(
            begin: Alignment.topLeft,
            end: Alignment.bottomRight,
            colors: [Color(0xFF141D2C), Color(0xFF0C121C)],
          ),
          border: Border.all(color: Colors.white.withValues(alpha: 0.13)),
          boxShadow: [
            BoxShadow(
              color: Colors.black.withValues(alpha: 0.65),
              blurRadius: 90,
              offset: const Offset(0, 36),
            ),
          ],
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                const IconBadge(
                  icon: Icons.text_fields_outlined,
                  color: MzColors.accent,
                  size: 42,
                  radius: 12,
                  iconSize: 20,
                ),
                const SizedBox(width: 12),
                const Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        '文本输入',
                        style: TextStyle(
                          fontSize: 17,
                          fontWeight: FontWeight.w600,
                          color: MzColors.text,
                        ),
                      ),
                      SizedBox(height: 3),
                      Text(
                        '在下方输入框使用系统输入法组合后，整段发送到远端当前焦点窗口',
                        style: TextStyle(fontSize: 12, color: MzColors.muted),
                      ),
                    ],
                  ),
                ),
              ],
            ),
            const SizedBox(height: 16),
            Container(
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(12),
                color: const Color(0xFF05090F).withValues(alpha: 0.65),
                border: Border.all(color: MzColors.line2),
              ),
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
              child: TextField(
                controller: _controller,
                focusNode: _focusNode,
                autofocus: true,
                minLines: 3,
                maxLines: 5,
                autocorrect: false,
                enableSuggestions: false,
                style: const TextStyle(
                  fontSize: 14,
                  color: MzColors.text,
                  height: 1.4,
                ),
                cursorColor: MzColors.accent,
                decoration: const InputDecoration(
                  isDense: true,
                  border: InputBorder.none,
                  contentPadding: EdgeInsets.zero,
                  hintText: '在此输入文字（支持系统输入法中文组合、粘贴）',
                  hintStyle: TextStyle(fontSize: 14, color: Color(0xFF4E5A6C)),
                ),
              ),
            ),
            const SizedBox(height: 10),
            MzButton(
              label: '发送文本',
              icon: Icons.send_outlined,
              variant: MzButtonVariant.primary,
              expand: true,
              onPressed: _send,
            ),
            const SizedBox(height: 8),
            const Text(
              'ASCII 字符按 US 布局发送（大写与符号自动配合 Shift），中文与符号发送 X11 Unicode keysym；换行发送 Return、制表符发送 Tab。发送后清空输入框，单次最多 ${AppState.maxTextInputRunes} 个字符；Ctrl 组合键仍通过实体键盘发送。',
              style: TextStyle(fontSize: 11, color: MzColors.dim, height: 1.5),
            ),
            const SizedBox(height: 18),
            MzButton(
              label: '关闭',
              expand: true,
              onPressed: () => Navigator.of(context).pop(),
            ),
          ],
        ),
      ),
    );
  }
}
