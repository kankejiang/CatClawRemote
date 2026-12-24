import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../state/direct_endpoint.dart';
import '../theme/mz_theme.dart';
import 'common.dart';

/// 域名/IP 直连证书指纹确认 / 指纹变化拒绝弹窗（T4.7）。
class DirectPromptDialog extends StatelessWidget {
  const DirectPromptDialog({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final prompt = state.directPrompt;
        if (prompt == null) return const SizedBox.shrink();
        final isConfirm = prompt.kind == DirectPromptKind.confirm;
        final expected = prompt.expectedFingerprint;
        return Positioned.fill(
          child: Stack(
            alignment: Alignment.center,
            children: [
              Positioned.fill(
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: state.cancelDirectPrompt,
                  child: Container(
                    color: const Color(0xFF03060B).withValues(alpha: 0.72),
                  ),
                ),
              ),
              Container(
                width: 500,
                constraints: const BoxConstraints(maxWidth: 500),
                margin: const EdgeInsets.all(20),
                padding: const EdgeInsets.all(26),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(22),
                  gradient: const LinearGradient(
                    begin: Alignment.topLeft,
                    end: Alignment.bottomRight,
                    colors: [Color(0xFF141D2C), Color(0xFF0C121C)],
                  ),
                  border: Border.all(
                    color: Colors.white.withValues(alpha: 0.13),
                  ),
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
                    IconBadge(
                      icon: isConfirm
                          ? Icons.verified_user_outlined
                          : Icons.gpp_bad_outlined,
                      color: isConfirm ? MzColors.accent2 : MzColors.red,
                      size: 46,
                      radius: 14,
                      iconSize: 22,
                    ),
                    const SizedBox(height: 16),
                    Text(
                      isConfirm ? '确认主机证书指纹' : '证书指纹已变化，已拒绝连接',
                      style: const TextStyle(
                        fontSize: 18,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                      ),
                    ),
                    const SizedBox(height: 6),
                    Text(
                      isConfirm
                          ? '首次连接该主机。请与被控端终端打印的证书指纹（SHA-256）逐位核对，一致后再信任并连接。'
                          : '已保存的信任指纹与当前探测结果不一致，可能为主机重装/换证书或中间人攻击。已拒绝建立连接。',
                      style: const TextStyle(
                        fontSize: 12.5,
                        height: 1.6,
                        color: MzColors.muted,
                      ),
                    ),
                    const SizedBox(height: 14),
                    _InfoRow(label: '主机地址', value: prompt.endpoint.url),
                    _InfoRow(
                      label: 'IPv4 (A)',
                      value: prompt.resolution.ipv4.isEmpty
                          ? '无'
                          : prompt.resolution.ipv4.join(', '),
                    ),
                    _InfoRow(
                      label: 'IPv6 (AAAA)',
                      value: prompt.resolution.ipv6.isEmpty
                          ? '无'
                          : prompt.resolution.ipv6.join(', '),
                    ),
                    const SizedBox(height: 12),
                    if (isConfirm)
                      _FingerprintBox(
                        label: '证书指纹 (SHA-256)',
                        fingerprint: prompt.fingerprint,
                        danger: false,
                      )
                    else ...[
                      if (expected != null)
                        _FingerprintBox(
                          label: '已保存期望指纹',
                          fingerprint: expected,
                          danger: false,
                        ),
                      if (expected != null) const SizedBox(height: 10),
                      _FingerprintBox(
                        label: '当前实际指纹',
                        fingerprint: prompt.fingerprint,
                        danger: true,
                      ),
                    ],
                    const SizedBox(height: 18),
                    Row(
                      children: [
                        Expanded(
                          child: MzButton(
                            label: '取消',
                            expand: true,
                            onPressed: state.cancelDirectPrompt,
                          ),
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: isConfirm
                              ? MzButton(
                                  label: '信任并连接',
                                  icon: Icons.shield_outlined,
                                  variant: MzButtonVariant.primary,
                                  expand: true,
                                  onPressed: state.confirmDirectTrust,
                                )
                              : MzButton(
                                  label: '清除信任记录',
                                  icon: Icons.delete_outline,
                                  variant: MzButtonVariant.danger,
                                  expand: true,
                                  onPressed: state.clearDirectTrustAndClose,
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
      },
    );
  }
}

class _InfoRow extends StatelessWidget {
  const _InfoRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 3),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 86,
            child: Text(
              label,
              style: const TextStyle(fontSize: 11.5, color: MzColors.dim),
            ),
          ),
          Expanded(
            child: Text(
              value,
              style: mzMono(size: 11.5, color: MzColors.muted),
            ),
          ),
        ],
      ),
    );
  }
}

class _FingerprintBox extends StatelessWidget {
  const _FingerprintBox({
    required this.label,
    required this.fingerprint,
    required this.danger,
  });

  final String label;
  final String fingerprint;
  final bool danger;

  @override
  Widget build(BuildContext context) {
    final color = danger ? const Color(0xFFFFB3BA) : MzColors.text;
    final rows = fingerprintRows(fingerprint);
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(10),
        color: danger
            ? MzColors.red.withValues(alpha: 0.08)
            : Colors.white.withValues(alpha: 0.035),
        border: Border.all(
          color: danger
              ? MzColors.red.withValues(alpha: 0.3)
              : MzColors.line2,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            style: const TextStyle(fontSize: 10.5, color: MzColors.dim),
          ),
          const SizedBox(height: 6),
          for (final row in rows)
            Padding(
              padding: const EdgeInsets.only(bottom: 2),
              child: Text(
                row,
                style: mzMono(size: 11.5, color: color, letterSpacing: 0.4),
              ),
            ),
        ],
      ),
    );
  }
}
