import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:mz_desktop/main.dart';
import 'package:mz_desktop/state/app_state.dart';
import 'package:mz_desktop/state/direct_endpoint.dart';
import 'package:mz_desktop/state/host_state.dart';
import 'package:mz_desktop/widgets/common.dart';

const _demoFingerprint =
    'fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229';

Future<List<InternetAddress>> _fakeLookup(String host) async => [
  InternetAddress('10.0.0.110'),
  InternetAddress('2001:db8::10'),
];

Future<String> _fakeProbe(DirectEndpoint endpoint) async => _demoFingerprint;

Future<void> _fillAndConnect(
  WidgetTester tester,
  String address,
  String code,
) async {
  final fields = find.byType(TextField);
  expect(fields, findsNWidgets(2));
  await tester.enterText(fields.at(0), address);
  await tester.enterText(fields.at(1), code);
  await tester.tap(find.widgetWithText(MzButton, '连接电脑'));
  await tester.pump();
}

void main() {
  testWidgets('PC 端启动后展示连接页与导航，且不包含硬编码演示数据', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const MzDesktopApp());
    await tester.pumpAndSettle();

    expect(find.text('连接一台电脑'), findsOneWidget);
    expect(find.text('连接设备'), findsWidgets);
    expect(find.text('本机被控'), findsOneWidget);
    expect(find.text('电脑 IP 或域名'), findsOneWidget);
    expect(find.text('连接码'), findsOneWidget);
    expect(find.text('MZ-8F3K-2Q'), findsNothing);
    expect(find.text('暂无最近连接。成功连接一台电脑后会自动记录 IP/域名，连接码不会保存。'), findsOneWidget);
  });

  testWidgets('本机被控页说明永久连接码与临时连接码规则，不显示演示码', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const MzDesktopApp());
    await tester.pumpAndSettle();

    await tester.tap(find.text('本机被控'));
    await tester.pumpAndSettle();

    expect(find.text('本机被控'), findsWidgets);
    expect(find.text('两种连接码'), findsOneWidget);
    expect(find.text('永久连接'), findsOneWidget);
    expect(find.text('临时连接'), findsOneWidget);
    expect(find.textContaining('本次会话结束后立即失效'), findsWidgets);
    expect(find.text('MZ-8F3K-2Q'), findsNothing);
    expect(find.text('482916'), findsNothing);
    expect(find.text('模拟收到连接请求'), findsNothing);
  });

  testWidgets('本机被控页读取真实被控状态，点击连接码弹窗展示并复制', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final permanent = 'MZP1.${'A' * 100}';
    final copied = <String>[];
    final state = AppState(
      readHostState: () async => HostRuntimeState(
        version: hostStateVersion,
        pid: 4321,
        deviceId: 'MZ-WIN-TEST',
        name: '测试工作站',
        platform: 'windows',
        lanWsUrl: 'ws://10.0.0.110:8080/ws',
        permanentCode: permanent,
        temporaryCode: '739104',
        startedAtMs: 1700000000000,
      ),
      writeClipboard: (text) async => copied.add(text),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await tester.tap(find.text('本机被控'));
    await tester.pump();
    await tester.pump();

    expect(find.textContaining('运行中'), findsWidgets);
    expect(find.textContaining('测试工作站（MZ-WIN-TEST）'), findsOneWidget);
    expect(find.text('ws://10.0.0.110:8080/ws'), findsOneWidget);
    // 卡片只显示脱敏预览，完整连接码需点击后在弹窗中显示。
    expect(find.text(permanent), findsNothing);
    expect(find.text('739104'), findsNothing);

    await tester.tap(find.text('永久连接'));
    await tester.pumpAndSettle();
    expect(find.text('永久连接码'), findsWidgets);
    expect(find.textContaining(permanent.substring(0, 30)), findsOneWidget);
    await tester.tap(find.text('复制连接码'));
    await tester.pump();
    expect(copied, [permanent]);
    expect(find.text('已复制'), findsOneWidget);
    await tester.tap(find.text('关闭'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('临时连接'));
    await tester.pumpAndSettle();
    expect(find.text('临时连接码'), findsWidgets);
    expect(find.text('739104'), findsOneWidget);
    await tester.tap(find.text('复制连接码'));
    await tester.pump();
    expect(copied, [permanent, '739104']);
    await tester.tap(find.text('关闭'));
    await tester.pumpAndSettle();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('本机被控页未检测到被控端时可弹窗查看启动方式', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final state = AppState(readHostState: () async => null);
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await tester.tap(find.text('本机被控'));
    await tester.pump();
    await tester.pump();

    expect(find.text('未运行'), findsOneWidget);
    await tester.tap(find.text('永久连接'));
    await tester.pumpAndSettle();
    expect(find.text('被控端尚未运行'), findsOneWidget);
    expect(find.text('复制连接码'), findsNothing);
    expect(find.text('刷新状态'), findsNWidgets(2));
    await tester.tap(find.text('关闭'));
    await tester.pumpAndSettle();
  });

  testWidgets('IP + 连接码校验错误提示，合法输入进入会话并打开诊断与历史记录', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const MzDesktopApp());
    await tester.pumpAndSettle();

    await _fillAndConnect(tester, '10.0.0.110', '123');
    expect(find.textContaining('连接码应为 6 位数字'), findsWidgets);
    expect(find.text('连接一台电脑'), findsOneWidget);

    await _fillAndConnect(tester, '10.0.0.110', '654321');
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('P2P 直连'), findsOneWidget);
    expect(find.text('10.0.0.110'), findsWidgets);

    // 打开会话诊断面板。
    await tester.tap(find.text('诊断'));
    await tester.pump();
    expect(find.text('连接诊断'), findsOneWidget);
    expect(find.text('排查建议'), findsOneWidget);
    expect(find.text('DTLS-SRTP 已启用'), findsOneWidget);
    expect(find.textContaining('H.264'), findsWidgets);

    // 关闭面板并断开，历史记录新增“刚刚”会话，最近连接记录 IP/域名。
    await tester.tap(find.byIcon(Icons.close));
    await tester.pump();
    expect(find.text('连接诊断'), findsNothing);
    await tester.tap(find.text('断开').first);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('连接一台电脑'), findsOneWidget);
    expect(find.textContaining('10.0.0.110'), findsWidgets);

    await tester.tap(find.text('历史记录'));
    await tester.pumpAndSettle();
    expect(find.textContaining('刚刚'), findsOneWidget);
  });

  testWidgets('连接页可打开连接诊断弹窗', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const MzDesktopApp());
    await tester.pumpAndSettle();
    await tester.tap(find.text('查看连接诊断'));
    await tester.pumpAndSettle();
    expect(find.text('连接诊断'), findsOneWidget);
    expect(find.text('NAT 类型'), findsOneWidget);
    expect(find.text('192.168.1.20:51822'), findsOneWidget);
    await tester.tap(find.byIcon(Icons.close));
    await tester.pumpAndSettle();
    expect(find.text('连接诊断'), findsNothing);
  });

  testWidgets('远程会话支持多显示器切换、全屏与分辨率适配', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const MzDesktopApp());
    await tester.pumpAndSettle();
    await _fillAndConnect(tester, '10.0.0.110', '654321');
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('P2P 直连'), findsOneWidget);

    // 默认显示器 1（1920×1080，适应窗口）。
    expect(find.text('显示器 1 · 主显示器'), findsOneWidget);
    expect(find.text('1920×1080 · 60 fps'), findsOneWidget);
    expect(find.text('显示器 1 · 主显示器 · 1920×1080 · 适应窗口'), findsOneWidget);

    // 切换到扩展显示器（2560×1440），诊断分辨率同步更新。
    await tester.tap(find.text('显示器 1 · 主显示器'));
    await tester.pump();
    expect(find.text('显示器 2 · 扩展显示器'), findsOneWidget);
    expect(find.text('2560×1440 · 60 fps'), findsOneWidget);
    expect(find.text('显示器 2 · 扩展显示器 · 2560×1440 · 适应窗口'), findsOneWidget);
    expect(find.textContaining('已切换到 显示器 2 · 扩展显示器'), findsOneWidget);

    // 分辨率适配：适应窗口 ↔ 铺满窗口。
    await tester.tap(find.text('适配'));
    await tester.pump();
    expect(find.text('分辨率适配：铺满窗口（2560×1440）'), findsOneWidget);
    expect(find.text('显示器 2 · 扩展显示器 · 2560×1440 · 铺满窗口'), findsOneWidget);
    await tester.tap(find.text('适配'));
    await tester.pump();
    expect(find.text('分辨率适配：适应窗口（2560×1440）'), findsOneWidget);

    // 全屏切换：隐藏顶部状态条，工具栏显示退出全屏。
    expect(find.text('10.0.0.110'), findsWidgets);
    await tester.tap(find.text('全屏'));
    await tester.pump();
    expect(find.text('退出全屏'), findsOneWidget);
    expect(find.text('10.0.0.110'), findsNothing);
    expect(find.textContaining('已进入全屏模式'), findsOneWidget);
    await tester.tap(find.text('退出全屏'));
    await tester.pump();
    expect(find.text('全屏'), findsOneWidget);
    expect(find.text('10.0.0.110'), findsWidgets);

    await tester.tap(find.text('断开').first);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('连接一台电脑'), findsOneWidget);
  });

  testWidgets('域名直连：A/AAAA 解析、首次指纹确认、TOFU 命中与连接', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _fillAndConnect(
      tester,
      'wss://desktop.example.test:8443/ws',
      '482916',
    );
    await tester.pumpAndSettle();

    // 解析结果与首次确认弹窗。
    expect(find.textContaining('A 10.0.0.110'), findsOneWidget);
    expect(find.textContaining('AAAA 2001:db8::10'), findsOneWidget);
    expect(find.text('确认主机证书指纹'), findsOneWidget);
    expect(find.textContaining('desktop.example.test:8443'), findsWidgets);
    expect(find.text('fcdaca0a 6335345e bbf4ed0b 10a33508'), findsOneWidget);
    expect(find.text('正在建立安全连接'), findsNothing);
    expect(
      state.directTrusted.containsKey('desktop.example.test:8443'),
      isFalse,
    );

    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    expect(state.directTrusted['desktop.example.test:8443'], _demoFingerprint);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('P2P 直连'), findsOneWidget);
    expect(find.text('desktop.example.test'), findsWidgets);

    await tester.tap(find.text('断开').first);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('连接一台电脑'), findsOneWidget);

    // 再次连接同一主机：TOFU 命中，不再弹确认框，直接进入握手。
    await _fillAndConnect(
      tester,
      'wss://desktop.example.test:8443/ws',
      '482916',
    );
    await tester.pump();
    await tester.pump();
    expect(find.text('确认主机证书指纹'), findsNothing);
    expect(find.textContaining('证书指纹已信任（TOFU 命中）'), findsOneWidget);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('P2P 直连'), findsOneWidget);

    await tester.tap(find.text('断开').first);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('证书指纹变化时拒绝直连并支持清除信任记录', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
    );
    state.directTrusted['desktop.example.test:8443'] = 'a' * 64;
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _fillAndConnect(
      tester,
      'wss://desktop.example.test:8443/ws',
      '482916',
    );
    await tester.pumpAndSettle();

    expect(find.text('证书指纹已变化，已拒绝连接'), findsOneWidget);
    expect(find.text('已保存期望指纹'), findsOneWidget);
    expect(find.text('当前实际指纹'), findsOneWidget);
    expect(find.text('aaaaaaaa aaaaaaaa aaaaaaaa aaaaaaaa'), findsNWidgets(2));
    expect(find.text('fcdaca0a 6335345e bbf4ed0b 10a33508'), findsOneWidget);
    expect(find.text('信任并连接'), findsNothing);
    expect(find.text('正在建立安全连接'), findsNothing);

    await tester.tap(find.text('清除信任记录'));
    await tester.pump();
    expect(find.text('证书指纹已变化，已拒绝连接'), findsNothing);
    expect(
      state.directTrusted.containsKey('desktop.example.test:8443'),
      isFalse,
    );

    // 清除信任后重试 → 回到首次确认弹窗，可取消。
    await tester.tap(find.widgetWithText(MzButton, '连接电脑'));
    await tester.pumpAndSettle();
    expect(find.text('确认主机证书指纹'), findsOneWidget);
    await tester.tap(find.text('取消'));
    await tester.pumpAndSettle();
    expect(find.text('确认主机证书指纹'), findsNothing);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('TOFU 信任记录持久化：重启后命中已信任主机，清除后移除记录', (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final tempDir = Directory.systemTemp.createTempSync('mz-trust-widget-');
    addTearDown(() {
      if (tempDir.existsSync()) tempDir.deleteSync(recursive: true);
    });
    final storePath =
        '${tempDir.path}${Platform.pathSeparator}direct-trust.json';

    // 第一次运行：首次见到主机指纹 → 确认并写入本地信任文件。
    final firstState = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      trustStore: FileDirectTrustStore(storePath),
    );
    addTearDown(firstState.dispose);
    await tester.pumpWidget(MzDesktopApp(state: firstState));
    await tester.pumpAndSettle();
    await _fillAndConnect(
      tester,
      'wss://desktop.example.test:8443/ws',
      '482916',
    );
    await tester.pumpAndSettle();
    expect(find.text('确认主机证书指纹'), findsOneWidget);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('P2P 直连'), findsOneWidget);
    expect(
      FileDirectTrustStore(storePath).load()['desktop.example.test:8443'],
      _demoFingerprint,
    );

    // 模拟应用重启：新的 AppState 从同一信任文件加载，无需再次确认。
    final secondState = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      trustStore: FileDirectTrustStore(storePath),
    );
    addTearDown(secondState.dispose);
    expect(
      secondState.directTrusted['desktop.example.test:8443'],
      _demoFingerprint,
    );
    await tester.pumpWidget(MzDesktopApp(key: UniqueKey(), state: secondState));
    await tester.pumpAndSettle();
    await _fillAndConnect(
      tester,
      'wss://desktop.example.test:8443/ws',
      '482916',
    );
    await tester.pump();
    await tester.pump();
    expect(find.text('确认主机证书指纹'), findsNothing);
    expect(find.textContaining('证书指纹已信任（TOFU 命中）'), findsOneWidget);
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('P2P 直连'), findsOneWidget);

    // 证书指纹变化：拒绝连接，清除后信任文件同步移除该主机。
    final thirdState = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: (_) async => 'b' * 64,
      trustStore: FileDirectTrustStore(storePath),
    );
    addTearDown(thirdState.dispose);
    await tester.pumpWidget(MzDesktopApp(key: UniqueKey(), state: thirdState));
    await tester.pumpAndSettle();
    await _fillAndConnect(
      tester,
      'wss://desktop.example.test:8443/ws',
      '482916',
    );
    await tester.pumpAndSettle();
    expect(find.text('证书指纹已变化，已拒绝连接'), findsOneWidget);
    await tester.tap(find.text('清除信任记录'));
    await tester.pump();
    expect(thirdState.directTrusted, isEmpty);
    expect(FileDirectTrustStore(storePath).load(), isEmpty);
    await tester.pump(const Duration(seconds: 3));
  });
}
