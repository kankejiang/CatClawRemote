import 'dart:async';
import 'dart:ffi';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:mz_desktop/state/native_bridge.dart';
import 'package:mz_desktop/state/native_texture.dart';

class _FakeTransport implements NativeSessionTransport {
  final StreamController<FfiSessionEvent> controller =
      StreamController<FfiSessionEvent>.broadcast();
  int connectCalls = 0;
  int closeCalls = 0;
  String? closedSessionId;
  FfiInputEvent? sentInput;
  FfiFrame? frame;
  String? sentFileSessionId;
  String? sentFilePath;
  String? sentFileId;
  String? sentClipboardSessionId;
  String? sentClipboardText;
  String? cancelledFileSessionId;
  String? cancelledFileId;
  String? pausedFileSessionId;
  String? pausedFileId;
  bool? pausedValue;

  String? openedTerminalSessionId;
  int? openedTerminalCols;
  int? openedTerminalRows;
  List<int>? terminalInput;
  String? closedTerminalSessionId;
  bool? localCursorEnabled;

  @override
  void openTerminal(String sessionId, {int cols = 80, int rows = 24}) {
    openedTerminalSessionId = sessionId;
    openedTerminalCols = cols;
    openedTerminalRows = rows;
  }

  @override
  void sendTerminalInput(String sessionId, List<int> data) {
    terminalInput = data;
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
  void setAudioMuted(String sessionId, bool muted) {}

  @override
  void setAudioVolume(String sessionId, int volume) {}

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
    connectCalls++;
    return controller.stream;
  }

  @override
  FfiFrame? readLatestFrame(String sessionId) => frame;

  @override
  void sendInput(String sessionId, FfiInputEvent input) {
    if (sessionId.isEmpty) {
      throw StateError('missing session');
    }
    sentInput = input;
  }

  @override
  void sendClipboard(String sessionId, String text) {
    sentClipboardSessionId = sessionId;
    sentClipboardText = text;
  }

  @override
  Future<FfiFileSendResult> sendFile(
    String sessionId,
    String path, {
    String? fileId,
  }) async {
    sentFileSessionId = sessionId;
    sentFilePath = path;
    sentFileId = fileId;
    return FfiFileSendResult(
      fileId: fileId ?? 'file-1',
      name: 'report.pdf',
      size: 4096,
      sha256: 'a' * 64,
      resumedFrom: 0,
      chunksSent: 1,
    );
  }

  @override
  void cancelFileTransfer(String sessionId, String fileId) {
    cancelledFileSessionId = sessionId;
    cancelledFileId = fileId;
  }

  @override
  void setFileTransferPaused(String sessionId, String fileId, bool paused) {
    pausedFileSessionId = sessionId;
    pausedFileId = fileId;
    pausedValue = paused;
  }

  @override
  void closeSession(String sessionId) {
    closeCalls++;
    closedSessionId = sessionId;
  }
}

