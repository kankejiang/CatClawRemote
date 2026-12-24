import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';

/// 全局背景：深蓝黑底 + 橙/蓝/薄荷径向光晕 + 低透明网格。
class MzBackground extends StatelessWidget {
  const MzBackground({super.key});

  @override
  Widget build(BuildContext context) {
    return const Positioned.fill(
      child: IgnorePointer(child: CustomPaint(painter: _MzBackgroundPainter())),
    );
  }
}

class _MzBackgroundPainter extends CustomPainter {
  const _MzBackgroundPainter();

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = MzColors.bg);

    /// 椭圆径向光晕，与 demo 的 radial-gradient(rx ry at x y, color, transparent 70%) 对齐。
    void glow(
      Offset center,
      double rx,
      double ry,
      Color color,
      double fadeStop,
    ) {
      canvas.save();
      canvas.translate(center.dx, center.dy);
      canvas.scale(rx, ry);
      final paint = Paint()
        ..shader = RadialGradient(
          colors: [color, color.withValues(alpha: 0)],
          stops: [0.0, fadeStop],
        ).createShader(Rect.fromCircle(center: Offset.zero, radius: 1));
      canvas.drawCircle(Offset.zero, 1, paint);
      canvas.restore();
    }

    glow(
      Offset(size.width * 0.12, -size.height * 0.06),
      size.width * 0.62,
      size.height * 0.60,
      MzColors.accent.withValues(alpha: 0.16),
      0.70,
    );
    glow(
      Offset(size.width * 0.92, size.height * 1.08),
      size.width * 0.62,
      size.height * 0.60,
      const Color(0xFF4078FF).withValues(alpha: 0.16),
      0.55,
    );
    glow(
      Offset(size.width * 0.58, size.height * 0.30),
      size.width * 0.46,
      size.height * 0.46,
      MzColors.mint.withValues(alpha: 0.055),
      0.70,
    );

    final gridPaint = Paint()
      ..color = Colors.white.withValues(alpha: 0.022)
      ..strokeWidth = 1;
    for (double x = 0; x < size.width; x += 44) {
      canvas.drawLine(Offset(x, 0), Offset(x, size.height), gridPaint);
    }
    for (double y = 0; y < size.height; y += 44) {
      canvas.drawLine(Offset(0, y), Offset(size.width, y), gridPaint);
    }
  }

  @override
  bool shouldRepaint(covariant _MzBackgroundPainter oldDelegate) => false;
}

/// 面板容器：细描边 + 顶部微高光渐变。
class MzPanel extends StatelessWidget {
  const MzPanel({
    super.key,
    required this.child,
    this.padding = const EdgeInsets.all(20),
    this.radius = 16,
    this.gradient,
    this.borderColor,
  });

  final Widget child;
  final EdgeInsetsGeometry padding;
  final double radius;
  final Gradient? gradient;
  final Color? borderColor;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: padding,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(radius),
        gradient: gradient ?? MzGradients.panel,
        border: Border.all(color: borderColor ?? MzColors.line),
      ),
      child: child,
    );
  }
}

enum MzButtonVariant { normal, primary, ghost, danger, link }

enum MzButtonSize { sm, md, big }

/// 通用按钮：对应 demo 的 .btn / .btn.primary / .btn.danger / .btn.link 等。
class MzButton extends StatefulWidget {
  const MzButton({
    super.key,
    required this.label,
    this.icon,
    this.onPressed,
    this.variant = MzButtonVariant.normal,
    this.size = MzButtonSize.md,
    this.expand = false,
  });

  final String label;
  final IconData? icon;
  final VoidCallback? onPressed;
  final MzButtonVariant variant;
  final MzButtonSize size;
  final bool expand;

  @override
  State<MzButton> createState() => _MzButtonState();
}

