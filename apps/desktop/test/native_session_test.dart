import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart'
    show Image, LinearProgressIndicator, RawImage, TextField, Texture;
import 'package:mz_desktop/main.dart';
import 'package:mz_desktop/state/app_state.dart';
import 'package:mz_desktop/state/direct_endpoint.dart';
import 'package:mz_desktop/state/native_bridge.dart';
import 'package:mz_desktop/state/native_file_picker.dart';
import 'package:mz_desktop/state/native_texture.dart';
import 'package:mz_desktop/widgets/common.dart';
import 'package:mz_desktop/widgets/native_remote_view.dart';

const _demoFingerprint =
    'fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229';

// 1x1 透明 PNG，用于验证真实 FFI 帧在 Flutter 侧解码显示。
const _tinyPngBase64 =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/lKq6WQAAAABJRU5ErkJggg==';

Future<List<InternetAddress>> _fakeLookup(String host) async => [
  InternetAddress('10.0.0.110'),
  InternetAddress('2001:db8::10'),
];

Future<String> _fakeProbe(DirectEndpoint endpoint) async => _demoFingerprint;

class _FakeFilePicker implements NativeFilePicker {
  String? result;
  bool missingPlugin = false;
  int calls = 0;

  @override
  Future<String?> pickFile({String title = '选择文件'}) async {
    calls++;
    if (missingPlugin) {
      throw MissingPluginException();
    }
    return result;
  }
}

class _FakeNativeTextureBridge implements NativeTextureBridge {
  int? nextId = 42;
  final List<String> registeredSessions = [];
  final List<int> markedTextures = [];
  final List<int> unregisteredTextures = [];

  @override
  Future<int?> register(String sessionId) async {
    registeredSessions.add(sessionId);
    return nextId;
  }

  @override
  Future<void> markFrame(int textureId) async {
    markedTextures.add(textureId);
  }

  @override
  Future<void> unregister(int textureId) async {
    unregisteredTextures.add(textureId);
  }
}

class _FakeNativeTransport implements NativeSessionTransport {
  StreamController<FfiSessionEvent> _controller =
      StreamController<FfiSessionEvent>.broadcast();
  FfiConnectRequest? lastRequest;
  int connectCount = 0;
  FfiFrame? latestFrame;
  int readLatestFrameCount = 0;
  final List<FfiInputEvent> inputs = [];
  final List<String> clipboards = [];
  final List<String> closedSessions = [];
  final List<String> filePaths = [];
  final List<String> cancelledFileIds = [];
  final List<bool> pausedFileValues = [];
  String? openedTerminalSessionId;
  final List<int> terminalInputs = [];
  String? closedTerminalSessionId;
  bool? localCursorEnabled;
  bool? audioMuted;
  int? audioVolume;
  String? fileError;
  FfiFileSendResult? fileResult;
  Completer<void>? fileGate;

  @override
  Future<FfiFileSendResult> sendFile(
    String sessionId,
    String path, {
    String? fileId,
  }) async {
    filePaths.add(path);
    final gate = fileGate;
    if (gate != null) {
      await gate.future;
    }
    final error = fileError;
    if (error != null) {
      throw error;
    }
    final result = fileResult;
    if (result != null) {
      return result;
    }
    final name = path.replaceAll('\\', '/').split('/').last;
    return FfiFileSendResult(
      fileId: fileId ?? 'ffi-file',
      name: name,
      size: 4096,
      sha256: 'b' * 64,
      resumedFrom: 0,
      chunksSent: 2,
    );
  }

  @override
  void cancelFileTransfer(String sessionId, String fileId) {
    cancelledFileIds.add(fileId);
  }

  @override
  void setFileTransferPaused(String sessionId, String fileId, bool paused) {
    pausedFileValues.add(paused);
  }

  @override
  void openTerminal(String sessionId, {int cols = 80, int rows = 24}) {
    openedTerminalSessionId = sessionId;
  }

  @override
  void sendTerminalInput(String sessionId, List<int> data) {
    terminalInputs.addAll(data);
  }

  @override
  void resizeTerminal(
    String sessionId, {
    required int cols,
    required int rows,
  }) {}

  @override
  void closeTerminal(String sessionId) {
    closedTerminalSessionId = sessionId;
  }

  @override
  void setLocalCursor(String sessionId, bool enabled) {
    localCursorEnabled = enabled;
  }

  @override
  void setAudioMuted(String sessionId, bool muted) {
    audioMuted = muted;
  }

  @override
  void setAudioVolume(String sessionId, int volume) {
    audioVolume = volume;
  }

  @override
  FfiAppInfo appInfo() => const FfiAppInfo(
    name: '猫爪远程 Rust FFI',
    version: '0.1.0',
    protocolVersion: '0.1',
    platform: 'windows',
    capabilities: ['event-stream', 'input'],
  );

  @override
  Stream<FfiSessionEvent> connect(FfiConnectRequest request) {
    lastRequest = request;
    connectCount++;
    _controller = StreamController<FfiSessionEvent>.broadcast();
    return _controller.stream;
  }

  @override
  FfiFrame? readLatestFrame(String sessionId) {
    readLatestFrameCount++;
    return latestFrame;
  }

  @override
  void sendInput(String sessionId, FfiInputEvent input) {
    inputs.add(input);
  }

  @override
  void sendClipboard(String sessionId, String text) {
    clipboards.add(text);
  }

  @override
  void closeSession(String sessionId) {
    closedSessions.add(sessionId);
  }

  void emit(FfiSessionEvent event) {
    if (!_controller.isClosed) {
      _controller.add(event);
    }
  }

  Future<void> dispose() async {
    if (!_controller.isClosed) {
      await _controller.close();
    }
  }
}

