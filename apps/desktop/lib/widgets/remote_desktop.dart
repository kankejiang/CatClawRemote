import 'package:material_ui/material_ui.dart';

import '../theme/mz_theme.dart';
import 'common.dart';

/// 远程会话中的被控桌面演示画面（对齐 demo 的 desktopMock）。
///
/// 鼠标在画面上移动会更新远端光标与坐标读数；后续接入 Rust 解码纹理后
/// 由真实画面替换。
class RemoteDesktopMock extends StatelessWidget {
  const RemoteDesktopMock({
    super.key,
    required this.cursorX,
    required this.cursorY,
    required this.onCursorMove,
    this.resolutionWidth = 1920,
    this.resolutionHeight = 1080,
    this.monitorLabel = '显示器 1 · 主显示器',
    this.fitMode = 'fit',
  });

  final double cursorX;
  final double cursorY;
  final ValueChanged<Offset> onCursorMove;
  final int resolutionWidth;
  final int resolutionHeight;
  final String monitorLabel;

  /// `fit` = 保持比例完整显示（留黑边）；`fill` = 铺满窗口（拉伸）。
  final String fitMode;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final frameW = constraints.maxWidth;
        final frameH = constraints.maxHeight;
        final ratio = resolutionWidth / resolutionHeight;
        double w;
        double h;
        double left = 0;
        double top = 0;
        if (fitMode == 'fill' ||
            frameW <= 0 ||
            frameH <= 0 ||
            frameW / frameH == ratio) {
          w = frameW;
          h = frameH;
        } else if (frameW / frameH > ratio) {
          h = frameH;
          w = h * ratio;
          left = (frameW - w) / 2;
        } else {
          w = frameW;
          h = w / ratio;
          top = (frameH - h) / 2;
        }

        void moveTo(Offset local) {
          if (w <= 0 || h <= 0) return;
          onCursorMove(
            Offset(
              ((local.dx - left) / w).clamp(0.0, 1.0),
              ((local.dy - top) / h).clamp(0.0, 1.0),
            ),
          );
        }