class _MzButtonState extends State<MzButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onPressed != null;
    final isLink = widget.variant == MzButtonVariant.link;

    final double padH = switch (widget.size) {
      MzButtonSize.sm => 10,
      MzButtonSize.md => 14,
      MzButtonSize.big => 18,
    };
    final double padV = switch (widget.size) {
      MzButtonSize.sm => 6,
      MzButtonSize.md => 9,
      MzButtonSize.big => 13,
    };
    final double radius = switch (widget.size) {
      MzButtonSize.sm => 9,
      MzButtonSize.md => 11,
      MzButtonSize.big => 13,
    };
    final double fontSize = switch (widget.size) {
      MzButtonSize.sm => 11.5,
      MzButtonSize.md => 12.5,
      MzButtonSize.big => 14,
    };
    final double iconSize = widget.size == MzButtonSize.sm ? 14 : 16;

    BoxDecoration? decoration;
    Color textColor = MzColors.text;
    switch (widget.variant) {
      case MzButtonVariant.primary:
        decoration = BoxDecoration(
          borderRadius: BorderRadius.circular(radius),
          gradient: MzGradients.primaryButton,
          boxShadow: [
            BoxShadow(
              color: const Color(0xFFFF6838).withValues(alpha: 0.28),
              blurRadius: 26,
              offset: const Offset(0, 10),
            ),
          ],
        );
      case MzButtonVariant.normal:
        decoration = BoxDecoration(
          borderRadius: BorderRadius.circular(radius),
          color: Colors.white.withValues(alpha: _hovered ? 0.075 : 0.04),
          border: Border.all(
            color: Colors.white.withValues(alpha: _hovered ? 0.22 : 0.14),
          ),
        );
      case MzButtonVariant.ghost:
        decoration = BoxDecoration(
          borderRadius: BorderRadius.circular(radius),
          border: Border.all(
            color: Colors.white.withValues(alpha: _hovered ? 0.22 : 0.14),
          ),
        );
      case MzButtonVariant.danger:
        decoration = BoxDecoration(
          borderRadius: BorderRadius.circular(radius),
          color: MzColors.red.withValues(alpha: _hovered ? 0.16 : 0.08),
          border: Border.all(color: MzColors.red.withValues(alpha: 0.3)),
        );
        textColor = const Color(0xFFFFB5BC);
      case MzButtonVariant.link:
        decoration = null;
        textColor = MzColors.accent2;
    }

    Widget content = Row(
      mainAxisSize: widget.expand ? MainAxisSize.max : MainAxisSize.min,
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        if (widget.icon != null) ...[
          Icon(
            widget.icon,
            size: iconSize,
            color: isLink
                ? (widget.variant == MzButtonVariant.link
                      ? MzColors.accent2
                      : textColor)
                : textColor,
          ),
          const SizedBox(width: 7),
        ],
        Flexible(
          child: Text(
            widget.label,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: fontSize,
              fontWeight: isLink ? FontWeight.w500 : FontWeight.w500,
              color: textColor,
              decoration: isLink && _hovered
                  ? TextDecoration.underline
                  : TextDecoration.none,
              decorationColor: MzColors.accent2,
            ),
          ),
        ),
      ],
    );

    if (!isLink) {
      content = Container(
        padding: EdgeInsets.symmetric(horizontal: padH, vertical: padV),
        decoration: decoration,
        child: content,
      );
    } else {
      content = Padding(
        padding: const EdgeInsets.symmetric(horizontal: 2, vertical: 4),
        child: content,
      );
    }

    return MouseRegion(
      cursor: enabled ? SystemMouseCursors.click : SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onPressed,
        child: AnimatedOpacity(
          duration: const Duration(milliseconds: 150),
          opacity: enabled ? 1 : 0.42,
          child: widget.variant == MzButtonVariant.primary
              ? AnimatedScale(
                  scale: _hovered && enabled ? 1.015 : 1,
                  duration: const Duration(milliseconds: 150),
                  child: content,
                )
              : content,
        ),
      ),
    );
  }
}