FfiSessionEvent _event(
  String kind, {
  String sessionId = 'native-1',
  int step = 0,
  String label = '',
  String clipboard = '',
  String fileId = '',
  int fileSentBytes = 0,
  int fileTotalBytes = 0,
  int fileChunksSent = 0,
  List<int> terminalData = const [],
  String terminalBackend = '',
  String terminalError = '',
  int? terminalExitCode,
  int terminalCols = 0,
  int terminalRows = 0,
  double cursorX = 0.5,
  double cursorY = 0.5,
  bool cursorVisible = true,
  int cursorShapeWidth = 0,
  int cursorShapeHeight = 0,
  int cursorHotX = 0,
  int cursorHotY = 0,
  List<int> cursorRgba = const [],
  String peerName = '',
  String sasCode = '',
  bool peerTrusted = false,
  bool video = false,
  bool audio = false,
  int rttMs = 0,
  int bitrateKbps = 0,
  int fps = 0,
  double lossPercent = 0,
  int frames = 0,
  int frameSeq = 0,
  int frameWidth = 0,
  int frameHeight = 0,
  int frameBytes = 0,
  String frameFormat = '',
  String path = 'P2P 直连',
}) {
  return FfiSessionEvent(
    kind: kind,
    sessionId: sessionId,
    step: step,
    label: label,
    clipboard: clipboard,
    fileId: fileId,
    fileSentBytes: fileSentBytes,
    fileTotalBytes: fileTotalBytes,
    fileChunksSent: fileChunksSent,
    terminalData: Uint8List.fromList(terminalData),
    terminalBackend: terminalBackend,
    terminalError: terminalError,
    terminalExitCode: terminalExitCode,
    terminalCols: terminalCols,
    terminalRows: terminalRows,
    cursorX: cursorX,
    cursorY: cursorY,
    cursorVisible: cursorVisible,
    cursorShapeWidth: cursorShapeWidth,
    cursorShapeHeight: cursorShapeHeight,
    cursorHotX: cursorHotX,
    cursorHotY: cursorHotY,
    cursorRgba: Uint8List.fromList(cursorRgba),
    peerName: peerName,
    deviceId: 'MZ-FFI-1',
    sasCode: sasCode,
    peerTrusted: peerTrusted,
    video: video,
    audio: audio,
    rttMs: rttMs,
    bitrateKbps: bitrateKbps,
    fps: fps,
    lossPercent: lossPercent,
    frames: frames,
    frameSeq: frameSeq,
    frameWidth: frameWidth,
    frameHeight: frameHeight,
    frameBytes: frameBytes,
    frameFormat: frameFormat,
    encrypted: true,
    path: path,
  );
}

Future<void> _openDirectConfirm(WidgetTester tester, AppState state) async {
  await tester.pump();
  final fields = find.byType(TextField);
  expect(fields, findsNWidgets(2));
  await tester.enterText(fields.at(0), 'wss://desktop.example.test:8443/ws');
  await tester.enterText(fields.at(1), '482916');
  await tester.tap(find.widgetWithText(MzButton, '连接电脑'));
  await tester.pumpAndSettle();
  expect(find.text('确认主机证书指纹'), findsOneWidget);
}

