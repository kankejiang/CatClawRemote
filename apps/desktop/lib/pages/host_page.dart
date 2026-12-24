import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../state/host_state.dart';
import '../theme/mz_theme.dart';
import '../widgets/common.dart';

/// 本机被控：读取被控端发布的状态文件，展示真实永久连接码（MZP1. 加密长令牌）与
/// 本次临时连接码；点击连接码卡片弹出详情弹窗并提供复制按钮。
class HostPage extends StatelessWidget {
  const HostPage({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final host = state.hostState;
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
                      '被控端服务提供永久连接码（MZP1. 加密长令牌）与临时连接码（6 位数字）；点击连接码可查看完整内容并复制。',
                      style: TextStyle(fontSize: 12.5, color: MzColors.muted),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 14),
              MzButton(
                label: '刷新状态',
                icon: Icons.refresh,
                size: MzButtonSize.sm,
                onPressed: () async {
                  await state.refreshHostState();
                  if (!context.mounted) return;
                  state.addToast(
                    state.hostState == null ? '未检测到运行中的被控端' : '已刷新被控端状态',
                  );
                },
              ),
            ],
          ),
          const SizedBox(height: 20),
          LayoutBuilder(
            builder: (context, constraints) {
              final codeCard = _CodeExplanationCard(host: host, state: state);
              final rightPanels = Column(
                children: [
                  _HostStatusPanel(state: state),
                  const SizedBox(height: 14),
                  MzPanel(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const PanelTitle(title: '连接码规则'),
                        const SettingRow(
                          title: '永久连接码',
                          subtitle: 'MZP1. 开头的加密长令牌，内含设备码、设备名与签发时间；由本机设备身份派生密钥加密，可长期重复使用',
                          trailing: StatusPill(text: '长期有效'),
                        ),
                        const SettingRow(
                          title: '临时连接码',
                          subtitle: '每次启动随机生成 6 位数字；仅本次会话有效，会话结束后立即失效且不能再次连接',
                          trailing: StatusPill(text: '会话结束失效', online: false),
                          showDivider: false,
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 14),
                  const _StartGuidePanel(),
                ],
              );

              if (constraints.maxWidth >= 860) {
                return Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(flex: 104, child: codeCard),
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

class _HostStatusPanel extends StatelessWidget {
  const _HostStatusPanel({required this.state});

  final AppState state;

  String _formatTime(int ms) {
    if (ms <= 0) return '未知';
    final time = DateTime.fromMillisecondsSinceEpoch(ms);
    String two(int value) => value.toString().padLeft(2, '0');
    return '${two(time.hour)}:${two(time.minute)}:${two(time.second)}';
  }

  @override
  Widget build(BuildContext context) {
    final host = state.hostState;
    if (host == null) {
      return MzPanel(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const PanelTitle(title: '被控端状态', trailing: '未运行'),
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Icon(Icons.info_outline, size: 15, color: MzColors.amber),
                const SizedBox(width: 8),
                const Expanded(
                  child: Text(
                    '未检测到本机被控端状态文件。请先启动 mz-host（Windows）或 mz-linux-host（Linux），'
                    '启动后这里会自动显示设备信息与真实连接码。',
                    style: TextStyle(
                      fontSize: 12,
                      color: MzColors.muted,
                      height: 1.6,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Text(
              '状态文件：${defaultHostStatePath()}',
              style: mzMono(size: 10.5, color: MzColors.dim, height: 1.5),
            ),
          ],
        ),
      );
    }
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PanelTitle(title: '被控端状态', trailing: '运行中'),
          _StateRow(label: '设备', value: '${host.name}（${host.deviceId}）'),
          _StateRow(label: '平台', value: host.platformLabel),
          _StateRow(label: '局域网地址', value: host.lanWsUrl),
          if (host.directWsUrl != null)
            _StateRow(label: '直连地址', value: host.directWsUrl!),
          if (host.tlsFingerprint != null)
            _StateRow(label: 'TLS 指纹', value: host.tlsFingerprint!, mono: true),
          _StateRow(label: '进程 PID', value: '${host.pid}'),
          _StateRow(label: '启动时间', value: _formatTime(host.startedAtMs)),
        ],
      ),
    );
  }
}

class _StateRow extends StatelessWidget {
  const _StateRow({
    required this.label,
    required this.value,
    this.mono = false,
  });

  final String label;
  final String value;
  final bool mono;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 76,
            child: Text(
              label,
              style: const TextStyle(fontSize: 11.5, color: MzColors.dim),
            ),
          ),
          Expanded(
            child: Text(
              value,
              style: mono
                  ? mzMono(size: 11, color: MzColors.muted, height: 1.5)
                  : const TextStyle(
                      fontSize: 11.5,
                      color: MzColors.muted,
                      height: 1.5,
                    ),
            ),
          ),
        ],
      ),
    );
  }
}