/// 开关（对应 demo 的 .switch）。
class MzSwitch extends StatelessWidget {
  const MzSwitch({super.key, required this.value, required this.onChanged});

  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        onTap: () => onChanged(!value),
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 180),
          width: 42,
          height: 24,
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(999),
            gradient: value ? MzGradients.primaryButton : null,
            color: value ? null : Colors.white.withValues(alpha: 0.12),
          ),
          child: AnimatedAlign(
            duration: const Duration(milliseconds: 180),
            curve: Curves.easeOut,
            alignment: value ? Alignment.centerRight : Alignment.centerLeft,
            child: Container(
              width: 18,
              height: 18,
              margin: const EdgeInsets.symmetric(horizontal: 3),
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: Colors.white,
                boxShadow: [
                  BoxShadow(
                    color: Colors.black.withValues(alpha: 0.3),
                    blurRadius: 6,
                    offset: const Offset(0, 2),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class SegOption {
  const SegOption(this.value, this.label);

  final String value;
  final String label;
}

/// 分段选择器（对应 demo 的 .seg）。
class MzSegmented extends StatelessWidget {
  const MzSegmented({
    super.key,
    required this.options,
    required this.selected,
    required this.onSelect,
  });

  final List<SegOption> options;
  final String selected;
  final ValueChanged<String> onSelect;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(10),
        color: const Color(0xFF05090F).withValues(alpha: 0.55),
        border: Border.all(color: MzColors.line),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final option in options)
            MouseRegion(
              cursor: SystemMouseCursors.click,
              child: GestureDetector(
                onTap: () => onSelect(option.value),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 160),
                  padding: const EdgeInsets.symmetric(
                    horizontal: 11,
                    vertical: 6,
                  ),
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(8),
                    color: selected == option.value
                        ? MzColors.accent.withValues(alpha: 0.18)
                        : Colors.transparent,
                    border: Border.all(
                      color: selected == option.value
                          ? MzColors.accent.withValues(alpha: 0.28)
                          : Colors.transparent,
                    ),
                  ),
                  child: Text(
                    option.label,
                    style: TextStyle(
                      fontSize: 11.5,
                      color: selected == option.value
                          ? Colors.white
                          : MzColors.muted,
                      fontWeight: selected == option.value
                          ? FontWeight.w500
                          : FontWeight.w400,
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// 自定义输入框（对应 demo 的 .input-wrap）。
class MzTextField extends StatefulWidget {
  const MzTextField({
    super.key,
    required this.controller,
    required this.hint,
    this.icon,
    this.obscureText = false,
  });

  final TextEditingController controller;
  final String hint;
  final IconData? icon;
  final bool obscureText;

  @override
  State<MzTextField> createState() => _MzTextFieldState();
}

class _MzTextFieldState extends State<MzTextField> {
  final FocusNode _focusNode = FocusNode();
  bool _focused = false;

  @override
  void initState() {
    super.initState();
    _focusNode.addListener(_onFocusChange);
  }

  void _onFocusChange() {
    if (_focused != _focusNode.hasFocus) {
      setState(() => _focused = _focusNode.hasFocus);
    }
  }

  @override
  void dispose() {
    _focusNode.removeListener(_onFocusChange);
    _focusNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedContainer(
      duration: const Duration(milliseconds: 160),
      height: 44,
      padding: const EdgeInsets.symmetric(horizontal: 12),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(12),
        color: const Color(0xFF05090F).withValues(alpha: 0.65),
        border: Border.all(
          color: _focused
              ? MzColors.accent.withValues(alpha: 0.55)
              : MzColors.line2,
        ),
        boxShadow: _focused
            ? [
                BoxShadow(
                  color: MzColors.accent.withValues(alpha: 0.12),
                  blurRadius: 0,
                  spreadRadius: 3,
                ),
              ]
            : null,
      ),
      child: Row(
        children: [
          if (widget.icon != null) ...[
            Icon(widget.icon, size: 15, color: MzColors.dim),
            const SizedBox(width: 8),
          ],
          Expanded(
            child: TextField(
              controller: widget.controller,
              focusNode: _focusNode,
              obscureText: widget.obscureText,
              autocorrect: false,
              enableSuggestions: false,
              style: const TextStyle(
                fontSize: 14,
                color: MzColors.text,
                height: 1.2,
              ),
              cursorColor: MzColors.accent,
              decoration: InputDecoration(
                isDense: true,
                border: InputBorder.none,
                contentPadding: EdgeInsets.zero,
                hintText: widget.hint,
                hintStyle: const TextStyle(
                  fontSize: 14,
                  color: Color(0xFF4E5A6C),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// 状态圆点胶囊（在线/离线/已暂停）。
class StatusPill extends StatelessWidget {
  const StatusPill({super.key, required this.text, this.online = true});

  final String text;
  final bool online;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(999),
        color: online
            ? MzColors.mint.withValues(alpha: 0.13)
            : Colors.white.withValues(alpha: 0.06),
      ),
      child: Text(
        text,
        style: TextStyle(
          fontSize: 10,
          color: online ? MzColors.mint : MzColors.dim,
          height: 1.3,
        ),
      ),
    );
  }
}

class PanelTitle extends StatelessWidget {
  const PanelTitle({super.key, required this.title, this.trailing});

  final String title;
  final String? trailing;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(bottom: 14),
      child: Row(
        children: [
          Text(
            title,
            style: const TextStyle(
              fontSize: 13,
              fontWeight: FontWeight.w600,
              color: MzColors.text,
            ),
          ),
          const Spacer(),
          if (trailing != null)
            Text(
              trailing!,
              style: const TextStyle(fontSize: 11, color: MzColors.dim),
            ),
        ],
      ),
    );
  }
}

/// 设置行（标题 + 说明 + 右侧控件），行间细分割线。
class SettingRow extends StatelessWidget {
  const SettingRow({
    super.key,
    required this.title,
    required this.subtitle,
    required this.trailing,
    this.showDivider = true,
  });

  final String title;
  final String subtitle;
  final Widget trailing;
  final bool showDivider;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 11),
      decoration: BoxDecoration(
        border: showDivider
            ? Border(bottom: BorderSide(color: MzColors.line))
            : null,
      ),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  style: const TextStyle(
                    fontSize: 12.5,
                    fontWeight: FontWeight.w500,
                    color: MzColors.text,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: const TextStyle(fontSize: 10.5, color: MzColors.dim),
                ),
              ],
            ),
          ),
          const SizedBox(width: 14),
          trailing,
        ],
      ),
    );
  }
}

/// 图标徽章（圆角方块 + 着色图标）。
class IconBadge extends StatelessWidget {
  const IconBadge({
    super.key,
    required this.icon,
    required this.color,
    this.size = 38,
    this.radius = 11,
    this.iconSize = 18,
  });

  final IconData icon;
  final Color color;
  final double size;
  final double radius;
  final double iconSize;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(radius),
        color: color.withValues(alpha: 0.12),
      ),
      child: Icon(icon, size: iconSize, color: color),
    );
  }
}

