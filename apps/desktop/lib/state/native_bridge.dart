import 'dart:async';
import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../src/rust/api.dart' as rust;
import '../src/rust/api.dart'
    show
        FfiAppInfo,
        FfiConnectRequest,
        FfiFileSendResult,
        FfiFrame,
        FfiInputEvent,
        FfiSessionEvent;
import '../src/rust/frb_generated.dart';

export '../src/rust/api.dart'
    show
        FfiAppInfo,
        FfiConnectRequest,
        FfiFileSendResult,
        FfiFrame,
        FfiInputEvent,
        FfiSessionEvent;

/// T4.2：可注入的 Rust FFI 传输接口（测试用替身 / 真实 flutter_rust_bridge 实现）。
abstract class NativeSessionTransport {
  FfiAppInfo appInfo();

  Stream<FfiSessionEvent> connect(FfiConnectRequest request);

  FfiFrame? readLatestFrame(String sessionId);

  void sendInput(String sessionId, FfiInputEvent input);

  void sendClipboard(String sessionId, String text);

  /// 打开远程终端（默认 80×24）。
  void openTerminal(String sessionId, {int cols = 80, int rows = 24}) {}

  /// 发送终端输入字节。
  void sendTerminalInput(String sessionId, List<int> data) {}

  /// 调整远程终端尺寸。
  void resizeTerminal(
    String sessionId, {
    required int cols,
    required int rows,
  }) {}

  /// 关闭远程终端。
  void closeTerminal(String sessionId) {}

  /// 请求被控端切换本地光标模式。
  void setLocalCursor(String sessionId, bool enabled) {}

  void setAudioMuted(String sessionId, bool muted) {}

  void setAudioVolume(String sessionId, int volume) {}

  Future<FfiFileSendResult> sendFile(
    String sessionId,
    String path, {
    String? fileId,
  });

  void cancelFileTransfer(String sessionId, String fileId);

  void setFileTransferPaused(String sessionId, String fileId, bool paused);

  void closeSession(String sessionId);
}

/// 定位 `mz_ffi` 动态库：显式路径 → `MZ_FFI_LIB_PATH` → 可执行文件同目录
/// （非 Windows 打包布局优先 `lib/` 子目录，如 Flutter Linux bundle 的 `lib/libmz_ffi.so`）。
///
/// 安全考虑：不搜索当前工作目录或相对开发构建路径，避免加载被替换的动态库；
/// 发布时应把 `mz_ffi.dll`/`libmz_ffi.so` 放在可执行文件同目录或 `lib/`（可信安装目录）。
String? locateNativeLibrary({String? explicitPath}) {
  final libraryName = Platform.isWindows
      ? 'mz_ffi.dll'
      : Platform.isMacOS
      ? 'libmz_ffi.dylib'
      : 'libmz_ffi.so';
  final candidates = <String>[];
  if (explicitPath != null && explicitPath.isNotEmpty) {
    candidates.add(explicitPath);
  }
  final envPath = Platform.environment['MZ_FFI_LIB_PATH'];
  if (envPath != null && envPath.isNotEmpty) {
    candidates.add(envPath);
  }
  final executableDir = File(Platform.resolvedExecutable).parent.path;
  if (!Platform.isWindows) {
    candidates.add(
      '$executableDir${Platform.pathSeparator}lib${Platform.pathSeparator}$libraryName',
    );
  }
  candidates.add('$executableDir${Platform.pathSeparator}$libraryName');
  for (final candidate in candidates) {
    if (File(candidate).existsSync()) return candidate;
  }
  return null;
}

/// flutter_rust_bridge 生成绑定的真实传输实现。
class FrbNativeTransport implements NativeSessionTransport {
  FrbNativeTransport._();

  static Future<void>? _initializing;

  /// 初始化生成的 Dart/Rust 绑定；可指定动态库路径，默认按 [locateNativeLibrary] 查找。
  static Future<FrbNativeTransport> initialize({String? libraryPath}) async {
    _initializing ??= _initialize(libraryPath);
    await _initializing;
    return FrbNativeTransport._();
  }