FfiSessionEvent _event(String kind, String sessionId, {String label = ''}) {
  return FfiSessionEvent(
    kind: kind,
    sessionId: sessionId,
    step: 0,
    label: label,
    clipboard: '',
    fileId: '',
    fileSentBytes: 0,
    fileTotalBytes: 0,
    fileChunksSent: 0,
    terminalData: Uint8List(0),
    terminalBackend: '',
    terminalError: '',
    terminalCols: 0,
    terminalRows: 0,
    cursorX: 0.5,
    cursorY: 0.5,
    cursorVisible: true,
    cursorShapeWidth: 0,
    cursorShapeHeight: 0,
    cursorHotX: 0,
    cursorHotY: 0,
    cursorRgba: Uint8List(0),
    peerName: '',
    deviceId: '',
    sasCode: '',
    peerTrusted: false,
    video: false,
    audio: false,
    rttMs: 0,
    bitrateKbps: 0,
    fps: 0,
    lossPercent: 0,
    frames: 0,
    frameSeq: 0,
    frameWidth: 0,
    frameHeight: 0,
    frameBytes: 0,
    frameFormat: '',
    encrypted: true,
    path: '',
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('NativeSessionConnection 映射事件、按 sessionId 读取帧并转发输入/关闭', () async {
    final transport = _FakeTransport();
    final bridge = NativeBridge(transport);
    expect(bridge.appInfo().name, '猫爪远程 Rust FFI');

    final connection = bridge.newConnection();
    final received = <String>[];
    connection.events.listen((event) {
      received.add('${event.kind}:${event.label}');
    });

    connection.connect(
      const FfiConnectRequest(
        wsUrl: 'ws://127.0.0.1:8080/ws',
        deviceId: 'MZ-8F3K-2Q',
        password: '482916',
        controllerName: '测试主控',
        enableVideo: false,
        enableAudio: false,
      ),
    );
    expect(transport.connectCalls, 1);
    expect(connection.sessionId, isNull);
    expect(connection.readLatestFrame(), isNull);
    expect(
      () => connection.sendInput(
        const FfiInputEvent(
          kind: 'mouse_move',
          x: 0.5,
          y: 0.5,
          button: 1,
          down: false,
          dx: 0,
          dy: 0,
          keysym: 0,
        ),
      ),
      throwsStateError,
    );

    transport.controller.add(_event('connected', 'session-1', label: '已连接'));
    await Future<void>.delayed(Duration.zero);
    expect(connection.sessionId, 'session-1');
    expect(received, ['connected:已连接']);

    transport.frame = FfiFrame(
      handle: 7,
      seq: 7,
      width: 1280,
      height: 720,
      format: 'jpeg',
      bytes: Uint8List.fromList([0xFF, 0xD8, 0xFF, 0xD9]),
      encodedBytes: 4,
    );
    final frame = connection.readLatestFrame()!;
    expect(frame.seq, 7);
    expect(frame.format, 'jpeg');

    const input = FfiInputEvent(
      kind: 'mouse_button',
      x: 0,
      y: 0,
      button: 1,
      down: true,
      dx: 0,
      dy: 0,
      keysym: 0,
    );
    connection.sendInput(input);
    expect(transport.sentInput, input);

    final sentFile = await connection.sendFile(
      '/tmp/report.pdf',
      fileId: 'f-1',
    );
    expect(sentFile.name, 'report.pdf');
    expect(transport.sentFileSessionId, 'session-1');
    expect(transport.sentFilePath, '/tmp/report.pdf');
    expect(transport.sentFileId, 'f-1');

    connection.sendClipboard('本地剪贴板文本');
    expect(transport.sentClipboardSessionId, 'session-1');
    expect(transport.sentClipboardText, '本地剪贴板文本');

    connection.setFileTransferPaused('f-1', true);
    expect(transport.pausedFileSessionId, 'session-1');
    expect(transport.pausedFileId, 'f-1');
    expect(transport.pausedValue, isTrue);

    connection.cancelFileTransfer('f-1');
    expect(transport.cancelledFileSessionId, 'session-1');
    expect(transport.cancelledFileId, 'f-1');

    await connection.close();
    expect(transport.closeCalls, 1);
    expect(transport.closedSessionId, 'session-1');
    await connection.close();
    expect(transport.closeCalls, 1, reason: '重复关闭不应重复发送 close_session');
    expect(transport.closedSessionId, 'session-1');
    await transport.controller.close();
  });

  test('NativeSessionConnection 收到 closed 事件后关闭事件流', () async {
    final transport = _FakeTransport();
    final connection = NativeBridge(transport).newConnection();
    final events = <String>[];
    connection.events.listen((event) => events.add(event.kind));
    connection.connect(
      const FfiConnectRequest(
        wsUrl: 'ws://127.0.0.1:8080/ws',
        deviceId: 'MZ-8F3K-2Q',
        password: '482916',
        controllerName: '测试主控',
        enableVideo: false,
        enableAudio: false,
      ),
    );
    transport.controller.add(_event('connected', 'session-2'));
    transport.controller.add(
      _event('closed', 'session-2', label: 'channel_closed'),
    );
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(events, ['connected', 'closed']);
    expect(connection.isClosed, isTrue);
    expect(
      () => connection.sendInput(
        const FfiInputEvent(
          kind: 'mouse_move',
          x: 0,
          y: 0,
          button: 0,
          down: false,
          dx: 0,
          dy: 0,
          keysym: 0,
        ),
      ),
      throwsStateError,
    );
    expect(() => connection.sendFile('/tmp/report.pdf'), throwsStateError);
    expect(() => connection.sendClipboard('已关闭后不应发送'), throwsStateError);
    expect(() => connection.cancelFileTransfer('f-1'), throwsStateError);
    expect(
      () => connection.setFileTransferPaused('f-1', true),
      throwsStateError,
    );
    await transport.controller.close();
    await connection.close();
    expect(transport.closeCalls, 0, reason: '已关闭会话不再调用 close_session');
  });

  test(
    'MethodChannelNativeTextureBridge 通过 catclaw/texture 通道注册/通知/注销',
    () async {
      const channel = MethodChannel('catclaw/texture');
      final calls = <MethodCall>[];
      final messenger =
          TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
      messenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call);
        if (call.method == 'registerTexture') return 7;
        return null;
      });

      const bridge = MethodChannelNativeTextureBridge();
      expect(await bridge.register('session-1'), 7);
      await bridge.markFrame(7);
      await bridge.unregister(7);
      expect(calls.map((call) => call.method).toList(), [
        'registerTexture',
        'markFrame',
        'unregisterTexture',
      ]);
      expect(calls[0].arguments, {'sessionId': 'session-1'});
      expect(calls[1].arguments, {'textureId': 7});
      expect(calls[2].arguments, {'textureId': 7});

      // 平台异常时安全回退（注册返回 null，通知/注销忽略）。
      messenger.setMockMethodCallHandler(channel, (call) async {
        throw PlatformException(code: 'register-failed', message: '失败');
      });
      expect(await bridge.register('session-2'), isNull);
      await bridge.markFrame(7);
      await bridge.unregister(7);

      // 通道缺失（无原生实现）时注册返回 null。
      messenger.setMockMethodCallHandler(channel, null);
      expect(await bridge.register('session-3'), isNull);
    },
  );

  test('flutter_rust_bridge 生成绑定可加载真实 mz_ffi 动态库（未找到动态库时跳过）', () async {
    final libraryPath = locateNativeLibrary();
    if (libraryPath == null) {
      // 运行 `cargo build -p mz-ffi` 并设置 MZ_FFI_LIB_PATH 后执行真实 FFI 冒烟。
      return;
    }
    final transport = await FrbNativeTransport.initialize(
      libraryPath: libraryPath,
    );
    final info = transport.appInfo();
    expect(info.name, contains('Rust FFI'));
    expect(info.protocolVersion, '0.1');
    expect(info.capabilities, contains('event-stream'));
    expect(info.capabilities, contains('input'));
    expect(info.capabilities, contains('jpeg-fallback'));
    expect(info.capabilities, contains('platform-texture'));
    expect(info.capabilities, contains('file-transfer'));
    expect(info.capabilities, contains('clipboard'));
    // 原生平台纹理回调依赖的 C ABI 符号已从动态库导出。
    final library = DynamicLibrary.open(libraryPath);
    expect(library.providesSymbol('mz_ffi_copy_latest_rgba'), isTrue);
    expect(transport.readLatestFrame('missing-session'), isNull);
    expect(
      () => transport.sendInput(
        'missing-session',
        const FfiInputEvent(
          kind: 'mouse_move',
          x: 0.5,
          y: 0.5,
          button: 1,
          down: false,
          dx: 0,
          dy: 0,
          keysym: 0,
        ),
      ),
      throwsA(anything),
    );
    // 真实动态库加载成功的可见标记（验证记录使用）。
    // ignore: avoid_print
    print(
      'FFI_BRIDGE_OK path=$libraryPath name=${info.name} platform=${info.platform}',
    );
  });
}