/// 猫爪印记矢量绘制（32×32 视窗，四个趾垫 + 主掌垫）。
class PawMark extends StatelessWidget {
  const PawMark({super.key, this.size = 20, this.color = Colors.white});

  final double size;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      width: size,
      height: size,
      child: CustomPaint(painter: _PawPainter(color)),
    );
  }
}

class _PawPainter extends CustomPainter {
  const _PawPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final scale = size.width / 32.0;
    canvas.save();
    canvas.scale(scale);
    final paint = Paint()
      ..color = color
      ..isAntiAlias = true;

    final pad = Path()
      ..moveTo(16, 14.2)
      ..cubicTo(19.8, 14.2, 24.6, 18.8, 24.6, 23.1)
      ..cubicTo(24.6, 25.8, 22.4, 27.3, 19.8, 27.3)
      ..cubicTo(18.1, 27.3, 17.0, 26.5, 16.0, 26.5)
      ..cubicTo(15.0, 26.5, 13.9, 27.3, 12.2, 27.3)
      ..cubicTo(9.6, 27.3, 7.4, 25.8, 7.4, 23.1)
      ..cubicTo(7.4, 18.8, 12.2, 14.2, 16.0, 14.2)
      ..close();
    canvas.drawPath(pad, paint);

    void toe(double cx, double cy, double rx, double ry, double deg) {
      canvas.save();
      canvas.translate(cx, cy);
      canvas.rotate(deg * math.pi / 180);
      canvas.drawOval(
        Rect.fromCenter(center: Offset.zero, width: rx * 2, height: ry * 2),
        paint,
      );
      canvas.restore();
    }

