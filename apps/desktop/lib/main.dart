import 'package:material_ui/material_ui.dart';

import 'pages/devices_page.dart';
import 'pages/history_page.dart';
import 'pages/host_page.dart';
import 'pages/session_page.dart';
import 'pages/settings_page.dart';
import 'state/app_state.dart';
import 'state/history_store.dart';
import 'state/recent_connection_store.dart';
import 'state/settings_store.dart';
import 'state/direct_endpoint.dart';
import 'state/native_bridge.dart';
import 'theme/mz_theme.dart';
import 'widgets/common.dart';
import 'widgets/direct_prompt_dialog.dart';
import 'widgets/overlays.dart';
import 'widgets/sidebar.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  NativeBridge? bridge;
  try {
    if (locateNativeLibrary() != null) {
      bridge = await NativeBridge.load();
    }
  } catch (_) {
    bridge = null;
  }
  runApp(
    MzDesktopApp(
      state: AppState(
        nativeBridge: bridge,
        trustStore: defaultDirectTrustStore(),
        recentStore: FileRecentConnectionStore.defaultStore(),
        historyStore: FileHistoryStore.defaultStore(),
        settingsStore: FileSettingsStore.defaultStore(),
      ),
    ),
  );
}

class MzDesktopApp extends StatelessWidget {
  const MzDesktopApp({super.key, this.state});

  /// 可注入的 [AppState]（测试直连解析/探测替身等场景）；为空时由壳创建并销毁。
  final AppState? state;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: '猫爪远程',
      debugShowCheckedModeBanner: false,
      theme: buildMzTheme(),
      home: DesktopShell(state: state),
    );
  }
}

/// PC 端根壳：背景、侧边栏、主内容区与全局浮层（连接遮罩/请求弹窗/直连证书弹窗/Toast）。
class DesktopShell extends StatefulWidget {
  const DesktopShell({super.key, this.state});

  final AppState? state;

  @override
  State<DesktopShell> createState() => _DesktopShellState();
}

class _DesktopShellState extends State<DesktopShell> {
  late final bool _ownsState = widget.state == null;
  late final AppState _state = widget.state ?? AppState();

  @override
  void dispose() {
    if (_ownsState) {
      _state.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: MzColors.bg,
      body: ListenableBuilder(
        listenable: _state,
        builder: (context, _) {
          final inSession = _state.view == PcView.session;
          return Stack(
            children: [
              const MzBackground(),
              Positioned.fill(
                child: inSession
                    ? SessionPage(state: _state)
                    : Row(
                        children: [
                          Sidebar(state: _state),
                          Expanded(child: _buildPage(_state)),
                        ],
                      ),
              ),
              if (_state.connecting) ConnectingOverlay(state: _state),
              if (_state.directPrompt != null) DirectPromptDialog(state: _state),
              Positioned(
                left: 0,
                right: 0,
                bottom: 30,
                child: Center(child: ToastHost(toasts: _state.toasts)),
              ),
            ],
          );
        },
      ),
    );
  }

  Widget _buildPage(AppState state) {
    return switch (state.view) {
      PcView.devices => DevicesPage(state: state),
      PcView.host => HostPage(state: state),
      PcView.history => HistoryPage(state: state),
      PcView.settings => SettingsPage(state: state),
      PcView.session => const SizedBox.shrink(),
    };
  }
}
