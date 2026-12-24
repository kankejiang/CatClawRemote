import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import '../widgets/common.dart';

/// 本机被控：设备码、临时密码、允许被控开关、安全策略与本机网络。
class HostPage extends StatefulWidget {
  const HostPage({super.key, required this.state});

  final AppState state;

  @override
  State<HostPage> createState() => _HostPageState();
}

class _HostPageState extends State<HostPage> {
  bool _requireConfirm = true;
  bool _oneTimePass = true;
  bool _lanOnly = true;

  @override
  Widget build(BuildContext context) {
    final state = widget.state;
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(30, 26, 30, 30),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      '本机被控',
                      style: TextStyle(
                        fontSize: 21,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                        letterSpacing: 0.2,
                      ),
                    ),
                    SizedBox(height: 5),
                    Text(
                      '把这台电脑交给别人控制前，请确认对方身份；每次连接都需要你确认或输入临时密码。',
                      style: TextStyle(fontSize: 12.5, color: MzColors.muted),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 14),
              StatusPill(
                text: state.hostAllowed ? '● 等待连接中' : '已暂停被控',
                online: state.hostAllowed,
              ),
            ],
          ),
          const SizedBox(height: 20),
          LayoutBuilder(
            builder: (context, constraints) {
              final idCard = _IdCard(state: state);
              final rightPanels = Column(
                children: [
                  MzPanel(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const PanelTitle(title: '连接安全'),
                        SettingRow(
                          title: '连接前需要确认',
                          subtitle: '弹出请求并显示 6 位 SAS 校验码',
                          trailing: MzSwitch(
                            value: _requireConfirm,
                            onChanged: (v) =>
                                setState(() => _requireConfirm = v),
                          ),
                        ),
                        SettingRow(
                          title: '一次性临时密码',
                          subtitle: '连接成功后自动失效并刷新',
                          trailing: MzSwitch(
                            value: _oneTimePass,
                            onChanged: (v) => setState(() => _oneTimePass = v),
                          ),
                        ),
                        SettingRow(
                          title: '仅允许局域网连接',
                          subtitle: '不开放公网中继与直连端口',
                          trailing: MzSwitch(
                            value: _lanOnly,
                            onChanged: (v) => setState(() => _lanOnly = v),
                          ),
                          showDivider: false,
                        ),
                        const SizedBox(height: 12),
                        MzButton(
                          label: '模拟收到连接请求',
                          icon: Icons.notifications_none,
                          expand: true,
                          onPressed: state.openRequestDialog,
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 14),
                  MzPanel(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const PanelTitle(title: '本机网络', trailing: '局域网'),
                        const SettingRow(
                          title: '局域网地址',
                          subtitle: 'eth0 · 192.168.1.24 / 10.0.0.108',
                          trailing: StatusPill(text: '在线'),
                        ),
                        SettingRow(
                          title: '直连网关',
                          subtitle: 'wss://10.0.0.108:8443/signal · 未开启',
                          trailing: const StatusPill(text: '关闭', online: false),
                          showDivider: false,
                        ),
                      ],
                    ),
                  ),
                ],
              );

              if (constraints.maxWidth >= 860) {
                return Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(flex: 104, child: idCard),
                    const SizedBox(width: 18),
                    Expanded(flex: 96, child: rightPanels),
                  ],
                );
              }
              return Column(
                children: [idCard, const SizedBox(height: 16), rightPanels],
              );
            },
          ),
        ],
      ),
    );
  }
}

class _IdCard extends StatelessWidget {
  const _IdCard({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(18),
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [
            Colors.white.withValues(alpha: 0.045),
            Colors.white.withValues(alpha: 0.015),
          ],
        ),
        border: Border.all(color: MzColors.accent.withValues(alpha: 0.24)),
      ),
      clipBehavior: Clip.antiAlias,
      child: Stack(
        children: [
          Positioned.fill(
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: RadialGradient(
                  center: const Alignment(-0.8, -1.0),
                  radius: 1.35,
                  colors: [
                    MzColors.accent.withValues(alpha: 0.17),
                    MzColors.accent.withValues(alpha: 0),
                  ],
                ),
              ),
            ),
          ),
          Padding(
            padding: const EdgeInsets.all(22),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text(
                  '本机设备码',
                  style: TextStyle(fontSize: 11.5, color: MzColors.muted),
                ),
                const SizedBox(height: 8),
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  spacing: 10,
                  runSpacing: 8,
                  children: [
                    Text(
                      state.deviceCode,
                      style: mzMono(
                        size: 32,
                        weight: FontWeight.w600,
                        letterSpacing: 2,
                        color: Colors.white,
                      ),
                    ),
                    MzButton(
                      label: '复制',
                      icon: Icons.copy_outlined,
                      size: MzButtonSize.sm,
                      onPressed: () => state.copyText(state.deviceCode),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  spacing: 10,
                  runSpacing: 8,
                  children: [
                    const Text(
                      '临时密码',
                      style: TextStyle(fontSize: 11.5, color: MzColors.dim),
                    ),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 7,
                      ),
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(9),
                        color: const Color(0xFF05090F).withValues(alpha: 0.55),
                        border: Border.all(color: MzColors.line2),
                      ),
                      child: Text(
                        state.hostPass,
                        style: mzMono(size: 15, letterSpacing: 3),
                      ),
                    ),
                    MzButton(
                      label: '换一个',
                      icon: Icons.refresh,
                      size: MzButtonSize.sm,
                      variant: MzButtonVariant.ghost,
                      onPressed: state.refreshHostPass,
                    ),
                  ],
                ),
                const SizedBox(height: 20),
                Container(
                  padding: const EdgeInsets.only(top: 16),
                  decoration: BoxDecoration(
                    border: Border(top: BorderSide(color: MzColors.line)),
                  ),
                  child: Row(
                    children: [
                      const Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              '允许其他设备控制本机',
                              style: TextStyle(
                                fontSize: 13,
                                fontWeight: FontWeight.w500,
                                color: MzColors.text,
                              ),
                            ),
                            SizedBox(height: 3),
                            Text(
                              '关闭后立即断开并拒绝新连接',
                              style: TextStyle(
                                fontSize: 10.5,
                                color: MzColors.dim,
                              ),
                            ),
                          ],
                        ),
                      ),
                      MzSwitch(
                        value: state.hostAllowed,
                        onChanged: state.setHostAllowed,
                      ),
                    ],
                  ),
                ),
                if (!state.hostAllowed) ...[
                  const SizedBox(height: 14),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 10,
                    ),
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(12),
                      color: MzColors.amber.withValues(alpha: 0.06),
                      border: Border.all(
                        color: MzColors.amber.withValues(alpha: 0.35),
                      ),
                    ),
                    child: Row(
                      children: [
                        const Icon(
                          Icons.info_outline,
                          size: 15,
                          color: MzColors.amber,
                        ),
                        const SizedBox(width: 8),
                        const Expanded(
                          child: Text(
                            '已暂停被控，当前不会有新设备连入。',
                            style: TextStyle(
                              fontSize: 11.5,
                              color: Color(0xFFFFD48B),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}
