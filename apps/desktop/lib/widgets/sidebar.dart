import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';

/// PC 端左侧导航栏：工作台导航 + 本机状态卡片。
class Sidebar extends StatelessWidget {
  const Sidebar({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    const items = [
      (PcView.devices, '连接设备', Icons.monitor_outlined),
      (PcView.host, '本机被控', Icons.shield_outlined),
      (PcView.history, '历史记录', Icons.history),
      (PcView.settings, '设置', Icons.settings_outlined),
    ];

    return Container(
      width: 212,
      decoration: BoxDecoration(
        color: const Color(0xFF090D15).withValues(alpha: 0.65),
        border: Border(right: BorderSide(color: MzColors.line)),
      ),
      padding: const EdgeInsets.fromLTRB(12, 18, 12, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Padding(
            padding: EdgeInsets.fromLTRB(12, 2, 12, 8),
            child: Text(
              '工作台',
              style: TextStyle(
                fontSize: 10.5,
                color: MzColors.dim,
                letterSpacing: 1.2,
              ),
            ),
          ),
          for (final (view, label, icon) in items) ...[
            _SidebarItem(
              label: label,
              icon: icon,
              active: state.view == view,
              badge: view == PcView.host && state.hostAllowed ? '在线' : null,
              onTap: () => state.setView(view),
            ),
            const SizedBox(height: 4),
          ],
          const Spacer(),
          _SideDeviceCard(state: state),
        ],
      ),
    );
  }
}

class _SidebarItem extends StatefulWidget {
  const _SidebarItem({
    required this.label,
    required this.icon,
    required this.active,
    required this.onTap,
    this.badge,
  });

  final String label;
  final IconData icon;
  final bool active;
  final VoidCallback onTap;
  final String? badge;

  @override
  State<_SidebarItem> createState() => _SidebarItemState();
}

class _SidebarItemState extends State<_SidebarItem> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final active = widget.active;
    final Color fg = active
        ? Colors.white
        : (_hovered ? MzColors.text : MzColors.muted);
    final Color iconColor = active
        ? MzColors.accent2
        : (_hovered ? MzColors.text : MzColors.muted);

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 170),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(11),
            gradient: active
                ? LinearGradient(
                    colors: [
                      MzColors.accent.withValues(alpha: 0.18),
                      MzColors.accent.withValues(alpha: 0.04),
                    ],
                  )
                : null,
            color: !active && _hovered
                ? Colors.white.withValues(alpha: 0.045)
                : null,
            border: Border.all(
              color: active
                  ? MzColors.accent.withValues(alpha: 0.18)
                  : Colors.transparent,
            ),
          ),
          child: Row(
            children: [
              Icon(widget.icon, size: 18, color: iconColor),
              const SizedBox(width: 11),
              Expanded(
                child: Text(
                  widget.label,
                  style: TextStyle(fontSize: 13, color: fg),
                ),
              ),
              if (widget.badge != null)
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 7,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(999),
                    color: MzColors.mint.withValues(alpha: 0.14),
                  ),
                  child: Text(
                    widget.badge!,
                    style: const TextStyle(fontSize: 10, color: MzColors.mint),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SideDeviceCard extends StatelessWidget {
  const _SideDeviceCard({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 11),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(13),
        color: MzColors.white025,
        border: Border.all(color: MzColors.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 6,
                height: 6,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: state.hostAllowed ? MzColors.mint : MzColors.amber,
                  boxShadow: [
                    BoxShadow(
                      color:
                          (state.hostAllowed ? MzColors.mint : MzColors.amber)
                              .withValues(alpha: 0.14),
                      spreadRadius: 3,
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 7),
              Expanded(
                child: Text(
                  '本机 · ${state.hostAllowed ? '可被控' : '已暂停'}',
                  style: const TextStyle(fontSize: 11.5, color: MzColors.muted),
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            state.deviceCode,
            style: mzMono(
              size: 12,
              color: const Color(0xFFDFE8F7),
              letterSpacing: 0.5,
            ),
          ),
          const SizedBox(height: 5),
          Text(
            '10.0.0.108 · LAN',
            style: mzMono(size: 10.5, color: MzColors.dim),
          ),
        ],
      ),
    );
  }
}
