import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../state/session_diagnostics.dart';
import '../theme/mz_theme.dart';
import 'common.dart';

/// 会话连接诊断面板（T4.5）：路径、RTT、码率、帧率、丢包、候选地址与排查建议。
///
/// 会话中作为右上角浮动面板展示，连接页通过 [showDiagnosticsDialog] 以弹窗展示。
class SessionDiagnosticsPanel extends StatelessWidget {
  const SessionDiagnosticsPanel({super.key, required this.state, this.onClose});

  final AppState state;
  final VoidCallback? onClose;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: state,
      builder: (context, _) {
        final d = state.diagnostics;
        return MzPanel(
          padding: const EdgeInsets.all(16),
          borderColor: MzColors.line2,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxHeight: 540),
            child: SingleChildScrollView(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      const Icon(
                        Icons.monitor_heart_outlined,
                        size: 16,
                        color: MzColors.mint,
                      ),
                      const SizedBox(width: 8),
                      const Expanded(
                        child: Text(
                          '连接诊断',
                          style: TextStyle(
                            fontSize: 14,
                            fontWeight: FontWeight.w600,
                            color: MzColors.text,
                          ),
                        ),
                      ),
                      if (onClose != null)
                        MouseRegion(
                          cursor: SystemMouseCursors.click,
                          child: GestureDetector(
                            onTap: onClose,
                            child: const Padding(
                              padding: EdgeInsets.all(2),
                              child: Icon(
                                Icons.close,
                                size: 16,
                                color: MzColors.muted,
                              ),
                            ),
                          ),
                        ),
                    ],
                  ),
                  const SizedBox(height: 4),
                  Text(
                    '${state.deviceName} · ${state.deviceCode}',
                    style: mzMono(size: 10.5, color: MzColors.dim),
                  ),
                  const SizedBox(height: 12),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      _MetricChip(
                        icon: d.isP2p ? Icons.bolt : Icons.route,
                        label: d.path,
                        good: d.isP2p,
                      ),
                      _MetricChip(icon: Icons.speed, label: '${d.rttMs} ms'),
                      _MetricChip(
                        icon: Icons.bar_chart,
                        label: '${d.bitrateKbps} kbps',
                      ),
                      _MetricChip(
                        icon: Icons.videocam_outlined,
                        label: '${d.fps} fps',
                      ),
                      _MetricChip(
                        icon: Icons.show_chart,
                        label: '丢包 ${d.lossPercent.toStringAsFixed(1)}%',
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  _DiagRow(label: '路径', value: '${d.path} · ${d.transport}'),
                  _DiagRow(
                    label: '分辨率',
                    value: '${d.resolution} · ${d.fps} fps',
                  ),
                  _DiagRow(label: '编解码', value: d.codec),
                  _DiagRow(label: 'IP 族', value: d.ipFamily),
                  _DiagRow(label: '本地候选', value: d.localCandidate),
                  _DiagRow(label: '远端候选', value: d.remoteCandidate),
                  _DiagRow(label: 'NAT 类型', value: d.natType),
                  _DiagRow(label: '重连次数', value: '${d.reconnectCount}'),
                  _DiagRow(
                    label: '端到端加密',
                    value: d.encrypted ? 'DTLS-SRTP 已启用' : '未启用',
                  ),
                  const SizedBox(height: 12),
                  const Text(
                    '排查建议',
                    style: TextStyle(
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                      color: MzColors.text,
                    ),
                  ),
                  const SizedBox(height: 8),
                  for (final tip in d.tips) ...[
                    _TipRow(tip: tip),
                    const SizedBox(height: 8),
                  ],
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

/// 以模态弹窗展示诊断面板（连接页“查看连接诊断”使用）。
Future<void> showDiagnosticsDialog(BuildContext context, AppState state) {
  return showDialog<void>(
    context: context,
    builder: (dialogContext) => Dialog(
      backgroundColor: Colors.transparent,
      child: SizedBox(
        width: 440,
        child: SessionDiagnosticsPanel(
          state: state,
          onClose: () => Navigator.of(dialogContext).pop(),
        ),
      ),
    ),
  );
}

class _MetricChip extends StatelessWidget {
  const _MetricChip({
    required this.icon,
    required this.label,
    this.good = false,
  });

  final IconData icon;
  final String label;
  final bool good;

  @override
  Widget build(BuildContext context) {
    final color = good ? MzColors.mint : MzColors.muted;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(8),
        color: good
            ? MzColors.mint.withValues(alpha: 0.08)
            : MzColors.white03,
        border: Border.all(
          color: good ? MzColors.mint.withValues(alpha: 0.28) : MzColors.line,
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 12, color: good ? const Color(0xFF9AF3D8) : color),
          const SizedBox(width: 5),
          Text(
            label,
            style: mzMono(
              size: 10.5,
              color: good ? const Color(0xFF9AF3D8) : MzColors.muted,
            ),
          ),
        ],
      ),
    );
  }
}

class _DiagRow extends StatelessWidget {
  const _DiagRow({required this.label, required this.value});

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
            width: 62,
            child: Text(
              label,
              style: const TextStyle(fontSize: 11, color: MzColors.dim),
            ),
          ),
          Expanded(
            child: Text(
              value,
              style: mzMono(size: 11, color: MzColors.muted),
            ),
          ),
        ],
      ),
    );
  }
}

class _TipRow extends StatelessWidget {
  const _TipRow({required this.tip});

  final DiagnosticTip tip;

  @override
  Widget build(BuildContext context) {
    final color = tip.ok ? MzColors.mint : MzColors.amber;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Icon(
          tip.ok ? Icons.check_circle_outline : Icons.error_outline,
          size: 14,
          color: color,
        ),
        const SizedBox(width: 8),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                tip.title,
                style: TextStyle(
                  fontSize: 11.5,
                  fontWeight: FontWeight.w500,
                  color: tip.ok ? MzColors.text : const Color(0xFFFFD79A),
                ),
              ),
              const SizedBox(height: 2),
              Text(
                tip.detail,
                style: const TextStyle(
                  fontSize: 10.5,
                  color: MzColors.dim,
                  height: 1.35,
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}
