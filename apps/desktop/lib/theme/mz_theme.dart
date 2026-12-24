import 'package:material_ui/material_ui.dart';

/// 猫爪远程 PC 端配色：深蓝黑底 + 暖橙主色 + 薄荷绿状态色（对齐 design/maozhua-ui-demo.html）。
class MzColors {
  MzColors._();

  static const bg = Color(0xFF070B12);
  static const panel = Color(0xFF0E141F);
  static const panel2 = Color(0xFF121A28);
  static const panel3 = Color(0xFF182235);
  static const text = Color(0xFFEDF2FA);
  static const muted = Color(0xFF8D9BB0);
  static const dim = Color(0xFF5F6D82);
  static const accent = Color(0xFFFF7A45);
  static const accent2 = Color(0xFFFFB057);
  static const mint = Color(0xFF39D8AA);
  static const blue = Color(0xFF5A9BFF);
  static const red = Color(0xFFFF5F6E);
  static const amber = Color(0xFFFFC45C);

  static final line = Colors.white.withValues(alpha: 0.075);
  static final line2 = Colors.white.withValues(alpha: 0.14);
  static final white04 = Colors.white.withValues(alpha: 0.04);
  static final white025 = Colors.white.withValues(alpha: 0.025);
  static final white03 = Colors.white.withValues(alpha: 0.03);
}

class MzGradients {
  MzGradients._();

  /// 猫爪品牌渐变（Logo、主按钮、雷达核心）。
  static const brand = LinearGradient(
    begin: Alignment.topLeft,
    end: Alignment.bottomRight,
    colors: [Color(0xFFFF9B55), Color(0xFFFF6038)],
  );

  static const primaryButton = LinearGradient(
    begin: Alignment.topLeft,
    end: Alignment.bottomRight,
    colors: [Color(0xFFFF9454), Color(0xFFFF623A)],
  );

  /// 面板微高光。
  static final panel = LinearGradient(
    begin: Alignment.topLeft,
    end: Alignment.bottomRight,
    colors: [
      Colors.white.withValues(alpha: 0.038),
      Colors.white.withValues(alpha: 0.015),
    ],
  );
}

/// 等宽字体样式（设备码、密码、统计数字）。
TextStyle mzMono({
  double size = 12,
  Color color = MzColors.text,
  FontWeight weight = FontWeight.w400,
  double? letterSpacing,
  double? height,
}) {
  return TextStyle(
    fontFamily: 'Consolas',
    fontFamilyFallback: const [
      'DejaVu Sans Mono',
      'Menlo',
      'Courier New',
      'monospace',
    ],
    fontSize: size,
    color: color,
    fontWeight: weight,
    letterSpacing: letterSpacing,
    height: height,
  );
}

ThemeData buildMzTheme() {
  final base = ThemeData(
    brightness: Brightness.dark,
    useMaterial3: true,
    scaffoldBackgroundColor: MzColors.bg,
    fontFamily: 'Microsoft YaHei',
    fontFamilyFallback: const [
      'PingFang SC',
      'Noto Sans SC',
      'Noto Sans CJK SC',
      'sans-serif',
    ],
  );
  return base.copyWith(
    colorScheme: const ColorScheme.dark(
      primary: MzColors.accent,
      secondary: MzColors.accent2,
      surface: MzColors.panel,
      onSurface: MzColors.text,
      error: MzColors.red,
    ),
    textTheme: base.textTheme.apply(
      bodyColor: MzColors.text,
      displayColor: MzColors.text,
    ),
    splashFactory: NoSplash.splashFactory,
    highlightColor: Colors.transparent,
    hoverColor: Colors.transparent,
  );
}
