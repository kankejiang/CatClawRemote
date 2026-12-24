import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import '../widgets/common.dart';
import '../widgets/diagnostics_panel.dart';

/// 连接设备：设备码 / 临时密码表单 + 最近连接 + 核心卖点。
class DevicesPage extends StatefulWidget {
  const DevicesPage({super.key, required this.state});

  final AppState state;

  @override
  State<DevicesPage> createState() => _DevicesPageState();
}

class _DevicesPageState extends State<DevicesPage> {
  late final TextEditingController _codeController = TextEditingController(
    text: widget.state.deviceCode,
  );
  late final TextEditingController _directController = TextEditingController();
  late final TextEditingController _directDeviceController =
      TextEditingController(text: widget.state.deviceCode);
  late final TextEditingController _passController = TextEditingController(
    text: '482916',
  );

  @override
  void dispose() {
    _codeController.dispose();
    _directController.dispose();
    _directDeviceController.dispose();
    _passController.dispose();
    super.dispose();
  }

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
                      '连接一台电脑',
                      style: TextStyle(
                        fontSize: 21,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                        letterSpacing: 0.2,
                      ),
                    ),
                    SizedBox(height: 5),
                    Text(
                      '输入设备码和临时密码，或从最近设备继续。连接建立后音视频走 P2P，不经过信令服务器。',
                      style: TextStyle(fontSize: 12.5, color: MzColors.muted),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 14),
              MzButton(
                label: '扫码连接',
                icon: Icons.qr_code_scanner,
                size: MzButtonSize.sm,
                onPressed: () => state.addToast('扫码连接：正式版将调用摄像头识别二维码'),
              ),
            ],
          ),
          const SizedBox(height: 20),
          LayoutBuilder(
            builder: (context, constraints) {
              final connectPanel = _ConnectPanel(
                state: state,
                codeController: _codeController,
                directController: _directController,
                directDeviceController: _directDeviceController,
                passController: _passController,
                onRememberChanged: (value) {
                  state.setField(() => state.remember = value);
                },
              );
              final recentPanel = _RecentPanel(state: state);

              if (constraints.maxWidth >= 820) {
                return Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(flex: 100, child: connectPanel),
                    const SizedBox(width: 18),
                    Expanded(flex: 108, child: recentPanel),
                  ],
                );
              }
              return Column(
                children: [
                  connectPanel,
                  const SizedBox(height: 16),
                  recentPanel,
                ],
              );
            },
          ),
          const SizedBox(height: 16),
          LayoutBuilder(
            builder: (context, constraints) {
              const cards = [
                FeatureCard(
                  icon: Icons.bolt,
                  iconColor: MzColors.mint,
                  title: 'P2P 直连 · 12 ms',
                  subtitle: '打洞失败自动回退 TURN',
                ),
                FeatureCard(
                  icon: Icons.shield_outlined,
                  iconColor: MzColors.accent2,
                  title: 'DTLS-SRTP 端到端加密',
                  subtitle: '信令与中继均无法解密内容',
                ),
                FeatureCard(
                  icon: Icons.public,
                  iconColor: Color(0xFF8DB8FF),
                  title: 'IPv4 / IPv6 双栈',
                  subtitle: '支持域名直连与 DDNS 更新',
                ),
              ];
              if (constraints.maxWidth >= 720) {
                return Row(
                  children: [
                    Expanded(child: cards[0]),
                    const SizedBox(width: 12),
                    Expanded(child: cards[1]),
                    const SizedBox(width: 12),
                    Expanded(child: cards[2]),
                  ],
                );
              }
              return Column(
                children: [
                  cards[0],
                  const SizedBox(height: 10),
                  cards[1],
                  const SizedBox(height: 10),
                  cards[2],
                ],
              );
            },
          ),
        ],
      ),
    );
  }
}

class _ConnectPanel extends StatelessWidget {
  const _ConnectPanel({
    required this.state,
    required this.codeController,
    required this.directController,
    required this.directDeviceController,
    required this.passController,
    required this.onRememberChanged,
  });

  final AppState state;
  final TextEditingController codeController;
  final TextEditingController directController;
  final TextEditingController directDeviceController;
  final TextEditingController passController;
  final ValueChanged<bool> onRememberChanged;

