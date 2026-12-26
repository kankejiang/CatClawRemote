import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import '../widgets/common.dart';

Future<void> _confirmResetSettings(BuildContext context, AppState state) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('恢复默认设置'),
      content: const Text('将恢复画质、音频、重连等本机偏好默认值，不删除最近连接或历史。'),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('取消'),
        ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: const Text('恢复'),
        ),
      ],
    ),
  );
  if (confirmed == true) state.resetSettings();
}

/// 设置：画面与性能、连接与体验、网络与直连、关于。
class SettingsPage extends StatelessWidget {
  const SettingsPage({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    final panels = [
      _VisualPerformancePanel(state: state),
      _ConnectionPanel(state: state),
      _NetworkPanel(state: state),
      _AboutPanel(state: state),
    ];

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
                      '设置',
                      style: TextStyle(
                        fontSize: 21,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                        letterSpacing: 0.2,
                      ),
                    ),
                    SizedBox(height: 5),
                    Text(
                      '画质、解码与网络策略。修改会即时保存并作用于下一次连接。',
                      style: TextStyle(fontSize: 12.5, color: MzColors.muted),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 14),
              const StatusPill(text: '已自动保存'),
            ],
          ),
          const SizedBox(height: 20),
          LayoutBuilder(
            builder: (context, constraints) {
              if (constraints.maxWidth >= 900) {
                return Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Column(
                        children: [
                          panels[0],
                          const SizedBox(height: 16),
                          panels[2],
                        ],
                      ),
                    ),
                    const SizedBox(width: 16),
                    Expanded(
                      child: Column(
                        children: [
                          panels[1],
                          const SizedBox(height: 16),
                          panels[3],
                        ],
                      ),
                    ),
                  ],
                );
              }
              return Column(
                children: [
                  panels[0],
                  const SizedBox(height: 16),
                  panels[1],
                  const SizedBox(height: 16),
                  panels[2],
                  const SizedBox(height: 16),
                  panels[3],
                ],
              );
            },
          ),
        ],
      ),
    );
  }
}

class _VisualPerformancePanel extends StatelessWidget {
  const _VisualPerformancePanel({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PanelTitle(title: '画面与性能'),
          SettingRow(
            title: '画质档位',
            subtitle: '根据带宽自动调节码率',
            trailing: MzSegmented(
              selected: state.quality,
              options: const [
                SegOption('smooth', '流畅'),
                SegOption('balanced', '均衡'),
                SegOption('hd', '高清'),
              ],
              onSelect: (value) => state.setField(() => state.quality = value),
            ),
          ),
          SettingRow(
            title: '帧率上限',
            subtitle: '局域网推荐 60 fps',
            trailing: MzSegmented(
              selected: state.fps,
              options: const [
                SegOption('30', '30 fps'),
                SegOption('60', '60 fps'),
                SegOption('120', '120 fps'),
              ],
              onSelect: (value) => state.setField(() => state.fps = value),
            ),
          ),
          SettingRow(
            title: '解码方式',
            subtitle: '优先使用硬件解码器',
            trailing: MzSegmented(
              selected: state.decode,
              options: const [
                SegOption('auto', '自动'),
                SegOption('hardware', '硬件'),
                SegOption('software', '软件'),
              ],
              onSelect: (value) => state.setField(() => state.decode = value),
            ),
          ),
          SettingRow(
            title: '硬件编码（H.264）',
            subtitle: 'Media Foundation / VAAPI',
            trailing: MzSwitch(
              value: state.hardware,
              onChanged: (v) => state.setField(() => state.hardware = v),
            ),
            showDivider: false,
          ),
        ],
      ),
    );
  }
}

class _ConnectionPanel extends StatelessWidget {
  const _ConnectionPanel({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PanelTitle(title: '连接与体验'),
          SettingRow(
            title: '剪贴板同步',
            subtitle: '双向同步文本，可随时关闭',
            trailing: MzSwitch(
              value: state.clipboard,
              onChanged: (v) => state.setField(() => state.clipboard = v),
            ),
          ),
          SettingRow(
            title: '声音传输',
            subtitle: 'Opus 音频轨道（Beta）',
            trailing: MzSwitch(
              value: state.audio,
              onChanged: (v) => state.setField(() => state.audio = v),
            ),
          ),
          SettingRow(
            title: '断线自动重连',
            subtitle: '网络切换后 3 秒内恢复会话',
            trailing: MzSwitch(
              value: state.autoReconnect,
              onChanged: (v) => state.setField(() => state.autoReconnect = v),
            ),
          ),
          SettingRow(
            title: '局域网自动发现',
            subtitle: '通过 mDNS 发现附近设备',
            trailing: MzSwitch(
              value: state.lanDiscover,
              onChanged: (v) => state.setField(() => state.lanDiscover = v),
            ),
            showDivider: false,
          ),
        ],
      ),
    );
  }
}

class _NetworkPanel extends StatelessWidget {
  const _NetworkPanel({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PanelTitle(title: '网络与直连'),
          SettingRow(
            title: '直连网关',
            subtitle: 'ws://<IP>:8080/ws（局域网）或 wss://<域名>:8443/ws（TLS）',
            trailing: MzSwitch(
              value: state.directGateway,
              onChanged: (v) => state.setField(() => state.directGateway = v),
            ),
          ),
          SettingRow(
            title: 'DDNS 自动更新',
            subtitle: '公网 IP 变化时更新 A / AAAA 记录',
            trailing: MzSwitch(
              value: state.ddns,
              onChanged: (v) => state.setField(() => state.ddns = v),
            ),
          ),
          const SettingRow(
            title: 'IPv4 / IPv6 双栈',
            subtitle: '同时收集双族 ICE 候选',
            trailing: StatusPill(text: '已启用'),
          ),
          const SettingRow(
            title: 'Cloudflare Tunnel 信令',
            subtitle: '仅转发 SDP / ICE，不承载音视频',
            trailing: StatusPill(text: '暂未开启', online: false),
            showDivider: false,
          ),
        ],
      ),
    );
  }
}

class _AboutPanel extends StatelessWidget {
  const _AboutPanel({required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    return MzPanel(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const PanelTitle(title: '关于'),
          SettingRow(
            title: '猫爪远程',
            subtitle: 'MIT 开源协议 · v0.1.0 概念版',
            trailing: Text(
              'Flutter · Rust',
              style: mzMono(size: 11, color: MzColors.dim),
            ),
          ),
          SettingRow(
            title: '安全与隐私',
            subtitle: '端到端加密，不收集桌面内容',
            trailing: MzButton(
              label: '查看',
              size: MzButtonSize.sm,
              onPressed: () => state.addToast('猫爪远程 v0.1.0 · MIT License'),
            ),
          ),
          SettingRow(
            title: '检查更新',
            subtitle: '当前已是最新版本',
            trailing: MzButton(
              label: '检查',
              size: MzButtonSize.sm,
              onPressed: () => state.addToast('当前已是最新版本'),
            ),
            showDivider: false,
          ),
          SettingRow(
            title: '恢复默认设置',
            subtitle: '仅恢复本机偏好，不删除最近连接或历史',
            trailing: MzButton(
              label: '恢复',
              size: MzButtonSize.sm,
              onPressed: () => _confirmResetSettings(context, state),
            ),
            showDivider: false,
          ),
        ],
      ),
    );
  }
}
