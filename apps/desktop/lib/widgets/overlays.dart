import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import 'common.dart';

/// 连接握手遮罩：雷达动画 + 四步进度。
class ConnectingOverlay extends StatelessWidget {
  const ConnectingOverlay({super.key, required this.state});

  final AppState state;

  static const steps = [
    '通过局域网交换 SDP',
    'ICE 打洞 · P2P 直连',
    'DTLS 端到端加密',
    '协商画面与输入通道',
  ];

  @override
  Widget build(BuildContext context) {
    return Positioned.fill(
      child: Container(
        color: const Color(0xFF060A11).withValues(alpha: 0.9),
        alignment: Alignment.center,
        padding: const EdgeInsets.all(30),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const RadarPulse(size: 130, coreSize: 64),
            const SizedBox(height: 20),
            const Text(
              '正在建立安全连接',
              style: TextStyle(
                fontSize: 19,
                fontWeight: FontWeight.w600,
                color: MzColors.text,
              ),
            ),
            const SizedBox(height: 6),
            Text(
              '${state.deviceName} · ${state.deviceCode}',
              style: const TextStyle(fontSize: 12.5, color: MzColors.muted),
            ),
            const SizedBox(height: 22),
            SizedBox(
              width: 320,
              child: Column(
                children: [
                  for (var i = 0; i < steps.length; i++)
                    Padding(
                      padding: const EdgeInsets.only(bottom: 8),
                      child: _StepRow(
                        index: i,
                        text: steps[i],
                        step: state.connectingStep,
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _StepRow extends StatelessWidget {
  const _StepRow({required this.index, required this.text, required this.step});

  final int index;
  final String text;
  final int step;

  @override
  Widget build(BuildContext context) {
    final done = index < step;
    final active = index == step;

    final Color textColor = done
        ? const Color(0xFF9BEED6)
        : (active ? Colors.white : MzColors.dim);
    final Color bg = active
        ? MzColors.accent.withValues(alpha: 0.1)
        : Colors.transparent;
    final Color border = active
        ? MzColors.accent.withValues(alpha: 0.24)
        : Colors.transparent;

    return AnimatedContainer(
      duration: const Duration(milliseconds: 220),
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(11),
        color: bg,
        border: Border.all(color: border),
      ),
      child: Row(
        children: [
          Container(
            width: 22,
            height: 22,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: done
                  ? MzColors.mint.withValues(alpha: 0.16)
                  : active
                  ? MzColors.accent.withValues(alpha: 0.25)
                  : Colors.white.withValues(alpha: 0.06),
            ),
            child: done
                ? const Icon(Icons.check, size: 13, color: MzColors.mint)
                : Text(
                    '${index + 1}',
                    style: TextStyle(
                      fontSize: 10,
                      color: active ? const Color(0xFFFFD0B5) : MzColors.muted,
                    ),
                  ),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Text(text, style: TextStyle(fontSize: 12, color: textColor)),
          ),
        ],
      ),
    );
  }
}

/// 本机被控确认弹窗（SAS 6 位确认码）。
class RequestDialog extends StatelessWidget {
  const RequestDialog({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return Positioned.fill(
      child: Stack(
        alignment: Alignment.center,
        children: [
          Positioned.fill(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: () => state.closeRequestDialog(accepted: false),
              child: Container(
                color: const Color(0xFF03060B).withValues(alpha: 0.72),
              ),
            ),
          ),
          Container(
            width: 410,
            constraints: const BoxConstraints(maxWidth: 410),
            margin: const EdgeInsets.all(20),
            padding: const EdgeInsets.all(26),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(22),
              gradient: const LinearGradient(
                begin: Alignment.topLeft,
                end: Alignment.bottomRight,
                colors: [Color(0xFF141D2C), Color(0xFF0C121C)],
              ),
              border: Border.all(color: Colors.white.withValues(alpha: 0.13)),
              boxShadow: [
                BoxShadow(
                  color: Colors.black.withValues(alpha: 0.65),
                  blurRadius: 100,
                  offset: const Offset(0, 40),
                ),
              ],
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const IconBadge(
                  icon: Icons.shield_outlined,
                  color: MzColors.accent2,
                  size: 46,
                  radius: 14,
                  iconSize: 22,
                ),
                const SizedBox(height: 16),
                const Text(
                  '收到连接请求',
                  style: TextStyle(
                    fontSize: 18,
                    fontWeight: FontWeight.w600,
                    color: MzColors.text,
                  ),
                ),
                const SizedBox(height: 6),
                Text.rich(
                  TextSpan(
                    style: const TextStyle(
                      fontSize: 12.5,
                      height: 1.7,
                      color: MzColors.muted,
                    ),
                    children: [
                      const TextSpan(text: '设备 '),
                      const TextSpan(
                        text: '猫爪平板',
                        style: TextStyle(
                          color: Colors.white,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const TextSpan(text: '（'),
                      TextSpan(
                        text: 'MZ-7A2C',
                        style: mzMono(size: 12, color: MzColors.muted),
                      ),
                      const TextSpan(text: '）请求控制本机。\n请核对对方的 6 位确认码，一致后再接受。'),
                    ],
                  ),
                ),
                const SasBox(code: '729 416'),
                const SizedBox(height: 12),
                Row(
                  children: [
                    Expanded(
                      child: MzButton(
                        label: '拒绝',
                        expand: true,
                        onPressed: () =>
                            state.closeRequestDialog(accepted: false),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: MzButton(
                        label: '接受连接',
                        icon: Icons.check,
                        variant: MzButtonVariant.primary,
                        expand: true,
                        onPressed: () =>
                            state.closeRequestDialog(accepted: true),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// T4.4：会话快捷键与输入能力说明弹窗。
Future<void> showShortcutHelpDialog(BuildContext context) {
  return showDialog<void>(
    context: context,
    builder: (context) => const _ShortcutHelpDialog(),
  );
}

class _ShortcutHelpDialog extends StatelessWidget {
  const _ShortcutHelpDialog();

  static const rows = <(String, String)>[
    (
      '鼠标',
      '移动 / 左键 / 中键 / 右键 / 纵向与横向滚轮；工具栏「相对指针」按位移增量控制远端指针，再点切换回绝对定位。',
    ),
    (
      '键盘',
      'ASCII 可打印字符（大写字母自动配合 Shift）、Ctrl/Alt/Shift/Meta 组合键；非 ASCII 字符发送 X11 Unicode keysym（Windows SendInput Unicode / Linux XTEST 临时键位映射）；工具栏「文本」可打开文本输入面板，用本地系统输入法组合中文后整段逐字符发送。',
    ),
    (
      '功能键',
      'F1–F24、方向键、Home/End/PageUp/PageDown、Insert/Delete、Tab/Enter/Backspace/Esc、PrintScreen/Pause/ContextMenu。',
    ),
    (
      '锁定与小键盘',
      'CapsLock、NumLock、ScrollLock、数字小键盘 0–9 与 + - * / . 及小键盘回车。',
    ),
    (
      '安全注意',
      'Ctrl+Alt+Del 为 Windows 安全注意序列，应用无法捕获或注入；锁屏 / UAC 安全桌面输入受 T3.8 限制。',
    ),
    (
      '尚未支持',
      '远端画面内联输入法组合（候选词上屏，现通过「文本」面板以本地输入法组合后发送）与多指手势仍在后续计划中；剪贴板文本同步与文件传输已可用。',
    ),
  ];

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
                  icon: Icons.keyboard_outlined,
                  color: MzColors.accent2,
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
                        '快捷键说明',
                        style: TextStyle(
                          fontSize: 17,
                          fontWeight: FontWeight.w600,
                          color: MzColors.text,
                        ),
                      ),
                      SizedBox(height: 3),
                      Text(
                        '以下为当前 PC 主控端支持采集并转发到被控端的输入能力。',
                        style: TextStyle(fontSize: 12, color: MzColors.muted),
                      ),
                    ],
                  ),
                ),
              ],
            ),
            const SizedBox(height: 16),
            for (var i = 0; i < rows.length; i++) ...[
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: 86,
                    child: Text(
                      rows[i].$1,
                      style: const TextStyle(
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                      ),
                    ),
                  ),
                  Expanded(
                    child: Text(
                      rows[i].$2,
                      style: const TextStyle(
                        fontSize: 12,
                        height: 1.55,
                        color: MzColors.muted,
                      ),
                    ),
                  ),
                ],
              ),
              if (i != rows.length - 1)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 8),
                  child: Divider(height: 1, color: MzColors.line),
                ),
            ],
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