  static Future<void> _initialize(String? libraryPath) async {
    final resolved = locateNativeLibrary(explicitPath: libraryPath);
    if (resolved != null) {
      await RustLib.init(externalLibrary: ExternalLibrary.open(resolved));
    } else {
      await RustLib.init();
    }
  }

  @override
  FfiAppInfo appInfo() => rust.initApp();

  @override
  Stream<FfiSessionEvent> connect(FfiConnectRequest request) =>
      rust.connectSession(request: request);

  @override
  FfiFrame? readLatestFrame(String sessionId) =>
      rust.readLatestFrame(sessionId: sessionId);

  @override
  void sendInput(String sessionId, FfiInputEvent input) =>
      rust.sendInput(sessionId: sessionId, input: input);

  @override
  void sendClipboard(String sessionId, String text) =>
      rust.sendClipboard(sessionId: sessionId, text: text);

  @override
  void openTerminal(String sessionId, {int cols = 80, int rows = 24}) =>
      rust.openTerminal(sessionId: sessionId, cols: cols, rows: rows);

  @override
  void sendTerminalInput(String sessionId, List<int> data) =>
      rust.sendTerminalInput(sessionId: sessionId, data: data);

  @override
  void resizeTerminal(
    String sessionId, {
    required int cols,
    required int rows,
  }) => rust.resizeTerminal(sessionId: sessionId, cols: cols, rows: rows);

  @override
  void closeTerminal(String sessionId) =>
      rust.closeTerminal(sessionId: sessionId);

  @override
  void setLocalCursor(String sessionId, bool enabled) =>
      rust.setLocalCursor(sessionId: sessionId, enabled: enabled);

  @override
  void setAudioMuted(String sessionId, bool muted) =>
      rust.setAudioMuted(sessionId: sessionId, muted: muted);

  @override
  void setAudioVolume(String sessionId, int volume) =>
      rust.setAudioVolume(sessionId: sessionId, volume: volume);

  @override
  Future<FfiFileSendResult> sendFile(
    String sessionId,
    String path, {
    String? fileId,
  }) => rust.sendFile(sessionId: sessionId, path: path, fileId: fileId);

  @override
  void cancelFileTransfer(String sessionId, String fileId) =>
      rust.cancelFileTransfer(sessionId: sessionId, fileId: fileId);

  @override
  void setFileTransferPaused(String sessionId, String fileId, bool paused) =>
      rust.pauseFileTransfer(
        sessionId: sessionId,
        fileId: fileId,
        paused: paused,
      );

  @override
  void closeSession(String sessionId) =>
      rust.closeSession(sessionId: sessionId);
}

/// Dart 侧会话封装：订阅生成的 Rust 事件流，记录 `session_id` 并转发帧读取/输入/关闭调用。
class NativeSessionConnection {
  NativeSessionConnection(this._transport);

  final NativeSessionTransport _transport;
  final StreamController<FfiSessionEvent> _events =
      StreamController<FfiSessionEvent>.broadcast();
  StreamSubscription<FfiSessionEvent>? _subscription;
  String? _sessionId;
  bool _closed = false;

  String? get sessionId => _sessionId;

  bool get isClosed => _closed;

  Stream<FfiSessionEvent> get events => _events.stream;

  /// 发起连接；事件（connecting/connected/info/frame/stats/error/closed）从 [events] 发出。
  void connect(FfiConnectRequest request) {
    _closed = false;
    _subscription?.cancel();
    _subscription = _transport
        .connect(request)
        .listen(
          (event) {
            if (event.sessionId.isNotEmpty) {
              _sessionId = event.sessionId;
            }
            if (event.kind == 'closed') {
              _closed = true;
            }
            if (!_events.isClosed) {
              _events.add(event);
              if (event.kind == 'closed') {
                _events.close();
              }
            }
          },
          onError: (Object error, StackTrace stackTrace) {
            if (!_events.isClosed) {
              _events.addError(error, stackTrace);
            }
          },
        );
  }