    toe(7.2, 10.6, 2.6, 3.4, -22);
    toe(13.2, 6.8, 2.5, 3.5, -8);
    toe(19.4, 6.8, 2.5, 3.5, 8);
    toe(25.2, 10.8, 2.6, 3.4, 22);
    canvas.restore();
  }

  @override
  bool shouldRepaint(covariant _PawPainter oldDelegate) =>
      oldDelegate.color != color;
}

/// 品牌 Logo 方块（橙色渐变 + 猫爪）。
class PawLogo extends StatelessWidget {
  const PawLogo({
    super.key,
    this.size = 38,
    this.radius,
    this.withShadow = true,
  });

  final double size;
  final double? radius;
  final bool withShadow;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(radius ?? size * 0.32),
        gradient: MzGradients.brand,
        boxShadow: withShadow
            ? [
                BoxShadow(
                  color: const Color(0xFFFF6F3A).withValues(alpha: 0.35),
                  blurRadius: 24,
                  offset: const Offset(0, 8),
                ),
              ]
            : null,
      ),
      alignment: Alignment.center,
      child: PawMark(size: size * 0.58),
    );
  }
}

/// SAS 6 位确认码盒子。
class SasBox extends StatelessWidget {
  const SasBox({super.key, required this.code, this.margin});

  final String code;
  final EdgeInsetsGeometry? margin;

  @override
  Widget build(BuildContext context) {
    return Container(
      margin: margin ?? const EdgeInsets.only(top: 18, bottom: 6),
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(14),
        color: MzColors.accent.withValues(alpha: 0.07),
        border: Border.all(color: MzColors.accent.withValues(alpha: 0.25)),
      ),
      child: Column(
        children: [
          const Text(
            'SAS 确认码 · 60 秒内有效',
            style: TextStyle(fontSize: 11, color: MzColors.muted),
          ),
          const SizedBox(height: 8),
          Text(
            code,
            style: mzMono(size: 30, weight: FontWeight.w600, letterSpacing: 8),
          ),
        ],
      ),
    );
  }
}

/// 卖点卡片（P2P / 加密 / 双栈）。
class FeatureCard extends StatelessWidget {
  const FeatureCard({
    super.key,
    required this.icon,
    required this.iconColor,
    required this.title,
    required this.subtitle,
  });

  final IconData icon;
  final Color iconColor;
  final String title;
  final String subtitle;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 13),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(13),
        color: MzColors.white025,
        border: Border.all(color: MzColors.line),
      ),
      child: Row(
        children: [
          IconBadge(
            icon: icon,
            color: iconColor,
            size: 34,
            radius: 10,
            iconSize: 18,
          ),
          const SizedBox(width: 11),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    fontSize: 12,
                    fontWeight: FontWeight.w500,
                    color: MzColors.text,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontSize: 10.5, color: MzColors.dim),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// 设备行（图标 + 名称/状态/地址 + 操作按钮）。
class DeviceRow extends StatelessWidget {
  const DeviceRow({
    super.key,
    required this.name,
    required this.subtitle,
    required this.os,
    required this.online,
    required this.onConnect,
  });

  final String name;
  final String subtitle;
  final String os;
  final bool online;
  final VoidCallback onConnect;

  Color get _osColor => switch (os) {
    'linux' => MzColors.amber,
    'mac' => const Color(0xFFC6B1FF),
    _ => const Color(0xFF8DB8FF),
  };

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(13),
        color: MzColors.white025,
        border: Border.all(color: MzColors.line),
      ),
      child: Row(
        children: [
          IconBadge(icon: Icons.monitor_outlined, color: _osColor, size: 38),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        name,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          fontSize: 13,
                          fontWeight: FontWeight.w500,
                          color: MzColors.text,
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    StatusPill(text: online ? '在线' : '离线', online: online),
                  ],
                ),
                const SizedBox(height: 3),
                Text(
                  subtitle,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontSize: 11, color: MzColors.dim),
                ),
              ],
            ),
          ),
          const SizedBox(width: 10),
          MzButton(
            label: online ? '连接' : '离线',
            size: MzButtonSize.sm,
            variant: online ? MzButtonVariant.primary : MzButtonVariant.normal,
            onPressed: online ? onConnect : null,
          ),
        ],
      ),
    );
  }
}