class _StartGuidePanel extends StatelessWidget {
  const _StartGuidePanel();

  @override
  Widget build(BuildContext context) {
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PanelTitle(title: '启动方式'),
          Text(
            'Windows：mz-host.exe\n'
            'Linux：mz-linux-host',
            style: mzMono(size: 11.5, color: MzColors.text, height: 1.6),
          ),
          const SizedBox(height: 10),
          const Text(
            '无需手动指定连接码：首次启动会生成并保存 MZP1. 加密永久连接码，每次启动还会生成新的 6 位临时连接码，'
            '启动后终端会打印局域网地址与连接码，同时写入本机状态文件供此页面展示。也可用 --permanent-code 指定已有永久码。',
            style: TextStyle(fontSize: 12, color: MzColors.dim, height: 1.6),
          ),
        ],
      ),
    );
  }
}

class _CodeExplanationCard extends StatelessWidget {
  const _CodeExplanationCard({required this.host, required this.state});

  final HostRuntimeState? host;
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
                  radius: 1.4,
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
                Row(
                  children: [
                    const Text(
                      '两种连接码',
                      style: TextStyle(fontSize: 11.5, color: MzColors.muted),
                    ),
                    const Spacer(),
                    StatusPill(
                      text: host == null ? '被控端未运行' : '被控端运行中',
                      online: host != null,
                    ),
                  ],
                ),
                const SizedBox(height: 14),
                _CodeCard(
                  title: '永久连接',
                  codePreview: host == null
                      ? '启动被控端后显示'
                      : _previewCode(host!.permanentCode),
                  codeHint: 'MZP1. 加密长令牌 · 含设备信息',
                  description: '适合自己常用的设备。永久连接码为 MZP1. 开头的长密码，使用设备身份派生的 AES-256-GCM 密钥加密，内含设备信息，只要被控端服务运行即可反复使用。',
                  accent: MzColors.mint,
                  available: host != null,
                  onTap: () => _showCodeDialog(
                    context,
                    state: state,
                    kind: _CodeKind.permanent,
                    host: host,
                  ),
                ),
                const SizedBox(height: 14),
                _CodeCard(
                  title: '临时连接',
                  codePreview: host == null
                      ? '启动被控端后显示'
                      : _maskTemporaryCode(host!.temporaryCode),
                  codeHint: '6 位数字 · 单次会话',
                  description: '适合临时协助他人。被控端每次启动都会生成新的 6 位临时连接码；本次会话结束后立即失效，之后再用该码连接会被拒绝。',
                  accent: MzColors.amber,
                  available: host != null,
                  onTap: () => _showCodeDialog(
                    context,
                    state: state,
                    kind: _CodeKind.temporary,
                    host: host,
                  ),
                ),
                const SizedBox(height: 18),
                const Text(
                  '点击连接码卡片可查看完整连接码并复制。连接码不会保存在主控端的最近连接记录中；从最近连接回填后仍需重新输入连接码。',
                  style: TextStyle(
                    fontSize: 11.5,
                    color: MzColors.dim,
                    height: 1.6,
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  String _previewCode(String code) {
    if (code.length <= 20) return code;
    return '${code.substring(0, 14)}…${code.substring(code.length - 4)}';
  }

  String _maskTemporaryCode(String code) {
    if (code.length <= 2) return '••••••';
    return '${code.substring(0, 2)}${'•' * (code.length - 2)}';
  }
}

enum _CodeKind { permanent, temporary }

String _wrapLongCode(String code) {
  if (code.length <= 48) return code;
  final buffer = StringBuffer();
  for (var index = 0; index < code.length; index += 48) {
    final end = index + 48 < code.length ? index + 48 : code.length;
    if (index > 0) buffer.write('\n');
    buffer.write(code.substring(index, end));
  }
  return buffer.toString();
}

Future<void> _showCodeDialog(
  BuildContext context, {
  required AppState state,
  required _CodeKind kind,
  required HostRuntimeState? host,
}) {
  final isPermanent = kind == _CodeKind.permanent;
  final code = host == null
      ? null
      : (isPermanent ? host.permanentCode : host.temporaryCode);
  return showDialog<void>(
    context: context,
    barrierColor: const Color(0xD903060B),
    builder: (_) => _CodeDialog(
      title: isPermanent ? '永久连接码' : '临时连接码',
      accent: isPermanent ? MzColors.mint : MzColors.amber,
      icon: isPermanent ? Icons.key_outlined : Icons.timer_outlined,
      code: code,
      deviceName: host?.name,
      deviceId: host?.deviceId,
      explanation: isPermanent
          ? '这是本机专属的加密永久连接码：以 MZP1. 开头，使用设备身份派生的 AES-256-GCM 密钥加密并认证，密文内含设备码、设备名、签发时间与随机秘密。请像保管密码一样保管，不要发给不可信的人。'
          : '这是本次被控端启动随机生成的 6 位临时连接码，仅本次会话有效；本次会话结束后立即失效，不能再次连接。',
      onCopy: () {
        if (code == null) return;
        // 复制到剪贴板并提示，弹窗按钮同时切换为「已复制」。
        state.copyText(code, toastText: isPermanent ? '已复制永久连接码' : '已复制临时连接码');
      },
      onRefresh: () {
        state.refreshHostState();
      },
    ),
  );
}

class _CodeDialog extends StatefulWidget {
  const _CodeDialog({
    required this.title,
    required this.accent,
    required this.icon,
    required this.code,
    required this.deviceName,
    required this.deviceId,
    required this.explanation,
    required this.onCopy,
    required this.onRefresh,
  });

  final String title;
  final Color accent;
  final IconData icon;
  final String? code;
  final String? deviceName;
  final String? deviceId;
  final String explanation;
  final VoidCallback onCopy;
  final VoidCallback onRefresh;

  @override
  State<_CodeDialog> createState() => _CodeDialogState();
}

class _CodeDialogState extends State<_CodeDialog> {
  bool _copied = false;

  @override
  Widget build(BuildContext context) {
    final code = widget.code;
    final hasCode = code != null && code.isNotEmpty;
    return Dialog(
      backgroundColor: Colors.transparent,
      elevation: 0,
      child: Container(
        width: 520,
        constraints: const BoxConstraints(maxWidth: 520),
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
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  IconBadge(
                    icon: widget.icon,
                    color: widget.accent,
                    size: 44,
                    radius: 13,
                    iconSize: 21,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Text(
                      widget.title,
                      style: const TextStyle(
                        fontSize: 18,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: '关闭',
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close, color: MzColors.dim),
                  ),
                ],
              ),
              const SizedBox(height: 12),
              if (hasCode) ...[
                if (widget.deviceName != null || widget.deviceId != null) ...[
                  Row(
                    children: [
                      const Icon(
                        Icons.computer_outlined,
                        size: 14,
                        color: MzColors.dim,
                      ),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(
                          [
                            if (widget.deviceName != null &&
                                widget.deviceName!.isNotEmpty)
                              widget.deviceName!,
                            if (widget.deviceId != null &&
                                widget.deviceId!.isNotEmpty)
                              widget.deviceId!,
                          ].join(' · '),
                          style: const TextStyle(
                            fontSize: 12,
                            color: MzColors.muted,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                ],
                Container(
                  width: double.infinity,
                  padding: const EdgeInsets.symmetric(
                    horizontal: 14,
                    vertical: 13,
                  ),
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(12),
                    color: const Color(0xFF05090F).withValues(alpha: 0.72),
                    border: Border.all(
                      color: widget.accent.withValues(alpha: 0.32),
                    ),
                  ),
                  child: Text(
                    _wrapLongCode(code),
                    style: mzMono(
                      size: 12.5,
                      color: MzColors.text,
                      height: 1.6,
                    ),
                  ),
                ),
                const SizedBox(height: 8),
                Text(
                  '${code.length} 个字符',
                  style: const TextStyle(fontSize: 10.5, color: MzColors.dim),
                ),
              ] else ...[
                Container(
                  width: double.infinity,
                  padding: const EdgeInsets.all(14),
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(12),
                    color: MzColors.amber.withValues(alpha: 0.07),
                    border: Border.all(
                      color: MzColors.amber.withValues(alpha: 0.28),
                    ),
                  ),
                  child: const Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        '被控端尚未运行',
                        style: TextStyle(
                          fontSize: 13,
                          fontWeight: FontWeight.w600,
                          color: MzColors.amber,
                        ),
                      ),
                      SizedBox(height: 6),
                      Text(
                        '请先启动 mz-host（Windows）或 mz-linux-host（Linux）。启动后会自动写入本机状态文件，再点击「刷新状态」即可查看并复制真实连接码。',
                        style: TextStyle(
                          fontSize: 12,
                          color: MzColors.muted,
                          height: 1.6,
                        ),
                      ),
                      SizedBox(height: 8),
                      Text(
                        'Windows: mz-host.exe\nLinux: mz-linux-host',
                        style: TextStyle(
                          fontFamily: 'monospace',
                          fontSize: 11.5,
                          color: MzColors.dim,
                          height: 1.5,
                        ),
                      ),
                    ],
                  ),
                ),
              ],
              const SizedBox(height: 14),
              Text(
                widget.explanation,
                style: const TextStyle(
                  fontSize: 12,
                  color: MzColors.muted,
                  height: 1.6,
                ),
              ),
              const SizedBox(height: 18),
              Row(
                children: [
                  Expanded(
                    child: MzButton(
                      label: '关闭',
                      expand: true,
                      onPressed: () => Navigator.of(context).pop(),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: hasCode
                        ? MzButton(
                            label: _copied ? '已复制' : '复制连接码',
                            icon: _copied ? Icons.check : Icons.copy_rounded,
                            variant: MzButtonVariant.primary,
                            expand: true,
                            onPressed: () {
                              widget.onCopy();
                              setState(() => _copied = true);
                            },
                          )
                        : MzButton(
                            label: '刷新状态',
                            icon: Icons.refresh,
                            variant: MzButtonVariant.primary,
                            expand: true,
                            onPressed: () {
                              widget.onRefresh();
                              Navigator.of(context).pop();
                            },
                          ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _CodeCard extends StatefulWidget {
  const _CodeCard({
    required this.title,
    required this.codePreview,
    required this.codeHint,
    required this.description,
    required this.accent,
    required this.available,
    required this.onTap,
  });

  final String title;
  final String codePreview;
  final String codeHint;
  final String description;
  final Color accent;
  final bool available;
  final VoidCallback onTap;

  @override
  State<_CodeCard> createState() => _CodeCardState();
}

class _CodeCardState extends State<_CodeCard> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          width: double.infinity,
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(13),
            color: _hovered
                ? widget.accent.withValues(alpha: 0.08)
                : Colors.white.withValues(alpha: 0.03),
            border: Border.all(
              color: widget.accent.withValues(alpha: _hovered ? 0.55 : 0.28),
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Text(
                    widget.title,
                    style: TextStyle(
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                      color: widget.accent,
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      widget.codeHint,
                      style: const TextStyle(fontSize: 11, color: MzColors.dim),
                    ),
                  ),
                  Icon(
                    Icons.open_in_new_rounded,
                    size: 14,
                    color: widget.accent.withValues(alpha: 0.9),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.symmetric(
                  horizontal: 10,
                  vertical: 8,
                ),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(9),
                  color: const Color(0xFF05090F).withValues(alpha: 0.55),
                  border: Border.all(color: MzColors.line),
                ),
                child: Text(
                  widget.codePreview,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: mzMono(
                    size: 11.5,
                    color: widget.available ? MzColors.text : MzColors.dim,
                  ),
                ),
              ),
              const SizedBox(height: 8),
              Text(
                widget.description,
                style: const TextStyle(
                  fontSize: 12,
                  color: MzColors.muted,
                  height: 1.6,
                ),
              ),
              const SizedBox(height: 8),
              Row(
                children: [
                  Icon(
                    widget.available
                        ? Icons.touch_app_outlined
                        : Icons.play_circle_outline,
                    size: 13,
                    color: widget.accent,
                  ),
                  const SizedBox(width: 5),
                  Text(
                    widget.available ? '点击查看完整连接码并复制' : '点击查看启动方式',
                    style: TextStyle(
                      fontSize: 11,
                      fontWeight: FontWeight.w500,
                      color: widget.accent,
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}