void main() {
  testWidgets('真实 FFI 直连会话：事件、画面帧、统计、鼠标/键盘输入与断开', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();

    expect(transport.connectCount, 1);
    final request = transport.lastRequest!;
    expect(request.wsUrl, 'wss://desktop.example.test:8443/ws');
    expect(request.deviceId, '');
    expect(request.password, '482916');
    expect(request.tlsFingerprint, _demoFingerprint);
    expect(request.enableVideo, isTrue);
    expect(request.enableAudio, isFalse);
    expect(find.text('正在建立安全连接'), findsOneWidget);

    transport.emit(
      _event(
        'connected',
        peerName: 'FFI 测试主机',
        sasCode: '654321',
        label: '已连接',
      ),
    );
    await tester.pump();
    expect(find.text('P2P 直连'), findsOneWidget);
    expect(find.text('desktop.example.test · 10.0.0.110'), findsOneWidget);
    expect(find.textContaining('已连接，等待首帧'), findsOneWidget);
    expect(state.nativeSessionActive, isTrue);
    expect(state.nativeSasCode, '654321');

    final png = base64Decode(_tinyPngBase64);
    transport.latestFrame = FfiFrame(
      handle: 1,
      seq: 1,
      width: 640,
      height: 360,
      format: 'jpeg',
      bytes: Uint8List.fromList(png),
      encodedBytes: png.length,
    );
    transport.emit(
      _event(
        'frame',
        frameSeq: 1,
        frameWidth: 640,
        frameHeight: 360,
        frameBytes: png.length,
        frameFormat: 'jpeg',
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(state.nativeFrameSeq, 1);
    expect(state.nativeFrameBytes, isNotNull);
    expect(state.diagnostics.resolution, '640×360');
    expect(
      find.textContaining('Rust FFI · JPEG #1 · 640×360 · 适应窗口'),
      findsOneWidget,
    );
    expect(find.byType(Image), findsWidgets);

    transport.emit(
      _event(
        'stats',
        rttMs: 18,
        bitrateKbps: 3200,
        fps: 8,
        lossPercent: 0.1,
        frames: 1,
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(find.text('18 ms'), findsOneWidget);
    expect(find.text('640×360 · 8 fps'), findsOneWidget);
    expect(state.diagnostics.codec, 'JPEG 回退 (DataChannel)');
    expect(state.diagnostics.bitrateKbps, 3200);

    // T4.4：鼠标移动/左键点击与键盘 A/Escape 经 FFI 发送。
    final center = tester.getCenter(find.byType(NativeRemoteView));
    await tester.tapAt(center);
    await tester.pump();
    expect(transport.inputs.any((event) => event.kind == 'mouse_move'), isTrue);
    final buttonEvents = transport.inputs
        .where((event) => event.kind == 'mouse_button' && event.button == 1)
        .toList();
    expect(buttonEvents.length, 2);
    expect(buttonEvents[0].down, isTrue);
    expect(buttonEvents[1].down, isFalse);

    await tester.sendKeyDownEvent(LogicalKeyboardKey.keyA);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.keyA);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.escape);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.escape);
    await tester.pump();
    final keyEvents = transport.inputs
        .where((event) => event.kind == 'key')
        .toList();
    expect(keyEvents.length, 4);
    expect(keyEvents[0].keysym, 0x0061);
    expect(keyEvents[0].down, isTrue);
    expect(keyEvents[1].down, isFalse);
    expect(keyEvents[2].keysym, 0xff1b);
    expect(keyEvents[3].down, isFalse);

    state.sendNativeWheel(0, 1);
    state.sendNativeMouseButton(3, true);
    await tester.pump();
    expect(
      transport.inputs.any((event) => event.kind == 'wheel' && event.dy == 1),
      isTrue,
    );
    expect(
      transport.inputs.any(
        (event) =>
            event.kind == 'mouse_button' && event.button == 3 && event.down,
      ),
      isTrue,
    );

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    expect(transport.closedSessions, contains('native-1'));
    expect(find.text('连接一台电脑'), findsOneWidget);
    expect(state.nativeSessionActive, isFalse);
    expect(state.nativeFrameBytes, isNull);
  });

  testWidgets('H.264 软件解码 RGBA 帧显示并更新诊断', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(
      _event('connected', peerName: 'H.264 主机', sasCode: '112233', video: true),
    );
    await tester.pump();
    expect(find.text('P2P 直连'), findsOneWidget);

    // 2x2 红色 RGBA 帧（由 Rust OpenH264 解码后经 FFI 返回）。
    final rgba = Uint8List.fromList([
      255, 0, 0, 255, 255, 0, 0, 255, //
      255, 0, 0, 255, 255, 0, 0, 255, //
    ]);
    transport.latestFrame = FfiFrame(
      handle: 2,
      seq: 2,
      width: 2,
      height: 2,
      format: 'rgba',
      bytes: rgba,
      encodedBytes: rgba.length,
    );
    transport.emit(
      _event(
        'frame',
        frameSeq: 2,
        frameWidth: 2,
        frameHeight: 2,
        frameFormat: 'rgba',
        frameBytes: rgba.length,
        video: true,
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(state.nativeFrameFormat, 'rgba');
    expect(state.diagnostics.codec, 'H.264 (FFI 软件解码)');
    expect(state.diagnostics.resolution, '2×2');
    expect(
      find.textContaining('Rust FFI · RGBA #2 · 2×2 · 适应窗口'),
      findsOneWidget,
    );
    await tester.runAsync(() async {
      await Future<void>.delayed(const Duration(milliseconds: 80));
    });
    await tester.pump();
    expect(find.byType(RawImage), findsOneWidget);

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('连接一台电脑'), findsOneWidget);
  });

  testWidgets('平台纹理模式：RGBA 帧改用 Texture 显示并停止 Dart 字节拷贝', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final textureBridge = _FakeNativeTextureBridge();
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
      textureBridge: textureBridge,
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(
      _event('connected', peerName: 'H.264 主机', sasCode: '112233', video: true),
    );
    await tester.pump();

    final rgba = Uint8List.fromList([
      0, 255, 0, 255, 0, 255, 0, 255, //
      0, 255, 0, 255, 0, 255, 0, 255, //
    ]);
    transport.latestFrame = FfiFrame(
      handle: 1,
      seq: 1,
      width: 2,
      height: 2,
      format: 'rgba',
      bytes: rgba,
      encodedBytes: rgba.length,
    );
    transport.emit(
      _event(
        'frame',
        frameSeq: 1,
        frameWidth: 2,
        frameHeight: 2,
        frameFormat: 'rgba',
        frameBytes: rgba.length,
        video: true,
      ),
    );
    await tester.pump();
    await tester.pump();
    await tester.pump();

    // 首帧触发平台纹理注册；成功后改用 Texture 并释放 Dart 侧帧字节。
    expect(textureBridge.registeredSessions, ['native-1']);
    expect(state.nativeTextureId, 42);
    expect(state.nativeFrameBytes, isNull);
    expect(state.diagnostics.codec, 'H.264 (FFI 平台纹理)');
    expect(textureBridge.markedTextures, contains(42));
    expect(find.byType(Texture), findsOneWidget);
    expect(tester.widget<Texture>(find.byType(Texture)).textureId, 42);
    expect(
      find.textContaining('Rust FFI · RGBA 纹理 #1 · 2×2 · 适应窗口'),
      findsOneWidget,
    );

    // 后续 RGBA 帧仅更新元数据并通知原生侧，不再经 FFI 读取像素字节。
    final readsBefore = transport.readLatestFrameCount;
    transport.latestFrame = null;
    transport.emit(
      _event(
        'frame',
        frameSeq: 2,
        frameWidth: 2,
        frameHeight: 2,
        frameFormat: 'rgba',
        video: true,
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(transport.readLatestFrameCount, readsBefore);
    expect(textureBridge.markedTextures.where((id) => id == 42).length, 2);
    expect(state.nativeFrameSeq, 2);
    expect(
      find.textContaining('Rust FFI · RGBA 纹理 #2 · 2×2 · 适应窗口'),
      findsOneWidget,
    );

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    expect(state.nativeTextureId, isNull);
    expect(textureBridge.unregisteredTextures, [42]);
    expect(find.text('连接一台电脑'), findsOneWidget);
  });

  testWidgets('原生平台纹理不可用时回退 RGBA 软件显示', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final textureBridge = _FakeNativeTextureBridge()..nextId = null;
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
      textureBridge: textureBridge,
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: 'H.264 主机', video: true));
    await tester.pump();
    final rgba = Uint8List.fromList([255, 0, 0, 255, 255, 0, 0, 255]);
    transport.latestFrame = FfiFrame(
      handle: 3,
      seq: 3,
      width: 2,
      height: 1,
      format: 'rgba',
      bytes: rgba,
      encodedBytes: rgba.length,
    );
    transport.emit(
      _event(
        'frame',
        frameSeq: 3,
        frameWidth: 2,
        frameHeight: 1,
        frameFormat: 'rgba',
        frameBytes: rgba.length,
        video: true,
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(textureBridge.registeredSessions, ['native-1']);
    expect(state.nativeTextureId, isNull);
    expect(state.diagnostics.codec, 'H.264 (FFI 软件解码)');
    expect(find.byType(Texture), findsNothing);
    await tester.runAsync(() async {
      await Future<void>.delayed(const Duration(milliseconds: 80));
    });
    await tester.pump();
    expect(find.byType(RawImage), findsOneWidget);
    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('真实 FFI 连接错误与异常断开返回连接页并提示', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('error', label: '用户名或密码错误'));
    transport.emit(_event('closed', label: '连接失败'));
    await tester.pump();
    expect(find.text('正在建立安全连接'), findsNothing);
    expect(find.text('连接一台电脑'), findsOneWidget);
    expect(find.text('用户名或密码错误'), findsOneWidget);
    expect(state.connectError, '用户名或密码错误');
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('关闭自动重连时异常断开记录历史并回到连接页', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    state.autoReconnect = false;
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(
      _event('connected', peerName: 'FFI 测试主机', sasCode: '654321'),
    );
    await tester.pump();
    expect(find.text('P2P 直连'), findsOneWidget);
    transport.emit(_event('closed', label: 'connection_lost'));
    await tester.pump();
    expect(find.text('连接一台电脑'), findsOneWidget);
    expect(state.history.first.id, 'desktop.example.test');
    expect(state.history.first.status, '已结束');
    expect(find.textContaining('会话已断开：connection_lost'), findsOneWidget);
    await tester.pump(const Duration(seconds: 3));
  });

  test('IP/域名 + 连接码校验', () {
    expect(AppState.validateConnectCode(''), contains('请输入连接码'));
    expect(AppState.validateConnectCode('12345'), contains('6 位数字'));
    expect(AppState.validateConnectCode('12ab56'), contains('6 位数字'));
    expect(AppState.validateConnectCode('123456'), isNull);
    expect(AppState.validateConnectCode(' 654321 '), isNull);
    final permanent = 'MZP1.${'A' * 100}';
    expect(AppState.validateConnectCode(permanent), isNull);
    expect(AppState.validateConnectCode(' $permanent '), isNull);
    expect(AppState.validateConnectCode('MZP1.short'), contains('永久连接码格式无效'));
    expect(
      AppState.validateConnectCode('MZP1.${'A' * 600}'),
      contains('永久连接码格式无效'),
    );
  });

  testWidgets('IP + 连接码：通过局域网 ws 地址启动真实 FFI 会话与平台纹理', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final textureBridge = _FakeNativeTextureBridge();
    final state = AppState(
      nativeBridge: NativeBridge(transport),
      textureBridge: textureBridge,
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    final fields = find.byType(TextField);
    expect(fields, findsNWidgets(2));
    await tester.enterText(fields.at(0), '127.0.0.1:8080');
    await tester.enterText(fields.at(1), '123456');
    await tester.tap(find.widgetWithText(MzButton, '连接电脑'));
    await tester.pump();
    await tester.pump();

    expect(transport.connectCount, 1);
    final request = transport.lastRequest!;
    expect(request.wsUrl, 'ws://127.0.0.1:8080/ws');
    expect(request.deviceId, '');
    expect(request.password, '123456');
    expect(request.enableVideo, isTrue);
    expect(request.enableAudio, isFalse);
    expect(request.tlsFingerprint, isNull);
    expect(state.connecting, isTrue);
    expect(state.deviceCode, '127.0.0.1');

    transport.emit(_event('connecting', step: 1, label: '正在连接被控端'));
    await tester.pump();
    expect(state.connectingStep, 1);

    transport.emit(
      _event(
        'connected',
        peerName: 'Linux 工作站',
        sasCode: '445566',
        video: true,
      ),
    );
    await tester.pump();
    expect(find.text('P2P 直连'), findsOneWidget);
    expect(state.diagnostics.ipFamily, 'IPv4');
    expect(state.diagnostics.remoteCandidate, '127.0.0.1');
    expect(state.diagnostics.path, 'P2P 直连');

    final rgba = Uint8List.fromList([
      0, 0, 255, 255, 0, 0, 255, 255, //
      0, 0, 255, 255, 0, 0, 255, 255, //
    ]);
    transport.latestFrame = FfiFrame(
      handle: 5,
      seq: 5,
      width: 2,
      height: 2,
      format: 'rgba',
      bytes: rgba,
      encodedBytes: rgba.length,
    );
    transport.emit(
      _event(
        'frame',
        frameSeq: 5,
        frameWidth: 2,
        frameHeight: 2,
        frameFormat: 'rgba',
        frameBytes: rgba.length,
        video: true,
      ),
    );
    await tester.pump();
    await tester.pump();
    await tester.pump();
    expect(textureBridge.registeredSessions, ['native-1']);
    expect(state.nativeTextureId, 42);
    expect(state.nativeFrameBytes, isNull);
    expect(find.byType(Texture), findsOneWidget);

    // 每秒统计不得覆盖平台纹理 codec 标记。
    transport.emit(
      _event('stats', rttMs: 18, bitrateKbps: 1200, fps: 10, video: true),
    );
    await tester.pump();
    await tester.pump();
    expect(state.diagnostics.codec, 'H.264 (FFI 平台纹理)');
    expect(state.diagnostics.rttMs, 18);
    expect(state.diagnostics.bitrateKbps, 1200);

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('连接一台电脑'), findsOneWidget);
    expect(textureBridge.unregisteredTextures, [42]);
    expect(state.history.first.id, '127.0.0.1');
  });

  testWidgets('非法地址被拒绝且不启动 FFI 会话', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(nativeBridge: NativeBridge(transport));
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    final fields = find.byType(TextField);
    await tester.enterText(fields.at(0), 'http://127.0.0.1:8080/ws');
    await tester.enterText(fields.at(1), '123456');
    await tester.tap(find.widgetWithText(MzButton, '连接电脑'));
    await tester.pump();
    expect(state.connectError, contains('ws://'));
    expect(transport.connectCount, 0);
    expect(find.textContaining('ws://'), findsWidgets);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('设置页展示直连网关说明，不再提供旧信令服务器地址输入', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final state = AppState();
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await tester.tap(find.text('设置'));
    await tester.pumpAndSettle();
    expect(find.byType(TextField), findsNothing);
    expect(find.textContaining('ws://<IP>:8080/ws'), findsOneWidget);
    expect(find.textContaining('设备码模式'), findsNothing);
  });

  test('远端音频静音开关在本地即时切换', () {
    final state = AppState();
    addTearDown(state.dispose);
    expect(state.audioMuted, isFalse);
    state.toggleAudioMuted();
    expect(state.audioMuted, isTrue);
    state.toggleAudioMuted();
    expect(state.audioMuted, isFalse);
    state.setAudioVolume(35);
    expect(state.audioVolume, 35);
    state.setAudioVolume(150);
    expect(state.audioVolume, 100);
  });

  test('键盘映射支持扩展功能键、小键盘、锁定键与 Unicode 字符', () {
    int? sym(LogicalKeyboardKey key, {String? character}) =>
        keysymForKeyboardEvent(
          KeyDownEvent(
            timeStamp: Duration.zero,
            physicalKey: PhysicalKeyboardKey.keyA,
            logicalKey: key,
            character: character,
          ),
        );
    expect(sym(LogicalKeyboardKey.capsLock), 0xffe5);
    expect(sym(LogicalKeyboardKey.numLock), 0xff7f);
    expect(sym(LogicalKeyboardKey.scrollLock), 0xff14);
    expect(sym(LogicalKeyboardKey.printScreen), 0xff61);
    expect(sym(LogicalKeyboardKey.pause), 0xff13);
    expect(sym(LogicalKeyboardKey.contextMenu), 0xff67);
    expect(sym(LogicalKeyboardKey.numpad0), 0xffb0);
    expect(sym(LogicalKeyboardKey.numpad9), 0xffb9);
    expect(sym(LogicalKeyboardKey.numpadAdd), 0xffab);
    expect(sym(LogicalKeyboardKey.numpadDecimal), 0xffae);
    expect(sym(LogicalKeyboardKey.f13), 0xffca);
    expect(sym(LogicalKeyboardKey.f24), 0xffd5);
    expect(sym(LogicalKeyboardKey.keyA, character: 'A'), 0x61);
    expect(sym(LogicalKeyboardKey.keyA, character: 'a'), 0x61);
    expect(sym(LogicalKeyboardKey.keyQ, character: '你'), 0x01000000 + 0x4F60);
    expect(sym(LogicalKeyboardKey.keyQ, character: '😀'), 0x01000000 + 0x1F600);
  });

  testWidgets('相对指针模式：工具栏切换并按位移增量转发鼠标', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: 'H.264 主机', video: true));
    await tester.pump();

    expect(state.relativePointer, isFalse);
    await tester.tap(find.text('相对指针'));
    await tester.pump();
    expect(state.relativePointer, isTrue);
    expect(state.cursorX, 0.5);
    expect(state.cursorY, 0.5);
    expect(transport.inputs.last.kind, 'mouse_move');
    expect(transport.inputs.last.x, 0.5);
    expect(transport.inputs.last.y, 0.5);
    expect(find.text('绝对指针'), findsOneWidget);

    state.sendNativePointerMoveRelative(0.1, -0.2);
    expect(transport.inputs.last.kind, 'mouse_move');
    expect(transport.inputs.last.x, closeTo(0.6, 1e-9));
    expect(transport.inputs.last.y, closeTo(0.3, 1e-9));

    state.sendNativePointerMoveRelative(5.0, 5.0);
    expect(transport.inputs.last.x, 1.0);
    expect(transport.inputs.last.y, 1.0);

    await tester.tap(find.text('绝对指针'));
    await tester.pump();
    expect(state.relativePointer, isFalse);
    expect(find.text('相对指针'), findsOneWidget);

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('会话工具栏可打开快捷键说明弹窗', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: 'H.264 主机', video: true));
    await tester.pump();

    await tester.tap(find.text('快捷键'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.text('快捷键说明'), findsOneWidget);
    expect(find.textContaining('Ctrl+Alt+Del'), findsWidgets);
    expect(find.textContaining('CapsLock'), findsWidgets);
    expect(find.textContaining('F1–F24'), findsWidgets);
    await tester.tap(find.text('关闭'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.text('快捷键说明'), findsNothing);

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('文件传输面板：发送文件完成并展示记录', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: 'H.264 主机', video: true));
    await tester.pump();

    await tester.tap(find.text('文件'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.text('文件传输'), findsOneWidget);
    expect(find.text('尚未发送文件'), findsOneWidget);

    final gate = Completer<void>();
    transport.fileGate = gate;
    await tester.enterText(find.byType(TextField), '/tmp/report.pdf');
    await tester.tap(find.widgetWithText(MzButton, '发送文件'));
    await tester.pump();
    expect(transport.filePaths, ['/tmp/report.pdf']);
    expect(state.sendingFile, isTrue);
    expect(find.text('正在发送…'), findsOneWidget);
    expect(find.text('发送中'), findsOneWidget);

    gate.complete();
    await tester.pump();
    await tester.pump();
    expect(state.sendingFile, isFalse);
    expect(state.fileTransfers.first.status, 'done');
    expect(state.fileTransfers.first.name, 'report.pdf');
    expect(state.fileTransfers.first.chunksSent, 2);
    expect(find.text('report.pdf'), findsOneWidget);
    expect(find.text('已完成'), findsOneWidget);
    expect(
      find.textContaining('4.0 KB · 2 个分块 · SHA-256 bbbbbbbb…'),
      findsOneWidget,
    );
    expect(find.textContaining('文件已发送：report.pdf（4.0 KB）'), findsWidgets);

    await tester.tap(find.widgetWithText(MzButton, '关闭'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.text('文件传输'), findsNothing);
    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('终端面板：打开、输出、回车发送与退出状态', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: '终端主机', video: true));
    await tester.pump();

    await tester.tap(find.text('终端'));
    await tester.pump();
    expect(transport.openedTerminalSessionId, 'native-1');
    expect(find.text('远程终端'), findsOneWidget);

    transport.emit(
      _event(
        'terminal_opened',
        terminalBackend: 'conpty',
        terminalCols: 100,
        terminalRows: 30,
      ),
    );
    await tester.pump();
    expect(state.terminalOpen, isTrue);
    expect(find.textContaining('conpty'), findsWidgets);

    transport.emit(
      _event('terminal_output', terminalData: utf8.encode('PS C:\\> ')),
    );
    await tester.pump();
    expect(find.textContaining('PS C:\\>'), findsOneWidget);

    await tester.enterText(find.byType(TextField).last, 'dir');
    await tester.tap(find.widgetWithText(MzButton, '发送'));
    await tester.pump();
    expect(transport.terminalInputs, utf8.encode('dir\r'));

    transport.emit(_event('terminal_exit', terminalError: '进程结束'));
    await tester.pump();
    expect(state.terminalOpen, isFalse);
    expect(find.textContaining('进程结束'), findsWidgets);

    await tester.tap(find.widgetWithText(MzButton, '关闭面板'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('本地光标模式：连接后请求并解析位置与形状', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: '光标主机', video: true));
    await tester.pump();
    expect(transport.localCursorEnabled, isTrue);

    transport.emit(
      _event('cursor', cursorX: 0.25, cursorY: 0.75, cursorVisible: false),
    );
    await tester.pump();
    expect(state.remoteCursorX, 0.25);
    expect(state.remoteCursorY, 0.75);
    expect(state.remoteCursorVisible, isFalse);

    transport.emit(
      _event(
        'cursor_shape',
        cursorShapeWidth: 2,
        cursorShapeHeight: 2,
        cursorHotX: 1,
        cursorHotY: 1,
        cursorRgba: List<int>.filled(16, 255),
      ),
    );
    await tester.pump();
    await tester.runAsync(() async {
      await Future<void>.delayed(const Duration(milliseconds: 100));
    });
    await tester.pump();
    expect(state.remoteCursorShape, isNotNull);
    expect((state.remoteCursorWidth, state.remoteCursorHeight), (2, 2));
    expect((state.remoteCursorHotX, state.remoteCursorHotY), (1, 1));

    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('批量文件发送：按顺序执行并全部完成', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: '批量文件主机', video: true));
    await tester.pump();

    final gate = Completer<void>();
    transport.fileGate = gate;
    final sending = state.sendFilesToHost(['/tmp/a.txt', '/tmp/b.txt']);
    await tester.pump();
    expect(transport.filePaths, ['/tmp/a.txt']);
    expect(state.sendingFile, isTrue);
    expect(state.pendingFileCount, 1);

    gate.complete();
    await sending;
    await tester.pump();
    expect(transport.filePaths, ['/tmp/a.txt', '/tmp/b.txt']);
    expect(state.sendingFile, isFalse);
    expect(state.pendingFileCount, 0);
    expect(state.fileTransfers.length, 2);
    expect(
      state.fileTransfers.every((entry) => entry.status == 'done'),
      isTrue,
    );
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('文件传输面板：空路径提示与发送失败记录', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: 'H.264 主机', video: true));
    await tester.pump();

    await tester.tap(find.text('文件'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.tap(find.widgetWithText(MzButton, '发送文件'));
    await tester.pump();
    expect(transport.filePaths, isEmpty);
    expect(find.textContaining('请填写待发送文件路径'), findsWidgets);

    transport.fileError = '接收端拒绝文件传输: file_transfer_disabled';
    await tester.enterText(find.byType(TextField), '/tmp/blocked.bin');
    await tester.tap(find.widgetWithText(MzButton, '发送文件'));
    await tester.pump();
    await tester.pump();
    expect(transport.filePaths, ['/tmp/blocked.bin']);
    expect(state.fileTransfers.first.status, 'failed');
    expect(find.text('失败'), findsOneWidget);
    expect(find.textContaining('file_transfer_disabled'), findsWidgets);

    await tester.tap(find.widgetWithText(MzButton, '关闭'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('文件传输面板：接收端磁盘空间不足提示失败原因', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      hostLookup: _fakeLookup,
      certificateProbe: _fakeProbe,
      nativeBridge: NativeBridge(transport),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pumpAndSettle();
    await _openDirectConfirm(tester, state);
    await tester.tap(find.text('信任并连接'));
    await tester.pump();
    transport.emit(_event('connected', peerName: '空间不足主机', video: true));
    await tester.pump();

    await tester.tap(find.text('文件'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    transport.fileError = '发送文件失败: 接收端磁盘空间不足（insufficient_space）';
    await tester.enterText(find.byType(TextField), '/tmp/big.bin');
    await tester.tap(find.widgetWithText(MzButton, '发送文件'));
    await tester.pump();
    await tester.pump();
    expect(transport.filePaths, ['/tmp/big.bin']);
    expect(state.fileTransfers.first.status, 'failed');
    expect(find.text('失败'), findsOneWidget);
    expect(find.textContaining('磁盘空间不足'), findsWidgets);
    expect(find.textContaining('insufficient_space'), findsWidgets);

    await tester.tap(find.widgetWithText(MzButton, '关闭'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('真实会话意外断开后自动重连，失败达到上限后退出会话', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      nativeBridge: NativeBridge(transport),
      reconnectDelay: const Duration(milliseconds: 500),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pump();
    expect(await state.tryConnect('ws://10.0.0.110:8080/ws', '482916'), isTrue);
    await tester.pump();
    expect(transport.connectCount, 1);
    transport.emit(_event('connected', peerName: '测试主机', sasCode: '123456'));
    await tester.pump();
    expect(state.nativeSessionActive, isTrue);

    // 意外断开：保留会话页并展示重连状态，延迟后发起第 1 次重连
    transport.emit(_event('closed', label: 'connection_lost'));
    await tester.pump();
    expect(state.nativeSessionActive, isFalse);
    expect(state.reconnecting, isTrue);
    expect(state.reconnectAttempt, 1);
    expect(find.textContaining('正在重连（1/3）'), findsWidgets);
    expect(transport.connectCount, 1);
    expect(state.history.first.date, '刚刚');

    await tester.pump(const Duration(milliseconds: 500));
    expect(transport.connectCount, 2);
    expect(state.reconnecting, isTrue);
    transport.emit(_event('connected', peerName: '测试主机', sasCode: '123456'));
    await tester.pump();
    expect(state.reconnecting, isFalse);
    expect(state.reconnectAttempt, 0);
    expect(state.nativeSessionActive, isTrue);
    expect(find.textContaining('已重新连接 测试主机'), findsWidgets);

    // 再次意外断开：连续 3 次重连失败后退出到连接页
    transport.emit(_event('closed', label: 'connection_lost'));
    await tester.pump();
    expect(state.reconnecting, isTrue);
    expect(state.reconnectAttempt, 1);
    await tester.pump(const Duration(milliseconds: 500));
    expect(transport.connectCount, 3);
    transport.emit(_event('error', label: '连接失败: connection refused'));
    transport.emit(_event('closed', label: '连接失败'));
    await tester.pump();
    expect(state.reconnecting, isTrue);
    expect(state.reconnectAttempt, 2);
    expect(find.textContaining('正在重连（2/3）'), findsWidgets);

    await tester.pump(const Duration(milliseconds: 500));
    expect(transport.connectCount, 4);
    transport.emit(_event('error', label: '连接失败: connection refused'));
    transport.emit(_event('closed', label: '连接失败'));
    await tester.pump();
    expect(state.reconnectAttempt, 3);

    await tester.pump(const Duration(milliseconds: 500));
    expect(transport.connectCount, 5);
    transport.emit(_event('closed', label: '连接失败'));
    await tester.pump();
    expect(state.reconnecting, isFalse);
    expect(state.reconnectAttempt, 0);
    expect(state.view, PcView.devices);
    expect(state.connectError, contains('自动重连失败'));
    expect(find.textContaining('自动重连失败'), findsWidgets);
    await tester.pump(const Duration(seconds: 2));
    expect(transport.connectCount, 5);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('关闭自动重连或重连期间手动断开时不发起重连', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(
      nativeBridge: NativeBridge(transport),
      reconnectDelay: const Duration(milliseconds: 500),
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pump();
    state.autoReconnect = false;
    expect(await state.tryConnect('ws://10.0.0.110:8080/ws', '482916'), isTrue);
    await tester.pump();
    expect(transport.connectCount, 1);
    transport.emit(_event('connected', peerName: '测试主机', sasCode: '123456'));
    await tester.pump();
    expect(state.nativeSessionActive, isTrue);

    transport.emit(_event('closed', label: 'connection_lost'));
    await tester.pump();
    expect(state.reconnecting, isFalse);
    expect(state.reconnectAttempt, 0);
    expect(state.view, PcView.devices);
    expect(find.textContaining('会话已断开：connection_lost'), findsWidgets);
    await tester.pump(const Duration(seconds: 1));
    expect(transport.connectCount, 1);

    // 重新开启自动重连；重连等待期间点击「断开」取消重连，不再发起连接
    state.autoReconnect = true;
    expect(await state.tryConnect('ws://10.0.0.110:8080/ws', '482916'), isTrue);
    await tester.pump();
    expect(transport.connectCount, 2);
    transport.emit(_event('connected', peerName: '测试主机', sasCode: '123456'));
    await tester.pump();
    transport.emit(_event('closed', label: 'connection_lost'));
    await tester.pump();
    expect(state.reconnecting, isTrue);
    expect(find.textContaining('正在重连（1/3）'), findsWidgets);

    await tester.tap(find.text('断开').first);
    await tester.pump();
    expect(state.reconnecting, isFalse);
    expect(state.reconnectAttempt, 0);
    expect(state.view, PcView.devices);
    await tester.pump(const Duration(seconds: 1));
    expect(transport.connectCount, 2);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('剪贴板同步：本地变化发送到主机、远端文本写入本地且关闭开关后忽略', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    String? localClipboard = '连接前剪贴板';
    final written = <String>[];
    var readCount = 0;
    final state = AppState(
      nativeBridge: NativeBridge(transport),
      readClipboard: () async {
        readCount++;
        return localClipboard;
      },
      writeClipboard: (text) async {
        written.add(text);
        localClipboard = text;
      },
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pump();
    expect(await state.tryConnect('ws://10.0.0.110:8080/ws', '482916'), isTrue);
    await tester.pump();
    transport.emit(_event('connected', peerName: '测试主机', sasCode: '123456'));
    await tester.pump();
    await tester.pump();
    expect(readCount, greaterThanOrEqualTo(1), reason: '连接后应读取本地剪贴板作为基线');
    await tester.pump(const Duration(milliseconds: 800));
    expect(transport.clipboards, isEmpty, reason: '连接前已有剪贴板不应主动发送');

    localClipboard = '来自主控的复制内容';
    await tester.pump(const Duration(milliseconds: 700));
    await tester.pump();
    expect(transport.clipboards, ['来自主控的复制内容']);

    transport.emit(_event('clipboard', clipboard: '来自被控端的剪贴板'));
    await tester.pump();
    await tester.pump();
    expect(written, ['来自被控端的剪贴板']);
    expect(localClipboard, '来自被控端的剪贴板');

    await tester.pump(const Duration(milliseconds: 800));
    await tester.pump();
    expect(transport.clipboards, ['来自主控的复制内容'], reason: '写入远端文本后不应回送');

    await tester.tap(find.text('剪贴板'));
    await tester.pump();
    expect(state.clipboard, isFalse);
    expect(find.textContaining('剪贴板同步已关闭'), findsWidgets);
    transport.emit(_event('clipboard', clipboard: '关闭后远端文本'));
    await tester.pump();
    await tester.pump();
    expect(written, ['来自被控端的剪贴板']);
    localClipboard = '关闭后的本地文本';
    await tester.pump(const Duration(milliseconds: 700));
    await tester.pump();
    expect(transport.clipboards, ['来自主控的复制内容']);

    await tester.tap(find.text('剪贴板'));
    await tester.pump();
    expect(state.clipboard, isTrue);
    expect(find.textContaining('剪贴板同步已开启'), findsWidgets);
    localClipboard = '重新开启后的本地文本';
    await tester.pump(const Duration(milliseconds: 700));
    await tester.pump();
    expect(transport.clipboards, ['来自主控的复制内容', '重新开启后的本地文本']);

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('文件传输面板：进度显示、暂停/继续与取消保留断点续传提示', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(nativeBridge: NativeBridge(transport));
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pump();
    expect(await state.tryConnect('ws://10.0.0.110:8080/ws', '482916'), isTrue);
    await tester.pump();
    transport.emit(_event('connected', peerName: 'H.264 主机', video: true));
    await tester.pump();

    await tester.tap(find.text('文件'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));

    final gate = Completer<void>();
    transport.fileGate = gate;
    await tester.enterText(find.byType(TextField), '/tmp/big.bin');
    await tester.tap(find.widgetWithText(MzButton, '发送文件'));
    await tester.pump();
    expect(state.sendingFile, isTrue);
    final fileId = state.fileTransfers.first.id;
    expect(fileId, startsWith('f-'));
    expect(find.text('发送中'), findsWidgets);

    // 进度事件更新百分比、字节与进度条。
    transport.emit(
      _event(
        'file_progress',
        fileId: fileId,
        fileSentBytes: 4 * 1024 * 1024,
        fileTotalBytes: 8 * 1024 * 1024,
        fileChunksSent: 64,
      ),
    );
    await tester.pump();
    expect(find.text('发送中 50%'), findsOneWidget);
    expect(find.textContaining('已发送 4.0 MB / 8.0 MB · 64 个分块'), findsOneWidget);
    final progressBar = tester.widget<LinearProgressIndicator>(
      find.byType(LinearProgressIndicator),
    );
    expect(progressBar.value, closeTo(0.5, 1e-9));

    // 暂停/继续。
    await tester.tap(find.widgetWithText(MzButton, '暂停发送'));
    await tester.pump();
    expect(transport.pausedFileValues, [true]);
    expect(state.fileTransferPaused, isTrue);
    expect(find.text('已暂停'), findsWidgets);
    expect(find.widgetWithText(MzButton, '继续发送'), findsOneWidget);
    expect(find.textContaining('文件发送已暂停'), findsWidgets);
    await tester.tap(find.widgetWithText(MzButton, '继续发送'));
    await tester.pump();
    expect(transport.pausedFileValues, [true, false]);
    expect(state.fileTransferPaused, isFalse);
    expect(find.widgetWithText(MzButton, '暂停发送'), findsOneWidget);

    // 取消：FFI 收到取消请求，发送失败提示已取消，记录保留取消状态与续传提示。
    await tester.tap(find.widgetWithText(MzButton, '取消发送'));
    await tester.pump();
    expect(transport.cancelledFileIds, [fileId]);
    transport.fileError = '发送文件失败: 文件传输已取消';
    gate.complete();
    await tester.pump();
    await tester.pump();
    expect(state.sendingFile, isFalse);
    expect(state.fileTransfers.first.status, 'cancelled');
    expect(find.text('已取消'), findsWidgets);
    expect(find.textContaining('断点续传'), findsWidgets);
    expect(find.textContaining('已取消发送文件：big.bin'), findsWidgets);
    expect(find.widgetWithText(MzButton, '发送文件'), findsOneWidget);

    await tester.tap(find.widgetWithText(MzButton, '关闭'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('文件传输面板：图形文件选择器回填路径、取消保持原值并处理不可用', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final picker = _FakeFilePicker();
    final state = AppState(
      nativeBridge: NativeBridge(transport),
      filePicker: picker,
    );
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pump();
    expect(await state.tryConnect('ws://10.0.0.110:8080/ws', '482916'), isTrue);
    await tester.pump();
    transport.emit(_event('connected', peerName: '测试主机', sasCode: '123456'));
    await tester.pump();

    await tester.tap(find.text('文件'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.widgetWithText(MzButton, '选择文件'), findsOneWidget);

    await tester.enterText(find.byType(TextField), '/tmp/manual.pdf');
    await tester.pump();

    // 取消选择：保持已手动输入的路径。
    picker.result = null;
    await tester.tap(find.widgetWithText(MzButton, '选择文件'));
    await tester.pump();
    await tester.pump();
    expect(picker.calls, 1);
    expect(
      tester.widget<TextField>(find.byType(TextField)).controller!.text,
      '/tmp/manual.pdf',
    );

    // 选择文件：回填完整路径。
    picker.result = '/tmp/picked from dialog.pdf';
    await tester.tap(find.widgetWithText(MzButton, '选择文件'));
    await tester.pump();
    await tester.pump();
    expect(
      tester.widget<TextField>(find.byType(TextField)).controller!.text,
      '/tmp/picked from dialog.pdf',
    );

    // 平台不支持选择器：保留原路径并给出中文提示。
    picker.missingPlugin = true;
    await tester.tap(find.widgetWithText(MzButton, '选择文件'));
    await tester.pump();
    await tester.pump();
    expect(
      tester.widget<TextField>(find.byType(TextField)).controller!.text,
      '/tmp/picked from dialog.pdf',
    );
    expect(find.textContaining('当前平台不支持图形文件选择器'), findsWidgets);

    // 使用选择器回填的路径发送文件。
    await tester.tap(find.widgetWithText(MzButton, '发送文件'));
    await tester.pump();
    await tester.pump();
    expect(transport.filePaths, ['/tmp/picked from dialog.pdf']);
    expect(find.text('已完成'), findsOneWidget);

    await tester.tap(find.widgetWithText(MzButton, '关闭'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('文本输入面板：中文/ASCII/符号/换行逐字符发送到远端', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final transport = _FakeNativeTransport();
    addTearDown(transport.dispose);
    final state = AppState(nativeBridge: NativeBridge(transport));
    addTearDown(state.dispose);

    await tester.pumpWidget(MzDesktopApp(state: state));
    await tester.pump();
    expect(await state.tryConnect('ws://10.0.0.110:8080/ws', '482916'), isTrue);
    await tester.pump();
    transport.emit(_event('connected', peerName: '测试主机', sasCode: '123456'));
    await tester.pump();

    await tester.tap(find.text('文本'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.text('文本输入'), findsOneWidget);

    await tester.tap(find.widgetWithText(MzButton, '发送文本'));
    await tester.pump();
    expect(find.textContaining('请输入要发送的文本'), findsWidgets);
    expect(transport.inputs, isEmpty);

    // 模拟本地系统输入法组合提交后的文本：中文 + 全角标点 + 大写 + 符号 + 换行。
    await tester.enterText(find.byType(TextField), '你好，World!\n');
    transport.inputs.clear();
    await tester.tap(find.widgetWithText(MzButton, '发送文本'));
    await tester.pump();
    final keys = transport.inputs
        .where((event) => event.kind == 'key')
        .map(
          (event) =>
              '0x${event.keysym.toRadixString(16)}:${event.down ? 1 : 0}',
        )
        .toList();
    expect(keys, [
      '0x1004f60:1',
      '0x1004f60:0',
      '0x100597d:1',
      '0x100597d:0',
      '0x100ff0c:1',
      '0x100ff0c:0',
      '0xffe1:1',
      '0x77:1',
      '0x77:0',
      '0xffe1:0',
      '0x6f:1',
      '0x6f:0',
      '0x72:1',
      '0x72:0',
      '0x6c:1',
      '0x6c:0',
      '0x64:1',
      '0x64:0',
      '0xffe1:1',
      '0x31:1',
      '0x31:0',
      '0xffe1:0',
      '0xff0d:1',
      '0xff0d:0',
    ]);
    expect(find.textContaining('已发送 10 个字符到远端'), findsWidgets);
    final field = tester.widget<TextField>(find.byType(TextField));
    expect(field.controller!.text, isEmpty, reason: '发送后应清空输入框');

    await tester.tap(find.widgetWithText(MzButton, '关闭'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.text('文本输入'), findsNothing);

    await tester.tap(find.text('断开').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
  });
}