/// 连接雷达动画（扩散光环 + 呼吸猫爪核心）。
class RadarPulse extends StatefulWidget {
  const RadarPulse({super.key, this.size = 130, this.coreSize = 64});

  final double size;
  final double coreSize;

  @override
  State<RadarPulse> createState() => _RadarPulseState();
}

class _RadarPulseState extends State<RadarPulse>
    with SingleTickerProviderStateMixin {
  late final AnimationController _controller = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 2000),
  )..repeat();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ringSize = widget.size - 16;
    return SizedBox(
      width: widget.size,
      height: widget.size,
      child: Stack(
        alignment: Alignment.center,
        children: [
          for (var i = 0; i < 2; i++)
            AnimatedBuilder(
              animation: _controller,
              builder: (context, _) {
                final t = (_controller.value + i * 0.5) % 1.0;
                final scale = 0.55 + t * 0.7;
                final opacity = (1 - t) * 0.9;
                return Opacity(
                  opacity: opacity.clamp(0.0, 1.0),
                  child: Transform.scale(
                    scale: scale,
                    child: Container(
                      width: ringSize,
                      height: ringSize,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        border: Border.all(
                          color: MzColors.accent.withValues(alpha: 0.5),
                        ),
                      ),
                    ),
                  ),
                );
              },
            ),
          AnimatedBuilder(
            animation: _controller,
            builder: (context, child) {
              final breathe =
                  1 + 0.06 * math.sin(_controller.value * math.pi * 2);
              return Transform.scale(scale: breathe, child: child);
            },
            child: Container(
              width: widget.coreSize,
              height: widget.coreSize,
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(widget.coreSize * 0.31),
                gradient: MzGradients.brand,
                boxShadow: [
                  BoxShadow(
                    color: const Color(0xFFFF6838).withValues(alpha: 0.4),
                    blurRadius: 40,
                    offset: const Offset(0, 16),
                  ),
                ],
              ),
              alignment: Alignment.center,
              child: PawMark(size: widget.coreSize * 0.5),
            ),
          ),
        ],
      ),
    );
  }
}

/// 底部居中提示条（自动消失）。
class ToastHost extends StatelessWidget {
  const ToastHost({super.key, required this.toasts});

  final List<ToastMessage> toasts;

  @override
  Widget build(BuildContext context) {
    return IgnorePointer(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final toast in toasts)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: 16,
                  vertical: 10,
                ),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(11),
                  color: MzColors.panel2.withValues(alpha: 0.94),
                  border: Border.all(color: MzColors.line2),
                  boxShadow: [
                    BoxShadow(
                      color: Colors.black.withValues(alpha: 0.45),
                      blurRadius: 34,
                      offset: const Offset(0, 14),
                    ),
                  ],
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    const Icon(Icons.check, size: 15, color: MzColors.mint),
                    const SizedBox(width: 8),
                    Text(
                      toast.text,
                      style: const TextStyle(
                        fontSize: 12.5,
                        color: Color(0xFFF1F5FB),
                      ),
                    ),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}