  /// 读取当前会话最新一帧（需要先收到含 `session_id` 的事件）。
  FfiFrame? readLatestFrame() {
    final id = _sessionId;
    if (id == null) return null;
    return _transport.readLatestFrame(id);
  }

  /// 发送键鼠输入事件（控制通道未打开或会话已关闭时抛异常）。
  void sendInput(FfiInputEvent input) {
    final id = _sessionId;
    if (id == null || _closed) {
      throw StateError('会话尚未连接或已关闭');
    }
    _transport.sendInput(id, input);
  }

  /// 发送剪贴板纯文本到被控端（T3.5/T4.4；会话未连接/已关闭时抛异常）。
  void sendClipboard(String text) {
    final id = _sessionId;
    if (id == null || _closed) {
      throw StateError('会话尚未连接或已关闭');
    }
    _transport.sendClipboard(id, text);
  }

  void openTerminal({int cols = 80, int rows = 24}) {
    final id = _requireSession();
    _transport.openTerminal(id, cols: cols, rows: rows);
  }

  void sendTerminalInput(List<int> data) {
    final id = _requireSession();
    _transport.sendTerminalInput(id, data);
  }

  void resizeTerminal({required int cols, required int rows}) {
    final id = _requireSession();
    _transport.resizeTerminal(id, cols: cols, rows: rows);
  }

  void closeTerminal() {
    final id = _requireSession();
    _transport.closeTerminal(id);
  }

  void setLocalCursor(bool enabled) {
    final id = _requireSession();
    _transport.setLocalCursor(id, enabled);
  }

  void setAudioMuted(bool muted) {
    final id = _requireSession();
    _transport.setAudioMuted(id, muted);
  }

  void setAudioVolume(int volume) {
    final id = _requireSession();
    _transport.setAudioVolume(id, volume);
  }

  String _requireSession() {
    final id = _sessionId;
    if (id == null || _closed) {
      throw StateError('会话尚未连接或已关闭');
    }
    return id;
  }

  /// 发送本地文件到被控端（64KB 分块 + SHA-256 校验 + 断点续传）；会话未连接/已关闭时抛异常。
  Future<FfiFileSendResult> sendFile(String path, {String? fileId}) {
    final id = _sessionId;
    if (id == null || _closed) {
      throw StateError('会话尚未连接或已关闭');
    }
    return _transport.sendFile(id, path, fileId: fileId);
  }

  /// 取消进行中的文件发送（接收端保留已收分片用于断点续传）。
  void cancelFileTransfer(String fileId) {
    final id = _sessionId;
    if (id == null || _closed) {
      throw StateError('会话尚未连接或已关闭');
    }
    _transport.cancelFileTransfer(id, fileId);
  }

  /// 暂停或继续进行中的文件发送。
  void setFileTransferPaused(String fileId, bool paused) {
    final id = _sessionId;
    if (id == null || _closed) {
      throw StateError('会话尚未连接或已关闭');
    }
    _transport.setFileTransferPaused(id, fileId, paused);
  }

  /// 主动关闭会话并释放 Dart 侧事件订阅。
  Future<void> close() async {
    final id = _sessionId;
    if (id != null && !_closed) {
      _transport.closeSession(id);
    }
    _closed = true;
    await _subscription?.cancel();
    _subscription = null;
    if (!_events.isClosed) {
      await _events.close();
    }
  }
}

/// 高层 Dart 封装入口：初始化信息 + 会话工厂。
class NativeBridge {
  NativeBridge(this.transport);

  final NativeSessionTransport transport;

  static Future<NativeBridge> load({String? libraryPath}) async {
    return NativeBridge(
      await FrbNativeTransport.initialize(libraryPath: libraryPath),
    );
  }

  FfiAppInfo appInfo() => transport.appInfo();

  NativeSessionConnection newConnection() => NativeSessionConnection(transport);
}