        return MouseRegion(
          cursor: SystemMouseCursors.none,
          onHover: (event) => moveTo(event.localPosition),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapDown: (details) => moveTo(details.localPosition),
            onPanUpdate: (details) => moveTo(details.localPosition),
            child: ClipRect(
              child: Stack(
                fit: StackFit.expand,
                children: [
                  const ColoredBox(color: Color(0xFF03060B)),
                  Positioned(
                    left: left,
                    top: top,
                    width: w,
                    height: h,
                    child: ClipRect(
                      child: Stack(
                        fit: StackFit.expand,
                        children: [
                  // 桌面壁纸渐变
                  const DecoratedBox(
                    decoration: BoxDecoration(
                      gradient: LinearGradient(
                        begin: Alignment.topLeft,
                        end: Alignment.bottomRight,
                        colors: [
                          Color(0xFF0A1A38),
                          Color(0xFF0C2F4A),
                          Color(0xFF12384A),
                          Color(0xFF2A2338),
                        ],
                        stops: [0.0, 0.42, 0.66, 1.0],
                      ),
                    ),
                  ),
                  // 壁纸光斑
                  Positioned(
                    left: -w * 0.05,
                    top: -h * 0.15,
                    width: w * 0.55,
                    height: h * 0.75,
                    child: const _SoftGlow(
                      color: Color(0xFFFF8A50),
                      opacity: 0.28,
                    ),
                  ),
                  Positioned(
                    right: -w * 0.05,
                    bottom: -h * 0.15,
                    width: w * 0.5,
                    height: h * 0.65,
                    child: const _SoftGlow(
                      color: Color(0xFF3CBEC8),
                      opacity: 0.26,
                    ),
                  ),
                  Positioned(
                    left: w * 0.42,
                    top: -h * 0.1,
                    width: w * 0.4,
                    height: h * 0.5,
                    child: const _SoftGlow(
                      color: Color(0xFF6478FF),
                      opacity: 0.2,
                    ),
                  ),

                  // 桌面图标
                  Positioned(
                    left: 18,
                    top: 16,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: const [
                        _DesktopIcon(
                          icon: Icons.monitor_outlined,
                          label: '此电脑',
                        ),
                        SizedBox(height: 14),
                        _DesktopIcon(icon: Icons.delete_outline, label: '回收站'),
                        SizedBox(height: 14),
                        _DesktopIcon(icon: Icons.folder_outlined, label: '项目'),
                        SizedBox(height: 14),
                        _DesktopIcon(
                          icon: Icons.description_outlined,
                          label: '设计稿',
                        ),
                      ],
                    ),
                  ),

                  // 文档窗口
                  Positioned(
                    left: w * 0.20,
                    top: h * 0.09,
                    width: w * 0.47,
                    height: h * 0.56,
                    child: _WindowFrame(
                      title: '项目文档.md — 猫爪远程',
                      child: _DocWindowBody(
                        resolutionLabel:
                            '${resolutionHeight >= 1440 ? '1440p' : '1080p'} · 60fps',
                      ),
                    ),
                  ),

                  // 终端窗口
                  Positioned(
                    right: w * 0.035,
                    bottom: h * 0.15,
                    width: w * 0.35,
                    height: h * 0.35,
                    child: _WindowFrame(
                      title: '终端 · mz-linux-host',
                      child: _TerminalWindowBody(),
                    ),
                  ),

                  // 任务栏
                  const Positioned(
                    left: 0,
                    right: 0,
                    bottom: 0,
                    height: 42,
                    child: _Taskbar(),
                  ),

                  // 当前显示器 / 分辨率适配状态
                  Positioned(
                    top: 14,
                    right: 14,
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 9,
                        vertical: 5,
                      ),
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(8),
                        color: const Color(0xFF05090F).withValues(alpha: 0.55),
                        border: Border.all(
                          color: Colors.white.withValues(alpha: 0.12),
                        ),
                      ),
                      child: Text(
                        '$monitorLabel · $resolutionWidth×$resolutionHeight · ${fitMode == 'fill' ? '铺满窗口' : '适应窗口'}',
                        style: mzMono(size: 10, color: const Color(0xFFD7E2F2)),
                      ),
                    ),
                  ),

                  // 坐标读数
                  Positioned(
                    left: 14,
                    bottom: 52,
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 9,
                        vertical: 5,
                      ),
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(8),
                        color: const Color(0xFF05090F).withValues(alpha: 0.55),
                        border: Border.all(
                          color: Colors.white.withValues(alpha: 0.12),
                        ),
                      ),
                      child: Text(
                        'x ${(cursorX * resolutionWidth).round()} · y ${(cursorY * resolutionHeight).round()} · 鼠标左键',
                        style: mzMono(size: 10, color: const Color(0xFFD7E2F2)),
                      ),
                    ),
                  ),

                  // 远端光标
                  Positioned(
                    left: cursorX * w - 2,
                    top: cursorY * h - 2,
                    child: const IgnorePointer(child: _RemoteCursor()),
                  ),
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _SoftGlow extends StatelessWidget {
  const _SoftGlow({required this.color, required this.opacity});

  final Color color;
  final double opacity;

  @override
  Widget build(BuildContext context) {
    return DecoratedBox(
      decoration: BoxDecoration(
        gradient: RadialGradient(
          colors: [
            color.withValues(alpha: opacity),
            color.withValues(alpha: 0),
          ],
        ),
      ),
    );
  }
}

class _DesktopIcon extends StatelessWidget {
  const _DesktopIcon({required this.icon, required this.label});

  final IconData icon;
  final String label;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      width: 64,
      child: Column(
        children: [
          Container(
            width: 36,
            height: 36,
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(9),
              color: Colors.white.withValues(alpha: 0.14),
              border: Border.all(color: Colors.white.withValues(alpha: 0.18)),
            ),
            child: Icon(icon, size: 18, color: Colors.white),
          ),
          const SizedBox(height: 5),
          Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              fontSize: 10.5,
              color: Color(0xFFEEF4FF),
              shadows: [
                Shadow(
                  color: Color(0x99000000),
                  blurRadius: 4,
                  offset: Offset(0, 1),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _WindowFrame extends StatelessWidget {
  const _WindowFrame({required this.title, required this.child});

  final String title;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(10),
        color: const Color(0xFF0E131D).withValues(alpha: 0.93),
        border: Border.all(color: Colors.white.withValues(alpha: 0.15)),
        boxShadow: [
          BoxShadow(
            color: Colors.black.withValues(alpha: 0.45),
            blurRadius: 50,
            offset: const Offset(0, 20),
          ),
        ],
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            height: 30,
            padding: const EdgeInsets.symmetric(horizontal: 10),
            decoration: BoxDecoration(
              color: Colors.white.withValues(alpha: 0.05),
              border: Border(bottom: BorderSide(color: MzColors.line)),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      fontSize: 10.5,
                      color: Color(0xFFCBD6E6),
                    ),
                  ),
                ),
                Row(
                  children: List.generate(
                    3,
                    (_) => Container(
                      width: 7,
                      height: 7,
                      margin: const EdgeInsets.only(left: 5),
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: Colors.white.withValues(alpha: 0.22),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
          Expanded(
            child: ClipRect(
              child: SingleChildScrollView(
                physics: const NeverScrollableScrollPhysics(),
                child: child,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _DocWindowBody extends StatelessWidget {
  const _DocWindowBody({required this.resolutionLabel});

  final String resolutionLabel;

  @override
  Widget build(BuildContext context) {
    Widget tag(String text) => Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(5),
        color: MzColors.accent.withValues(alpha: 0.16),
      ),
      child: Text(
        text,
        style: const TextStyle(fontSize: 9.5, color: Color(0xFFFFB88F)),
      ),
    );

    Widget line({double? widthFactor}) => FractionallySizedBox(
      widthFactor: widthFactor ?? 1,
      alignment: Alignment.centerLeft,
      child: Container(
        height: 6,
        margin: const EdgeInsets.symmetric(vertical: 7),
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(4),
          color: Colors.white.withValues(alpha: 0.09),
        ),
      ),
    );

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Text(
            '远程会话演示',
            style: TextStyle(
              fontSize: 13,
              fontWeight: FontWeight.w600,
              color: Colors.white,
            ),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 5,
            runSpacing: 4,
            children: [tag('P2P'), tag('DTLS-SRTP'), tag(resolutionLabel)],
          ),
          const SizedBox(height: 4),
          Text.rich(
            TextSpan(
              style: const TextStyle(
                fontSize: 11,
                height: 1.8,
                color: Color(0xFFB9C6DA),
              ),
              children: [
                const TextSpan(text: '这台被控电脑正在通过猫爪远程共享画面。移动鼠标或点击，输入会经 '),
                TextSpan(
                  text: 'DataChannel',
                  style: mzMono(size: 10, color: const Color(0xFFFFCF99)),
                ),
                const TextSpan(text: ' 实时回传。'),
              ],
            ),
          ),
          line(),
          line(),
          line(widthFactor: 0.62),
          const SizedBox(height: 10),
          const Text(
            '· 音视频不经过信令服务器\n· 支持 IPv4 / IPv6 双栈直连\n· 剪贴板与文件传输可选开启',
            style: TextStyle(
              fontSize: 11,
              height: 1.8,
              color: Color(0xFF9FB1C8),
            ),
          ),
        ],
      ),
    );
  }
}

class _TerminalWindowBody extends StatelessWidget {
  @override
  Widget build(BuildContext context) {
    TextStyle mono(Color color) => mzMono(size: 9.5, color: color, height: 1.7);

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text.rich(
            TextSpan(
              children: [
                TextSpan(text: r'$ ', style: mono(const Color(0xFF7CE3BA))),
                TextSpan(
                  text: 'mz-linux-host --bind 0.0.0.0:8080',
                  style: mono(const Color(0xFF9FB4CC)),
                ),
              ],
            ),
          ),
          Text.rich(
            TextSpan(
              children: [
                TextSpan(text: '[INFO] ', style: mono(const Color(0xFF80B3FF))),
                TextSpan(
                  text: 'signaling gateway ready :8080',
                  style: mono(const Color(0xFF9FB4CC)),
                ),
              ],
            ),
          ),
          Text.rich(
            TextSpan(
              children: [
                TextSpan(text: '[INFO] ', style: mono(const Color(0xFF80B3FF))),
                TextSpan(
                  text: 'host registered ',
                  style: mono(const Color(0xFF9FB4CC)),
                ),
                TextSpan(
                  text: 'MZ-8F3K-2Q',
                  style: mono(const Color(0xFFFFBB7D)),
                ),
              ],
            ),
          ),
          Text.rich(
            TextSpan(
              children: [
                TextSpan(text: '[INFO] ', style: mono(const Color(0xFF80B3FF))),
                TextSpan(
                  text: 'ICE connected · host candidate',
                  style: mono(const Color(0xFF9FB4CC)),
                ),
              ],
            ),
          ),
          Text.rich(
            TextSpan(
              children: [
                TextSpan(text: '[OK]   ', style: mono(const Color(0xFF7CE3BA))),
                TextSpan(
                  text: 'DTLS-SRTP established',
                  style: mono(const Color(0xFF9FB4CC)),
                ),
              ],
            ),
          ),
          Text.rich(
            TextSpan(
              children: [
                TextSpan(text: '[INFO] ', style: mono(const Color(0xFF80B3FF))),
                TextSpan(
                  text: 'stream 1920×1080 @ 60 fps',
                  style: mono(const Color(0xFF9FB4CC)),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _Taskbar extends StatelessWidget {
  const _Taskbar();

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        color: const Color(0xFF080C14).withValues(alpha: 0.72),
        border: Border(
          top: BorderSide(color: Colors.white.withValues(alpha: 0.1)),
        ),
      ),
      child: Stack(
        alignment: Alignment.center,
        children: [
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 30,
                height: 30,
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(8),
                  gradient: MzGradients.brand,
                ),
                alignment: Alignment.center,
                child: const PawMark(size: 16),
              ),
              const SizedBox(width: 8),
              const _TaskbarApp(icon: Icons.search_outlined, active: true),
              const SizedBox(width: 8),
              const _TaskbarApp(icon: Icons.folder_outlined),
              const SizedBox(width: 8),
              const _TaskbarApp(icon: Icons.public),
              const SizedBox(width: 8),
              const _TaskbarApp(icon: Icons.terminal_outlined),
              const SizedBox(width: 8),
              Container(
                height: 28,
                width: 140,
                padding: const EdgeInsets.symmetric(horizontal: 11),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(8),
                  color: Colors.white.withValues(alpha: 0.075),
                ),
                child: const Row(
                  children: [
                    Icon(Icons.search, size: 12, color: Color(0xFFAEBDD0)),
                    SizedBox(width: 6),
                    Text(
                      '搜索',
                      style: TextStyle(fontSize: 10, color: Color(0xFFAEBDD0)),
                    ),
                  ],
                ),
              ),
            ],
          ),
          Positioned(
            right: 12,
            top: 0,
            bottom: 0,
            child: Row(
              children: [
                const Text(
                  '10:24',
                  style: TextStyle(fontSize: 10, color: Color(0xFFC8D4E6)),
                ),
                const SizedBox(width: 9),
                Icon(Icons.wifi, size: 13, color: const Color(0xFFC8D4E6)),
                const SizedBox(width: 9),
                Icon(
                  Icons.volume_up_outlined,
                  size: 13,
                  color: const Color(0xFFC8D4E6),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _TaskbarApp extends StatelessWidget {
  const _TaskbarApp({required this.icon, this.active = false});

  final IconData icon;
  final bool active;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: 30,
      height: 30,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(8),
        color: Colors.white.withValues(alpha: active ? 0.13 : 0.06),
        border: Border.all(
          color: active
              ? Colors.white.withValues(alpha: 0.16)
              : Colors.transparent,
        ),
      ),
      child: Icon(icon, size: 15, color: const Color(0xFFE8F0FF)),
    );
  }
}

class _RemoteCursor extends StatelessWidget {
  const _RemoteCursor();

  @override
  Widget build(BuildContext context) {
    return CustomPaint(size: const Size(16, 20), painter: _CursorPainter());
  }
}

class _CursorPainter extends CustomPainter {
  @override
  void paint(Canvas canvas, Size size) {
    final path = Path()
      ..moveTo(1, 1)
      ..lineTo(14, 9.2)
      ..lineTo(7.9, 10.3)
      ..lineTo(5, 17)
      ..close();
    canvas.drawShadow(path, Colors.black.withValues(alpha: 0.55), 3, false);
    canvas.drawPath(path, Paint()..color = Colors.white);
    canvas.drawPath(
      path,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.3
        ..strokeJoin = StrokeJoin.round
        ..color = const Color(0xFF1C2534),
    );
  }

  @override
  bool shouldRepaint(covariant _CursorPainter oldDelegate) => false;
}