  @override
  Widget build(BuildContext context) {
    final isDirect = state.connectMode == 'direct';
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              _ConnectModeTab(
                label: '设备码',
                icon: Icons.pin_outlined,
                selected: !isDirect,
                onTap: () => state.setConnectMode('code'),
              ),
              const SizedBox(width: 8),
              _ConnectModeTab(
                label: '域名/IP 直连',
                icon: Icons.public,
                selected: isDirect,
                onTap: () => state.setConnectMode('direct'),
              ),
            ],
          ),
          const SizedBox(height: 16),
          if (!isDirect) ...[
            const _FieldLabel('设备码'),
            MzTextField(
              controller: codeController,
              hint: '例如 MZ-8F3K-2Q',
              icon: Icons.monitor_outlined,
            ),
          ] else ...[
            const _FieldLabel('主机地址（域名或 IP）'),
            MzTextField(
              controller: directController,
              hint: 'wss://desktop.example.test:8443/ws',
              icon: Icons.public,
            ),
            const SizedBox(height: 14),
            const _FieldLabel('被控端设备码'),
            MzTextField(
              controller: directDeviceController,
              hint: '例如 MZ-8F3K-2Q',
              icon: Icons.pin_outlined,
            ),
          ],
          const SizedBox(height: 14),
          const _FieldLabel('临时密码'),
          MzTextField(
            controller: passController,
            hint: '6 位临时密码',
            icon: Icons.lock_outline,
            obscureText: true,
          ),
          if (isDirect && state.directResolution != null) ...[
            const SizedBox(height: 10),
            Container(
              width: double.infinity,
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(9),
                color: MzColors.mint.withValues(alpha: 0.06),
                border: Border.all(
                  color: MzColors.mint.withValues(alpha: 0.22),
                ),
              ),
              child: Row(
                children: [
                  const Icon(
                    Icons.dns_outlined,
                    size: 14,
                    color: MzColors.mint,
                  ),
                  const SizedBox(width: 7),
                  Expanded(
                    child: Text(
                      state.directResolution!.summary,
                      style: const TextStyle(
                        fontSize: 11.5,
                        color: Color(0xFF9AF3D8),
                      ),
                    ),
                  ),
                  Text(
                    state.directResolution!.ipFamilyLabel,
                    style: const TextStyle(fontSize: 10.5, color: MzColors.dim),
                  ),
                ],
              ),
            ),
          ],
          const SizedBox(height: 14),
          Row(
            children: [
              _MzCheckbox(
                value: state.remember,
                label: '记住此设备',
                onChanged: onRememberChanged,
              ),
              const Spacer(),
              const Text(
                '密码 5 分钟内有效',
                style: TextStyle(fontSize: 11, color: MzColors.dim),
              ),
            ],
          ),
          const SizedBox(height: 16),
          if (!isDirect)
            MzButton(
              label: '连接设备',
              icon: Icons.bolt,
              variant: MzButtonVariant.primary,
              size: MzButtonSize.big,
              expand: true,
              onPressed: () {
                state.tryConnect(codeController.text, passController.text);
              },
            )
          else
            MzButton(
              label: state.directBusy ? '正在解析并探测证书…' : '连接直连主机',
              icon: Icons.travel_explore,
              variant: MzButtonVariant.primary,
              size: MzButtonSize.big,
              expand: true,
              onPressed: state.directBusy
                  ? null
                  : () {
                      state.tryDirectConnect(
                        directController.text,
                        directDeviceController.text,
                        passController.text,
                      );
                    },
            ),
          if (state.connectError != null) ...[
            const SizedBox(height: 10),
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Icon(Icons.error_outline, size: 14, color: MzColors.red),
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    state.connectError!,
                    style: const TextStyle(
                      fontSize: 11.5,
                      color: Color(0xFFFFB3BA),
                    ),
                  ),
                ),
              ],
            ),
          ],
          const SizedBox(height: 13),
          Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              const Text(
                '遇到问题？',
                style: TextStyle(fontSize: 12, color: MzColors.dim),
              ),
              MzButton(
                label: '查看连接诊断',
                variant: MzButtonVariant.link,
                onPressed: () => showDiagnosticsDialog(context, state),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _ConnectModeTab extends StatelessWidget {
  const _ConnectModeTab({
    required this.label,
    required this.icon,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final IconData icon;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 150),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(9),
            gradient: selected ? MzGradients.primaryButton : null,
            color: selected ? null : Colors.white.withValues(alpha: 0.04),
            border: Border.all(
              color: selected
                  ? Colors.transparent
                  : Colors.white.withValues(alpha: 0.14),
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                icon,
                size: 14,
                color: selected ? Colors.white : MzColors.muted,
              ),
              const SizedBox(width: 6),
              Text(
                label,
                style: TextStyle(
                  fontSize: 11.5,
                  fontWeight: selected ? FontWeight.w600 : FontWeight.w400,
                  color: selected ? Colors.white : MzColors.muted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _RecentPanel extends StatelessWidget {
  const _RecentPanel({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PanelTitle(title: '最近连接', trailing: '3 台设备'),
          Column(
            children: [
              for (var i = 0; i < recentDevices.length; i++) ...[
                if (i > 0) const SizedBox(height: 10),
                DeviceRow(
                  name: recentDevices[i].name,
                  subtitle: recentDevices[i].sub,
                  os: recentDevices[i].os,
                  online: recentDevices[i].online,
                  onConnect: () => state.startConnect(recentDevices[i].name),
                ),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

class _FieldLabel extends StatelessWidget {
  const _FieldLabel(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(bottom: 7),
      child: Text(
        text,
        style: const TextStyle(
          fontSize: 11.5,
          color: MzColors.muted,
          letterSpacing: 0.3,
        ),
      ),
    );
  }
}

class _MzCheckbox extends StatelessWidget {
  const _MzCheckbox({
    required this.value,
    required this.label,
    required this.onChanged,
  });

  final bool value;
  final String label;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => onChanged(!value),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            AnimatedContainer(
              duration: const Duration(milliseconds: 140),
              width: 15,
              height: 15,
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(4),
                gradient: value ? MzGradients.primaryButton : null,
                color: value ? null : Colors.transparent,
                border: Border.all(
                  color: value ? Colors.transparent : MzColors.line2,
                ),
              ),
              child: value
                  ? const Icon(Icons.check, size: 11, color: Colors.white)
                  : null,
            ),
            const SizedBox(width: 8),
            Text(
              label,
              style: const TextStyle(fontSize: 12, color: MzColors.muted),
            ),
          ],
        ),
      ),
    );
  }
}
