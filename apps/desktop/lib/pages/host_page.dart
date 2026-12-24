import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import '../widgets/common.dart';

/// 本机被控：说明被控端服务提供的永久连接码 / 临时连接码与安全模型（不展示任何演示码）。
class HostPage extends StatelessWidget {
  const HostPage({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(30, 26, 30, 30),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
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
                      '被控端服务提供永久连接码与临时连接码；主控端只需填写本机 IP/域名与 6 位连接码。',
                      style: TextStyle(fontSize: 12.5, color: MzColors.muted),
                    ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 20),
          LayoutBuilder(
            builder: (context, constraints) {
              const codeCard = _CodeExplanationCard();
              final rightPanels = Column(
                children: [
                  MzPanel(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        PanelTitle(title: '连接码规则'),
                        SettingRow(
                          title: '永久连接码',
                          subtitle: '启动时由 --permanent-code 或本地配置文件提供，可长期重复使用',
                          trailing: StatusPill(text: '长期有效'),
                        ),
                        SettingRow(
                          title: '临时连接码',
                          subtitle: '每次启动随机生成；仅本次会话有效，会话结束后立即失效且不能再次连接',
                          trailing: StatusPill(text: '会话结束失效', online: false),
                          showDivider: false,
                        ),
                      ],
                    ),
                  ),
                  SizedBox(height: 14),
                  MzPanel(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        PanelTitle(title: '启动方式'),
                        Text(
                          'Windows：mz-host --permanent-code 123456\n'
                          'Linux：mz-linux-host --permanent-code 123456',
                          style: mzMono(size: 11.5, color: MzColors.muted, height: 1.6),
                        ),
                        SizedBox(height: 10),
                        Text(
                          '启动后终端会打印本机局域网地址（如 ws://10.0.0.110:8080/ws）、永久连接码与本次临时连接码。'
                          '也支持通过域名（含 DDNS）、IPv6 或 wss:// 直连网关访问。',
                          style: TextStyle(fontSize: 12, color: MzColors.dim, height: 1.6),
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
                    const Expanded(flex: 104, child: codeCard),
                    const SizedBox(width: 18),
                    Expanded(flex: 96, child: rightPanels),
                  ],
                );
              }
              return Column(
                children: [codeCard, const SizedBox(height: 16), rightPanels],
              );
            },
          ),
        ],
      ),
    );
  }
}

class _CodeExplanationCard extends StatelessWidget {
  const _CodeExplanationCard();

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
          const Padding(
            padding: EdgeInsets.all(22),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  '两种连接码',
                  style: TextStyle(fontSize: 11.5, color: MzColors.muted),
                ),
                SizedBox(height: 14),
                _CodeRow(
                  title: '永久连接',
                  codeHint: '6 位数字 · 可重复使用',
                  description: '适合自己常用的设备。只要被控端服务运行且允许被控，就可以用同一个永久连接码反复建立连接。',
                  accent: MzColors.mint,
                ),
                SizedBox(height: 14),
                _CodeRow(
                  title: '临时连接',
                  codeHint: '6 位数字 · 单次会话',
                  description: '适合临时协助他人。被控端每次启动都会生成新的临时连接码；本次会话结束后立即失效，之后再用该码连接会被拒绝。',
                  accent: MzColors.amber,
                ),
                SizedBox(height: 18),
                Text(
                  '提示：连接码不会保存在主控端的最近连接记录中；从最近连接回填后仍需重新输入连接码。',
                  style: TextStyle(fontSize: 11.5, color: MzColors.dim, height: 1.6),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _CodeRow extends StatelessWidget {
  const _CodeRow({
    required this.title,
    required this.codeHint,
    required this.description,
    required this.accent,
  });

  final String title;
  final String codeHint;
  final String description;
  final Color accent;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(13),
        color: Colors.white.withValues(alpha: 0.03),
        border: Border.all(color: accent.withValues(alpha: 0.28)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Text(
                title,
                style: TextStyle(
                  fontSize: 14,
                  fontWeight: FontWeight.w600,
                  color: accent,
                ),
              ),
              const SizedBox(width: 10),
              Text(
                codeHint,
                style: const TextStyle(fontSize: 11, color: MzColors.dim),
              ),
            ],
          ),
          const SizedBox(height: 8),
          Text(
            description,
            style: const TextStyle(fontSize: 12, color: MzColors.muted, height: 1.6),
          ),
        ],
      ),
    );
  }
}