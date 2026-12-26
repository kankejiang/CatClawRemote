import 'dart:async';
import 'dart:convert';
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'direct_endpoint.dart';
import 'history_store.dart';
import 'host_state.dart';
import 'native_bridge.dart';
import 'recent_connection_store.dart';
import 'settings_store.dart';

export 'recent_connection_store.dart' show RecentConnection;
export 'history_store.dart' show HistoryEntry;
import 'native_file_picker.dart';
import 'native_texture.dart';
import 'session_diagnostics.dart';

/// PC 端主导航视图。
enum PcView { devices, host, history, settings, session }

/// 被控端显示器（T4.6 会话内多显示器切换与分辨率适配）。
class RemoteMonitor {
  const RemoteMonitor({
    required this.id,
    required this.name,
    required this.width,
    required this.height,
    required this.scale,
    this.primary = false,
  });

  final int id;
  final String name;
  final int width;
  final int height;
  final double scale;
  final bool primary;

  String get resolution => '$width×$height';

  String get label => '显示器 $id · $name';

  String get summary => '$label（$resolution）';
}

const remoteMonitors = <RemoteMonitor>[
  RemoteMonitor(
    id: 1,
    name: '主显示器',
    width: 1920,
    height: 1080,
    scale: 1.0,
    primary: true,
  ),
  RemoteMonitor(id: 2, name: '扩展显示器', width: 2560, height: 1440, scale: 1.25),
];

/// 最近成功连接的电脑（仅保存地址与显示名，不保存连接码）。
class ToastMessage {
  const ToastMessage({required this.id, required this.text});

  final int id;
  final String text;
}

/// PC 主控端文件发送记录（T4.8 / L11）；仅保存在内存，不写入磁盘。
class FileTransferEntry {
  const FileTransferEntry({
    required this.id,
    required this.path,
    required this.name,
    required this.status,
    this.size,
    this.sentBytes,
    this.sha256,
    this.chunksSent,
    this.resumedFrom,
    this.message,
  });

  final String id;
  final String path;
  final String name;

  /// `sending` / `done` / `cancelled` / `failed`。
  final String status;
  final int? size;
  final int? sentBytes;
  final String? sha256;
  final int? chunksSent;
  final int? resumedFrom;
  final String? message;
}

Future<String?> _defaultReadClipboard() async {
  final data = await Clipboard.getData(Clipboard.kTextPlain);
  return data?.text;
}

Future<void> _defaultWriteClipboard(String text) async {
  await Clipboard.setData(ClipboardData(text: text));
}

/// US 布局下需要配合 Shift 的 ASCII 可打印字符 → 对应未按 Shift 的键位字符码。
const _asciiShiftedKey = <int, int>{
  0x21: 0x31, // ! -> 1
  0x22: 0x27, // " -> '
  0x23: 0x33, // # -> 3
  0x24: 0x34, // $ -> 4
  0x25: 0x35, // % -> 5
  0x26: 0x37, // & -> 7
  0x28: 0x39, // ( -> 9
  0x29: 0x30, // ) -> 0
  0x2A: 0x38, // * -> 8
  0x2B: 0x3D, // + -> =
  0x3A: 0x3B, // : -> ;
  0x3C: 0x2C, // < -> ,
  0x3E: 0x2E, // > -> .
  0x3F: 0x2F, // ? -> /
  0x40: 0x32, // @ -> 2
  0x5E: 0x36, // ^ -> 6
  0x5F: 0x2D, // _ -> -
  0x7B: 0x5B, // { -> [
  0x7C: 0x5C, // | -> \
  0x7D: 0x5D, // } -> ]
  0x7E: 0x60, // ~ -> `
};

/// PC 端界面状态：连接页只接收 IP/域名 + 连接码（6 位临时码或 MZP1. 永久长码），不预置任何演示记录。
class AppState extends ChangeNotifier {
  AppState({
    HostLookup? hostLookup,
    CertificateProbe? certificateProbe,
    this.nativeBridge,
    DirectTrustStore? trustStore,
    NativeTextureBridge? textureBridge,
    this.reconnectDelay = const Duration(seconds: 2),
    Future<String?> Function()? readClipboard,
    Future<void> Function(String text)? writeClipboard,
    NativeFilePicker? filePicker,
    Future<HostRuntimeState?> Function()? readHostState,
    this.recentStore,
    this.historyStore,
    this.settingsStore,
  }) : _hostLookup = hostLookup ?? systemHostLookup,
       _certificateProbe = certificateProbe ?? probeCertificateFingerprint,
       _trustStore = trustStore ?? MemoryDirectTrustStore(),
       _textureBridge =
           textureBridge ?? const MethodChannelNativeTextureBridge(),
       _readClipboard = readClipboard ?? _defaultReadClipboard,
       _writeClipboard = writeClipboard ?? _defaultWriteClipboard,
       _filePicker = filePicker ?? const MethodChannelNativeFilePicker(),
       _readHostState = readHostState ?? readDefaultHostState {
    directTrusted.addAll(_trustStore.load());
    if (recentStore != null) {
      unawaited(_loadRecentConnections());
    }
    if (historyStore != null) {
      unawaited(_loadHistory());
    }
    if (settingsStore != null) {
      unawaited(_loadSettings());
    }
  }

  final HostLookup _hostLookup;
  final CertificateProbe _certificateProbe;
  final DirectTrustStore _trustStore;
  final NativeTextureBridge _textureBridge;
  final NativeBridge? nativeBridge;
  final Future<String?> Function() _readClipboard;
  final Future<void> Function(String text) _writeClipboard;
  final NativeFilePicker _filePicker;
  final Future<HostRuntimeState?> Function() _readHostState;
  final RecentConnectionStore? recentStore;
  final HistoryStore? historyStore;
  final SettingsStore? settingsStore;

  /// 意外断开后首次重连的等待时间（仅测试可注入更短值）。
  final Duration reconnectDelay;

  bool get nativeAvailable => nativeBridge != null;

  PcView view = PcView.devices;

  String deviceName = '被控电脑';
  String deviceCode = '';
  bool hostAllowed = true;
  bool remember = true;
  String historyFilter = 'all';
  String historyQuery = '';

  // 本机被控端实时状态（读取被控端发布的本机状态文件）：真实连接码只来自状态文件。
  HostRuntimeState? hostState;
  Timer? _hostStateTimer;
  bool _hostStateReadInFlight = false;

  // 连接握手状态
  bool connecting = false;
  int connectingStep = 0;

  // 被控端状态仅作为界面设置占位；实际被控服务由 mz-host / mz-linux-host 提供。
  bool requestDialogOpen = false;

  // 远程会话远端光标（0–1 归一化）
  double cursorX = 0.58;
  double cursorY = 0.44;

  // 连接/历史/诊断（T4.5）；不预置任何演示记录
  List<HistoryEntry> history = <HistoryEntry>[];
  List<RecentConnection> recentConnections = <RecentConnection>[];
  String? connectError;
  SessionDiagnostics diagnostics = SessionDiagnostics.preview;
  bool diagnosticsOpen = false;
  DateTime? _sessionStartedAt;
  int _statsTick = 0;
  Timer? _statsTimer;

  // IP/域名 + 连接码直连
  bool directBusy = false;
  HostResolution? directResolution;
  DirectPrompt? directPrompt;
  DirectSessionInfo? activeDirect;
  final Map<String, String> directTrusted = {};
  String? _pendingDirectCode;
  String? _nativeIpFamily;
  String? _nativePreferredAddress;

  // T4.3：真实 Rust FFI 会话与最新画面帧（通过 NativeBridge 事件流驱动）
  NativeSessionConnection? _nativeConnection;
  StreamSubscription<FfiSessionEvent>? _nativeEvents;
  bool nativeSessionActive = false;
  bool audioMuted = false;
  int audioVolume = 100;

  // T4.5/T5.6：真实会话意外断开自动重连（最多 3 次，遵循设置项 autoReconnect）。
  // 重连参数（含密码）仅保存在内存，主动断开/最终失败/应用退出时清除。
  static const int maxReconnectAttempts = 3;
  bool reconnecting = false;
  int reconnectAttempt = 0;
  Timer? _reconnectTimer;
  FfiConnectRequest? _lastConnectRequest;
  String? nativeSasCode;
  bool nativePeerTrusted = false;
  Uint8List? nativeFrameBytes;
  String nativeFrameFormat = 'jpeg';
  int nativeFrameSeq = 0;
  int? nativeFrameWidth;
  int? nativeFrameHeight;
  String? nativeStatusMessage;

  // T4.8 / L11：文件发送记录与状态（仅内存，不写入磁盘）
  final List<FileTransferEntry> fileTransfers = [];
  bool sendingFile = false;
  bool fileTransferPaused = false;
  final List<String> _pendingFilePaths = [];
  bool _fileQueueDraining = false;
  int get pendingFileCount => _pendingFilePaths.length;
  String? _activeFileTransferId;

  // P4：真实会话的远程终端（输出/状态仅内存）。
  bool terminalOpen = false;
  String terminalOutput = '';
  String terminalBackend = '';
  String terminalError = '';

  double remoteCursorX = 0.5;
  double remoteCursorY = 0.5;
  bool remoteCursorVisible = true;
  ui.Image? remoteCursorShape;
  int remoteCursorWidth = 0;
  int remoteCursorHeight = 0;
  int remoteCursorHotX = 0;
  int remoteCursorHotY = 0;

  // T3.5/T4.4：剪贴板文本同步（真实 FFI 会话期间轮询本地剪贴板变化并转发，内容仅在内存、不写日志）
  Timer? _clipboardTimer;
  bool _clipboardBaselineReady = false;
  bool _clipboardReadInFlight = false;
  String? _lastLocalClipboard;
  String? _lastRemoteClipboard;

  // T4.3 平台纹理：注册成功后 RGBA 帧由原生纹理回调直接从 Rust 拉取像素
  int? nativeTextureId;
  String? _nativeSessionId;
  bool _textureRegistrationInFlight = false;
  bool _textureUnavailable = false;

  // 多显示器 / 全屏 / 分辨率适配（T4.6）
  int selectedMonitorIndex = 0;
  bool fullscreen = false;
  String fitMode = 'fit';

  // T4.4：相对指针模式（鼠标位移增量累加远端归一化坐标，而非绝对定位）
  bool relativePointer = false;

  RemoteMonitor get selectedMonitor => remoteMonitors[selectedMonitorIndex];

  String get fitModeLabel => fitMode == 'fill' ? '铺满窗口' : '适应窗口';

  // 设置项
  String quality = 'balanced';
  String fps = '60';
  String decode = 'auto';
  bool hardware = true;
  bool clipboard = true;
  bool audio = false;
  bool autoReconnect = true;
  bool lanDiscover = true;
  bool directGateway = false;
  bool ddns = false;

  final List<ToastMessage> toasts = [];

  Timer? _connectTimer;
  Timer? _finishTimer;
  bool _disposed = false;
  int _toastSeq = 0;

  void setView(PcView next) {
    if (view == next) return;
    view = next;
    if (next == PcView.host) {
      _startHostStatePolling();
    } else {
      _stopHostStatePolling();
    }
    notifyListeners();
  }

  /// 进入「本机被控」页时立即读取状态文件并每 2 秒刷新，离开时停止轮询。
  void _startHostStatePolling() {
    if (_hostStateTimer != null) return;
    unawaited(refreshHostState());
    _hostStateTimer = Timer.periodic(
      const Duration(seconds: 2),
      (_) => unawaited(refreshHostState()),
    );
  }

  void _stopHostStatePolling() {
    _hostStateTimer?.cancel();
    _hostStateTimer = null;
  }

  /// 重新读取被控端发布的状态文件；内容变化时才通知界面刷新。
  Future<void> refreshHostState() async {
    if (_hostStateReadInFlight) return;
    _hostStateReadInFlight = true;
    HostRuntimeState? next;
    try {
      next = await _readHostState();
    } catch (_) {
      next = null;
    } finally {
      _hostStateReadInFlight = false;
    }
    if (_disposed) return;
    if (next != hostState) {
      hostState = next;
      notifyListeners();
    }
  }

  void setField(VoidCallback mutate) {
    mutate();
    notifyListeners();
    _persistSettings();
  }

  List<HistoryEntry> get filteredHistory {
    final query = historyQuery.trim().toLowerCase();
    return history
        .where(
          (entry) =>
              (historyFilter == 'all' || entry.os == historyFilter) &&
              (query.isEmpty ||
                  entry.name.toLowerCase().contains(query) ||
                  entry.id.toLowerCase().contains(query)),
        )
        .toList();
  }

  /// 校验连接码格式：6 位临时连接码，或 `MZP1.` 开头的加密永久长令牌。
  static String? validateConnectCode(String code) =>
      validateConnectionCode(code);

  /// 统一连接入口：被控电脑的 IP/域名 + 连接码（永久长令牌或临时 6 位码）。
  ///
  /// `ws://` 局域网直连直接发起会话；`wss://` 先解析 A/AAAA 并探测叶证书指纹做 TOFU。
  Future<bool> tryConnect(String rawAddress, String code) =>
      tryDirectConnect(rawAddress, code);

  /// 解析 IP/域名 → 可选 TLS 探测与 TOFU 判定 → 启动真实 FFI 会话（或本地模拟握手）。
  Future<bool> tryDirectConnect(String rawAddress, String code) async {
    if (directBusy || connecting) return false;
    connectError = null;
    directPrompt = null;
    directResolution = null;
    _pendingDirectCode = null;
    DirectEndpoint endpoint;
    try {
      endpoint = DirectEndpoint.parse(rawAddress);
    } on FormatException catch (error) {
      _reportConnectError(error.message);
      return false;
    }
    final codeError = validateConnectCode(code);
    if (codeError != null) {
      _reportConnectError(codeError);
      return false;
    }
    final normalizedCode = code.trim();
    directBusy = true;
    notifyListeners();
    try {
      final resolution = await HostResolution.resolve(
        endpoint,
        lookup: _hostLookup,
      );
      directResolution = resolution;
      if (!endpoint.isSecure) {
        directBusy = false;
        notifyListeners();
        _beginDirectConnection(endpoint, resolution, null, normalizedCode);
        return true;
      }
      final probe = await _certificateProbe(endpoint);
      final fingerprint = normalizeFingerprint(probe);
      final status = evaluateTofu(
        trusted: directTrusted,
        hostKey: endpoint.hostKey,
        fingerprint: fingerprint,
      );
      directBusy = false;
      switch (status) {
        case TofuStatus.trusted:
          notifyListeners();
          addToast('证书指纹已信任（TOFU 命中）');
          _beginDirectConnection(
            endpoint,
            resolution,
            fingerprint,
            normalizedCode,
          );
          return true;
        case TofuStatus.firstSeen:
          _pendingDirectCode = normalizedCode;
          directPrompt = DirectPrompt(
            kind: DirectPromptKind.confirm,
            endpoint: endpoint,
            resolution: resolution,
            fingerprint: fingerprint,
          );
          notifyListeners();
          return false;
        case TofuStatus.mismatch:
          directPrompt = DirectPrompt(
            kind: DirectPromptKind.mismatch,
            endpoint: endpoint,
            resolution: resolution,
            fingerprint: fingerprint,
            expectedFingerprint: directTrusted[endpoint.hostKey],
          );
          notifyListeners();
          addToast('主机证书指纹已变化，已拒绝连接');
          return false;
      }
    } on FormatException catch (error) {
      directBusy = false;
      _reportConnectError(error.message);
      return false;
    } catch (error) {
      directBusy = false;
      _reportConnectError('连接失败：$error');
      return false;
    }
  }

  void _reportConnectError(String message) {
    connectError = message;
    notifyListeners();
    addToast('无法连接：$message');
  }

  void _beginDirectConnection(
    DirectEndpoint endpoint,
    HostResolution resolution,
    String? fingerprint,
    String code,
  ) {
    activeDirect = DirectSessionInfo(
      endpoint: endpoint,
      resolution: resolution,
      fingerprint: fingerprint ?? '',
    );
    deviceName = endpoint.host;
    deviceCode = endpoint.displayAddress;
    if (nativeBridge != null) {
      _startNativeDirectSession(endpoint, resolution, fingerprint, code);
    } else {
      startConnect(endpoint.host);
    }
  }

  /// 用户在证书指纹确认弹窗点击「信任并连接」：记录 TOFU 并开始会话。
  void confirmDirectTrust() {
    final prompt = directPrompt;
    if (prompt == null || prompt.kind != DirectPromptKind.confirm) return;
    final code = _pendingDirectCode;
    if (code == null) {
      directPrompt = null;
      notifyListeners();
      addToast('请重新输入连接码后再连接');
      return;
    }
    _pendingDirectCode = null;
    directTrusted[prompt.endpoint.hostKey] = prompt.fingerprint;
    directPrompt = null;
    directResolution = prompt.resolution;
    final persisted = _persistDirectTrust();
    notifyListeners();
    addToast(persisted ? '已信任主机证书指纹' : '已信任主机证书指纹（本地持久化失败，仅本次运行有效）');
    _beginDirectConnection(
      prompt.endpoint,
      prompt.resolution,
      prompt.fingerprint,
      code,
    );
  }

  /// 取消证书指纹确认/变化拒绝弹窗。
  void cancelDirectPrompt() {
    if (directPrompt == null) return;
    directPrompt = null;
    _pendingDirectCode = null;
    notifyListeners();
  }

  /// 将当前 TOFU 信任记录写入存储；返回是否成功。
  bool _persistDirectTrust() {
    try {
      _trustStore.save(Map<String, String>.of(directTrusted));
      return true;
    } catch (_) {
      return false;
    }
  }

  /// 指纹变化被拒后清除该主机信任记录（需重新连接并重新核对指纹）。
  void clearDirectTrustAndClose() {
    final prompt = directPrompt;
    if (prompt == null) return;
    directTrusted.remove(prompt.endpoint.hostKey);
    directPrompt = null;
    _pendingDirectCode = null;
    final persisted = _persistDirectTrust();
    notifyListeners();
    addToast(persisted ? '已清除证书信任记录，请重新连接并核对指纹' : '已清除内存中的信任记录，但写入本地信任文件失败');
  }

  // ---- T4.3：真实 Rust FFI 会话（NativeBridge 事件流） ----

  void _startNativeDirectSession(
    DirectEndpoint endpoint,
    HostResolution resolution,
    String? fingerprint,
    String code,
  ) {
    _nativeIpFamily = resolution.ipFamilyLabel;
    _nativePreferredAddress = resolution.preferredAddress;
    _launchNativeSession(
      wsUrl: endpoint.url,
      deviceId: '',
      password: code,
      tlsFingerprint: fingerprint,
    );
  }

  void _launchNativeSession({
    required String wsUrl,
    required String deviceId,
    required String password,
    String? tlsFingerprint,
  }) {
    _cancelNativeSubscription();
    _connectTimer?.cancel();
    _finishTimer?.cancel();
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    reconnecting = false;
    reconnectAttempt = 0;
    _lastConnectRequest = null;
    _stopClipboardSync();
    _stopDiagnostics();
    connectError = null;
    diagnosticsOpen = false;
    connecting = true;
    connectingStep = 0;
    requestDialogOpen = false;
    selectedMonitorIndex = 0;
    fullscreen = false;
    relativePointer = false;
    cursorX = 0.58;
    cursorY = 0.44;
    fileTransfers.clear();
    sendingFile = false;
    fileTransferPaused = false;
    _pendingFilePaths.clear();
    _fileQueueDraining = false;
    _activeFileTransferId = null;
    terminalOpen = false;
    terminalOutput = '';
    terminalBackend = '';
    terminalError = '';
    remoteCursorShape?.dispose();
    remoteCursorShape = null;
    remoteCursorVisible = true;
    nativeSessionActive = false;
    nativeFrameBytes = null;
    nativeFrameFormat = 'jpeg';
    nativeFrameSeq = 0;
    nativeFrameWidth = null;
    nativeFrameHeight = null;
    nativeSasCode = null;
    nativePeerTrusted = false;
    nativeStatusMessage = null;
    _nativeSessionId = null;
    _sessionStartedAt = null;
    final request = FfiConnectRequest(
      wsUrl: wsUrl,
      deviceId: deviceId,
      password: password,
      controllerName: '猫爪远程 PC 主控',
      enableVideo: true,
      enableAudio: false,
      tlsFingerprint: tlsFingerprint,
      identityPath: null,
      pairingPath: null,
    );
    _lastConnectRequest = request;
    notifyListeners();
    try {
      _openNativeConnection(request);
    } catch (error) {
      _reportConnectError('启动 FFI 会话失败：$error');
      _cancelNativeSubscription();
      _lastConnectRequest = null;
      connecting = false;
      directBusy = false;
      notifyListeners();
    }
  }

  /// 建立一条新的 FFI 会话连接（初次连接与自动重连共用）。
  void _openNativeConnection(FfiConnectRequest request) {
    final connection = nativeBridge!.newConnection();
    _nativeConnection = connection;
    _nativeEvents = connection.events.listen(
      _onNativeEvent,
      onError: (Object error) {
        if (_disposed) return;
        if (reconnecting) {
          nativeStatusMessage = 'FFI 会话错误：$error';
          notifyListeners();
        } else {
          _reportConnectError('FFI 会话错误：$error');
        }
      },
    );
    connection.connect(request);
  }

  /// 会话意外断开后启动自动重连（第 1 次尝试）。
  void _beginReconnect() {
    reconnecting = true;
    reconnectAttempt = 1;
    nativeFrameFormat = 'jpeg';
    nativeFrameSeq = 0;
    nativeStatusMessage = null;
    addToast('连接中断，正在重连（1/$maxReconnectAttempts）…');
    notifyListeners();
    _scheduleReconnectTimer();
  }

  /// 一次重连尝试失败后决定是否继续重试（最多 [maxReconnectAttempts] 次）。
  void _scheduleReconnect(String lastReason) {
    if (!reconnecting || _disposed) return;
    if (reconnectAttempt >= maxReconnectAttempts) {
      _failReconnect(lastReason);
      return;
    }
    reconnectAttempt++;
    nativeStatusMessage = lastReason.isEmpty ? null : lastReason;
    addToast('正在重连（$reconnectAttempt/$maxReconnectAttempts）…');
    notifyListeners();
    _scheduleReconnectTimer();
  }

  void _scheduleReconnectTimer() {
    _reconnectTimer?.cancel();
    _reconnectTimer = Timer(reconnectDelay, _attemptReconnect);
  }

  void _attemptReconnect() {
    _reconnectTimer = null;
    if (_disposed || !reconnecting) return;
    final request = _lastConnectRequest;
    if (request == null) {
      _failReconnect('缺少连接参数');
      return;
    }
    try {
      _openNativeConnection(request);
    } catch (error) {
      _cancelNativeSubscription();
      _scheduleReconnect('启动 FFI 会话失败：$error');
      return;
    }
    notifyListeners();
  }

  void _failReconnect(String reason) {
    final message = reason.isEmpty ? '连接已关闭' : reason;
    reconnecting = false;
    reconnectAttempt = 0;
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    _lastConnectRequest = null;
    _nativeIpFamily = null;
    _nativePreferredAddress = null;
    nativeFrameFormat = 'jpeg';
    nativeFrameSeq = 0;
    view = PcView.devices;
    connectError = '自动重连失败：$message';
    addToast('自动重连失败：$message');
    notifyListeners();
  }

  // ---- T3.5/T4.4：剪贴板文本双向同步（真实 FFI 会话） ----

  void _startClipboardSync() {
    _clipboardTimer?.cancel();
    _clipboardTimer = null;
    _clipboardBaselineReady = false;
    _clipboardReadInFlight = false;
    _lastLocalClipboard = null;
    _lastRemoteClipboard = null;
    unawaited(_primeClipboardBaseline());
    _clipboardTimer = Timer.periodic(
      const Duration(milliseconds: 700),
      (_) => unawaited(_pollLocalClipboard()),
    );
  }

  void _stopClipboardSync() {
    _clipboardTimer?.cancel();
    _clipboardTimer = null;
    _clipboardBaselineReady = false;
    _clipboardReadInFlight = false;
    _lastLocalClipboard = null;
    _lastRemoteClipboard = null;
  }

  /// 会话建立时记录当前本地剪贴板为基线，避免把连接前已有的内容主动发送到被控端。
  Future<void> _primeClipboardBaseline() async {
    String? text;
    try {
      text = await _readClipboard();
    } catch (_) {
      text = null;
    }
    if (_disposed || !nativeSessionActive) return;
    if (!_clipboardBaselineReady) {
      _lastLocalClipboard = text;
      _clipboardBaselineReady = true;
    }
  }

  Future<void> _pollLocalClipboard() async {
    if (_disposed ||
        !nativeSessionActive ||
        !_clipboardBaselineReady ||
        _clipboardReadInFlight) {
      return;
    }
    _clipboardReadInFlight = true;
    try {
      final text = await _readClipboard();
      if (_disposed || !nativeSessionActive) return;
      if (text == null || text.isEmpty) return;
      if (text == _lastLocalClipboard) return;
      _lastLocalClipboard = text;
      if (!clipboard) return;
      if (text == _lastRemoteClipboard) return;
      final connection = _nativeConnection;
      if (connection == null || connection.isClosed) return;
      try {
        connection.sendClipboard(text);
      } catch (_) {
        // 发送失败忽略，等待下一次本地剪贴板变化重试
      }
    } catch (_) {
      // 读取本地剪贴板失败时忽略，下次轮询再试
    } finally {
      _clipboardReadInFlight = false;
    }
  }

  /// 收到被控端剪贴板文本（`clipboard` 事件）：设置开关开启时写入本地剪贴板。
  void _onRemoteClipboard(String text) {
    if (text.isEmpty) return;
    final sameAsLocal = text == _lastLocalClipboard;
    _lastRemoteClipboard = text;
    if (!clipboard || !nativeSessionActive || sameAsLocal) return;
    _lastLocalClipboard = text;
    unawaited(_applyRemoteClipboard(text));
  }

  Future<void> _applyRemoteClipboard(String text) async {
    try {
      await _writeClipboard(text);
    } catch (_) {
      // 写入本地剪贴板失败时忽略（例如平台通道不可用）
    }
  }

  /// 会话工具栏「剪贴板」按钮：切换双向剪贴板文本同步开关。
  void toggleClipboardSync() {
    clipboard = !clipboard;
    notifyListeners();
    _persistSettings();
    addToast(clipboard ? '剪贴板同步已开启' : '剪贴板同步已关闭');
  }

  /// 静音/恢复远端音频；不中断音频轨，重连后保持当前设置。
  void toggleAudioMuted() {
    audioMuted = !audioMuted;
    try {
      _nativeConnection?.setAudioMuted(audioMuted);
    } catch (_) {
      // 旧被控端/通道未就绪时仅更新本地 UI 状态。
    }
    addToast(audioMuted ? '远端音频已静音' : '远端音频已恢复');
    notifyListeners();
    _persistSettings();
  }

  /// 设置远端音频音量（0–100）；不持久化，重连后沿用当前会话设置。
  void setAudioVolume(int value) {
    audioVolume = value.clamp(0, 100);
    try {
      _nativeConnection?.setAudioVolume(audioVolume);
    } catch (_) {
      // 音频通道未就绪时仅保留本地设置。
    }
    notifyListeners();
    _persistSettings();
  }

  /// 打开远程终端（Windows 被控端优先 ConPTY）。
  void openTerminal() {
    final connection = _nativeConnection;
    if (connection == null || !nativeSessionActive || connection.isClosed) {
      addToast('当前没有可用的真实会话，无法打开终端');
      return;
    }
    terminalOutput = '';
    terminalError = '';
    try {
      connection.openTerminal(cols: 100, rows: 30);
      addToast('正在打开远程终端…');
      notifyListeners();
    } catch (error) {
      addToast('打开终端失败：$error');
    }
  }

  /// 发送一行终端输入（自动追加回车）。
  void sendTerminalLine(String line) {
    final connection = _nativeConnection;
    if (connection == null || !nativeSessionActive || connection.isClosed) {
      addToast('当前没有可用的真实会话');
      return;
    }
    if (!terminalOpen) {
      addToast('终端尚未打开');
      return;
    }
    try {
      connection.sendTerminalInput(utf8.encode('$line\r'));
    } catch (error) {
      addToast('终端输入发送失败：$error');
    }
  }

  void closeTerminal() {
    final connection = _nativeConnection;
    if (connection != null && nativeSessionActive && !connection.isClosed) {
      try {
        connection.closeTerminal();
      } catch (_) {
        // 会话已关闭或终端已退出时忽略。
      }
    }
    terminalOpen = false;
    _appendTerminal('\n[终端已关闭]\n');
    notifyListeners();
  }

  void clearTerminal() {
    terminalOutput = '';
    notifyListeners();
  }

  void _appendTerminal(String text) {
    if (text.isEmpty) return;
    terminalOutput += text;
    if (terminalOutput.length > 180000) {
      terminalOutput = terminalOutput.substring(terminalOutput.length - 160000);
    }
  }

  void _applyRemoteCursorShape(FfiSessionEvent event) {
    final width = event.cursorShapeWidth;
    final height = event.cursorShapeHeight;
    if (width <= 0 || height <= 0) return;
    final expected = width * height * 4;
    if (event.cursorRgba.length != expected) return;
    ui.decodeImageFromPixels(
      Uint8List.fromList(event.cursorRgba),
      width,
      height,
      ui.PixelFormat.rgba8888,
      (image) {
        if (_disposed || !nativeSessionActive) {
          image.dispose();
          return;
        }
        remoteCursorShape?.dispose();
        remoteCursorShape = image;
        remoteCursorWidth = width;
        remoteCursorHeight = height;
        remoteCursorHotX = event.cursorHotX;
        remoteCursorHotY = event.cursorHotY;
        notifyListeners();
      },
    );
  }

  void _onNativeEvent(FfiSessionEvent event) {
    if (_disposed) return;
    if (event.sessionId.isNotEmpty) {
      _nativeSessionId = event.sessionId;
    }
    switch (event.kind) {
      case 'connecting':
        if (reconnecting) {
          nativeStatusMessage = event.label;
          notifyListeners();
        } else {
          connecting = true;
          connectingStep = event.step.clamp(0, 3);
          notifyListeners();
        }
        break;
      case 'connected':
        final wasReconnecting = reconnecting;
        connecting = false;
        connectingStep = 0;
        reconnecting = false;
        reconnectAttempt = 0;
        _reconnectTimer?.cancel();
        _reconnectTimer = null;
        connectError = null;
        nativeSessionActive = true;
        nativeSasCode = event.sasCode;
        nativePeerTrusted = event.peerTrusted;
        nativeStatusMessage = null;
        _rememberRecentConnection();
        _statsTick = 0;
        _sessionStartedAt = DateTime.now();
        _startClipboardSync();
        try {
          _nativeConnection?.setLocalCursor(true);
        } catch (_) {
          // 旧被控端或通道未就绪时保持视频内光标。
        }
        try {
          _nativeConnection?.setAudioMuted(audioMuted);
        } catch (_) {
          // 音频通道未就绪时保持默认，不影响会话。
        }
        try {
          _nativeConnection?.setAudioVolume(audioVolume);
        } catch (_) {
          // 音频通道未就绪时保持默认音量。
        }
        _stopDiagnostics();
        diagnostics = SessionDiagnostics.preview.copyWith(
          resolution: nativeFrameWidth != null
              ? '$nativeFrameWidth×$nativeFrameHeight'
              : selectedMonitor.resolution,
          ipFamily: _nativeIpFamily ?? '未知',
          remoteCandidate: _nativePreferredAddress,
          path: event.path.isEmpty ? 'P2P 直连' : event.path,
          rttMs: event.rttMs,
          bitrateKbps: event.bitrateKbps,
          fps: event.fps,
          lossPercent: event.lossPercent,
          codec: event.video ? 'H.264 (FFI)' : 'JPEG 回退 (DataChannel)',
        );
        view = PcView.session;
        if (!wasReconnecting) {
          selectedMonitorIndex = 0;
          fullscreen = false;
        }
        notifyListeners();
        addToast(
          '${wasReconnecting ? '已重新连接 ' : '已连接 '}${event.peerName} · SAS ${event.sasCode.isEmpty ? '---' : event.sasCode}',
        );
        break;
      case 'info':
        nativeStatusMessage = event.label;
        notifyListeners();
        break;
      case 'frame':
        _onNativeFrame(event);
        break;
      case 'stats':
        diagnostics = diagnostics.copyWith(
          rttMs: event.rttMs,
          bitrateKbps: event.bitrateKbps,
          fps: event.fps,
          lossPercent: event.lossPercent,
        );
        if (event.video &&
            diagnostics.codec != 'H.264 (FFI)' &&
            diagnostics.codec != 'H.264 (FFI 软件解码)' &&
            diagnostics.codec != 'H.264 (FFI 平台纹理)') {
          diagnostics = diagnostics.copyWith(codec: 'H.264 (FFI)');
        }
        notifyListeners();
        break;
      case 'clipboard':
        _onRemoteClipboard(event.clipboard);
        break;
      case 'cursor':
        remoteCursorX = event.cursorX.clamp(0.0, 1.0);
        remoteCursorY = event.cursorY.clamp(0.0, 1.0);
        remoteCursorVisible = event.cursorVisible;
        notifyListeners();
        break;
      case 'cursor_shape':
        _applyRemoteCursorShape(event);
        break;
      case 'terminal_opened':
        terminalOpen = true;
        terminalBackend = event.terminalBackend;
        terminalError = '';
        _appendTerminal(
          '\n[终端已打开${terminalBackend.isEmpty ? '' : ' · $terminalBackend'}'
          ' ${event.terminalCols}×${event.terminalRows}]\n',
        );
        notifyListeners();
        break;
      case 'terminal_output':
        _appendTerminal(utf8.decode(event.terminalData, allowMalformed: true));
        notifyListeners();
        break;
      case 'terminal_exit':
        terminalOpen = false;
        terminalError = event.terminalError;
        _appendTerminal(
          '\n[终端已退出${terminalError.isEmpty ? '' : '：$terminalError'}]\n',
        );
        notifyListeners();
        break;
      case 'file_progress':
        _onFileProgress(event);
        break;
      case 'error':
        final message = event.label.isEmpty ? '连接失败' : event.label;
        if (reconnecting) {
          // 重连尝试失败：保持会话页与重连状态，由随后的 closed 事件决定下一次重试。
          nativeStatusMessage = message;
          notifyListeners();
          break;
        }
        connecting = false;
        directBusy = false;
        connectError = message;
        nativeStatusMessage = message;
        if (view != PcView.session) {
          view = PcView.devices;
        }
        notifyListeners();
        addToast('连接失败：$connectError');
        break;
      case 'closed':
        _onNativeClosed(event.label);
        break;
    }
  }

  void _onNativeFrame(FfiSessionEvent event) {
    final sessionId = event.sessionId.isNotEmpty
        ? event.sessionId
        : _nativeSessionId;
    if (sessionId != null && sessionId.isNotEmpty) {
      _nativeSessionId = sessionId;
    }
    // 平台纹理已启用：RGBA 帧由原生纹理回调直接从 Rust 拉取像素，跳过 Dart 字节拷贝与解码。
    final textureId = nativeTextureId;
    if (event.frameFormat == 'rgba' && textureId != null) {
      nativeFrameSeq = event.frameSeq;
      nativeFrameFormat = 'rgba';
      final width = event.frameWidth > 0
          ? event.frameWidth
          : (nativeFrameWidth ?? 0);
      final height = event.frameHeight > 0
          ? event.frameHeight
          : (nativeFrameHeight ?? 0);
      if (width > 0 && height > 0) {
        nativeFrameWidth = width;
        nativeFrameHeight = height;
        if (view == PcView.session) {
          diagnostics = diagnostics.copyWith(
            resolution: '$width×$height',
            codec: 'H.264 (FFI 平台纹理)',
          );
        }
      }
      nativeFrameBytes = null;
      nativeStatusMessage = null;
      unawaited(_textureBridge.markFrame(textureId));
      notifyListeners();
      return;
    }
    final frame = _nativeConnection?.readLatestFrame();
    if (frame == null) {
      return;
    }
    nativeFrameSeq = frame.seq;
    nativeFrameFormat = frame.format;
    final width = frame.width > 0 ? frame.width : event.frameWidth;
    final height = frame.height > 0 ? frame.height : event.frameHeight;
    if (width > 0 && height > 0) {
      nativeFrameWidth = width;
      nativeFrameHeight = height;
      if (view == PcView.session) {
        diagnostics = diagnostics.copyWith(resolution: '$width×$height');
      }
    }
    if (frame.format == 'jpeg' && frame.bytes.isNotEmpty) {
      nativeFrameBytes = frame.bytes;
      nativeStatusMessage = null;
      if (view == PcView.session) {
        diagnostics = diagnostics.copyWith(codec: 'JPEG 回退 (DataChannel)');
      }
    } else if (frame.format == 'rgba' && frame.bytes.isNotEmpty) {
      nativeFrameBytes = frame.bytes;
      nativeStatusMessage = null;
      if (view == PcView.session) {
        diagnostics = diagnostics.copyWith(codec: 'H.264 (FFI 软件解码)');
      }
      // 首帧 RGBA 到达后尝试注册原生平台纹理；成功后后续 RGBA 帧改走纹理路径。
      if (sessionId != null && sessionId.isNotEmpty) {
        unawaited(_tryRegisterNativeTexture(sessionId));
      }
    } else if (frame.format == 'h264') {
      // 保留原始访问单元的兼容处理；Rust 侧已默认解码为 RGBA。
      nativeFrameBytes = null;
      nativeStatusMessage = '收到 H.264 视频帧（解码/纹理渲染待后续）';
    }
    notifyListeners();
  }

  /// 尝试为当前会话注册原生平台纹理；原生桥不可用或失败时回退软件显示。
  Future<void> _tryRegisterNativeTexture(String sessionId) async {
    if (nativeTextureId != null ||
        _textureRegistrationInFlight ||
        _textureUnavailable) {
      return;
    }
    _textureRegistrationInFlight = true;
    int? id;
    try {
      id = await _textureBridge.register(sessionId);
    } catch (_) {
      id = null;
    }
    _textureRegistrationInFlight = false;
    if (_disposed) return;
    if (id == null) {
      _textureUnavailable = true;
      debugPrint('MZ_PLATFORM_TEXTURE unavailable, fallback to software frame');
      return;
    }
    if (_nativeSessionId != sessionId || _nativeConnection == null) {
      // 注册完成前会话已切换/关闭：立即注销，避免泄漏原生纹理。
      unawaited(_textureBridge.unregister(id));
      return;
    }
    nativeTextureId = id;
    nativeFrameBytes = null;
    debugPrint('MZ_PLATFORM_TEXTURE register session=$sessionId id=$id');
    if (view == PcView.session) {
      diagnostics = diagnostics.copyWith(codec: 'H.264 (FFI 平台纹理)');
    }
    await _textureBridge.markFrame(id);
    if (!_disposed) notifyListeners();
  }

  /// 注销当前平台纹理并重置单会话纹理状态（新会话重新尝试注册）。
  void _releaseNativeTexture() {
    final id = nativeTextureId;
    nativeTextureId = null;
    _textureRegistrationInFlight = false;
    _textureUnavailable = false;
    if (id != null) {
      debugPrint('MZ_PLATFORM_TEXTURE unregister id=$id');
      unawaited(_textureBridge.unregister(id));
    }
  }

  void _onNativeClosed(String reason) {
    final reconnectingAttempt = reconnecting;
    final wasSession =
        nativeSessionActive || (view == PcView.session && !reconnectingAttempt);
    _nativeEvents?.cancel();
    _nativeEvents = null;
    _nativeConnection = null;
    _releaseNativeTexture();
    _nativeSessionId = null;
    _stopClipboardSync();
    _stopDiagnostics();
    connecting = false;
    connectingStep = 0;
    directBusy = false;
    nativeSessionActive = false;
    nativeFrameBytes = null;
    nativeSasCode = null;
    nativePeerTrusted = false;
    nativeStatusMessage = null;
    nativeFrameWidth = null;
    nativeFrameHeight = null;

    if (reconnectingAttempt) {
      // 重连尝试未成功（尚未收到 connected）：不重复记录历史，继续下一次尝试或失败退出。
      nativeFrameFormat = 'jpeg';
      nativeFrameSeq = 0;
      _scheduleReconnect(reason);
      return;
    }

    if (wasSession && _sessionStartedAt != null) {
      _recordHistory();
    }
    _sessionStartedAt = null;
    if (wasSession && autoReconnect && _lastConnectRequest != null) {
      _beginReconnect();
      return;
    }

    _lastConnectRequest = null;
    _nativeIpFamily = null;
    _nativePreferredAddress = null;
    nativeFrameFormat = 'jpeg';
    nativeFrameSeq = 0;
    if (view == PcView.session) {
      view = PcView.devices;
    }
    if (wasSession) {
      addToast('会话已断开：${reason.isEmpty ? '连接关闭' : reason}');
    } else if (connectError == null && reason.isNotEmpty) {
      connectError = reason;
    }
    notifyListeners();
  }

  void _cancelNativeSubscription() {
    _nativeEvents?.cancel();
    _nativeEvents = null;
    final connection = _nativeConnection;
    _nativeConnection = null;
    _releaseNativeTexture();
    _nativeSessionId = null;
    if (connection != null) {
      unawaited(connection.close());
    }
  }

  bool _sendNativeInput(FfiInputEvent input) {
    final connection = _nativeConnection;
    if (connection == null || !nativeSessionActive) return false;
    try {
      connection.sendInput(input);
      return true;
    } catch (_) {
      return false;
    }
  }

  /// T4.4：向真实会话发送归一化鼠标移动事件。
  void sendNativePointerMove(double x, double y) {
    final nx = x.clamp(0.0, 1.0);
    final ny = y.clamp(0.0, 1.0);
    if (_sendNativeInput(
      FfiInputEvent(
        kind: 'mouse_move',
        x: nx,
        y: ny,
        button: 0,
        down: false,
        dx: 0,
        dy: 0,
        keysym: 0,
      ),
    )) {
      cursorX = nx;
      cursorY = ny;
    }
  }

  /// 格式化文件大小用于界面展示。
  static String formatFileSize(int bytes) {
    if (bytes < 1024) return '$bytes B';
    if (bytes < 1024 * 1024) return '${(bytes / 1024).toStringAsFixed(1)} KB';
    if (bytes < 1024 * 1024 * 1024) {
      return '${(bytes / 1024 / 1024).toStringAsFixed(1)} MB';
    }
    return '${(bytes / 1024 / 1024 / 1024).toStringAsFixed(2)} GB';
  }

  static String _fileNameFromPath(String path) {
    final normalized = path.replaceAll('\\', '/');
    final index = normalized.lastIndexOf('/');
    return index >= 0 ? normalized.substring(index + 1) : normalized;
  }

  /// T4.8 / L11：向当前真实会话的被控端发送本地文件（64KB 分块 + SHA-256 校验 + 断点续传）。
  ///
  /// 仅在真实 FFI 会话已连接时可用；发送记录仅保存于内存，不写入磁盘或日志。
  Future<bool> sendFileToHost(String rawPath) async {
    final added = await sendFilesToHost([rawPath]);
    return added > 0;
  }

  /// 批量发送本地文件：按顺序执行，支持拖拽多个文件/文件夹。
  Future<int> sendFilesToHost(Iterable<String> rawPaths) async {
    final paths = rawPaths
        .map((path) => path.trim())
        .where((path) => path.isNotEmpty)
        .toList(growable: false);
    if (paths.isEmpty) {
      addToast('请填写待发送文件路径');
      return 0;
    }
    final connection = _nativeConnection;
    if (!nativeSessionActive || connection == null || connection.isClosed) {
      addToast('当前没有可用的真实会话，无法发送文件');
      return 0;
    }
    _pendingFilePaths.addAll(paths);
    if (sendingFile || _fileQueueDraining) {
      addToast('已加入发送队列（${_pendingFilePaths.length} 个文件）');
      notifyListeners();
      return paths.length;
    }
    await _drainFileQueue();
    return paths.length;
  }

  Future<void> _drainFileQueue() async {
    if (_fileQueueDraining) return;
    _fileQueueDraining = true;
    try {
      while (_pendingFilePaths.isNotEmpty) {
        if (_disposed || !nativeSessionActive) {
          _pendingFilePaths.clear();
          break;
        }
        final path = _pendingFilePaths.removeAt(0);
        if (!_disposed) notifyListeners();
        await _sendFileNow(path);
      }
    } finally {
      _fileQueueDraining = false;
      if (!_disposed) notifyListeners();
    }
  }

  Future<bool> _sendFileNow(String rawPath) async {
    final path = rawPath.trim();
    if (path.isEmpty) {
      addToast('请填写待发送文件路径');
      return false;
    }
    final connection = _nativeConnection;
    if (!nativeSessionActive || connection == null || connection.isClosed) {
      addToast('当前没有可用的真实会话，无法发送文件');
      return false;
    }
    final fileId = 'f-${DateTime.now().microsecondsSinceEpoch}';
    final name = _fileNameFromPath(path);
    fileTransfers.insert(
      0,
      FileTransferEntry(
        id: fileId,
        path: path,
        name: name,
        status: 'sending',
        sentBytes: 0,
      ),
    );
    sendingFile = true;
    fileTransferPaused = false;
    _activeFileTransferId = fileId;
    notifyListeners();
    try {
      final result = await connection.sendFile(path, fileId: fileId);
      final index = fileTransfers.indexWhere((item) => item.id == fileId);
      if (index >= 0) {
        fileTransfers[index] = FileTransferEntry(
          id: result.fileId,
          path: path,
          name: result.name,
          status: 'done',
          size: result.size,
          sentBytes: result.size,
          sha256: result.sha256,
          chunksSent: result.chunksSent,
          resumedFrom: result.resumedFrom,
        );
      }
      addToast('文件已发送：${result.name}（${formatFileSize(result.size)}）');
      return true;
    } catch (error) {
      final message = '$error';
      final cancelled = message.contains('取消');
      final index = fileTransfers.indexWhere((item) => item.id == fileId);
      if (index >= 0) {
        fileTransfers[index] = FileTransferEntry(
          id: fileId,
          path: path,
          name: name,
          status: cancelled ? 'cancelled' : 'failed',
          sentBytes: fileTransfers[index].sentBytes,
          size: fileTransfers[index].size,
          chunksSent: fileTransfers[index].chunksSent,
          message: cancelled ? '已取消' : message,
        );
      }
      addToast(cancelled ? '已取消发送文件：$name' : '文件发送失败：$message');
      return false;
    } finally {
      sendingFile = false;
      fileTransferPaused = false;
      if (_activeFileTransferId == fileId) {
        _activeFileTransferId = null;
      }
      if (!_disposed) notifyListeners();
    }
  }

  /// T4.8/L11：打开系统图形文件选择器选择待发送文件；返回 null 表示取消或不可用。
  Future<String?> pickLocalFile() async {
    try {
      return await _filePicker.pickFile(title: '选择要发送的文件');
    } on MissingPluginException {
      addToast('当前平台不支持图形文件选择器，请手动输入路径');
      return null;
    } on PlatformException catch (error) {
      addToast('打开文件选择器失败：${error.message ?? error.code}');
      return null;
    }
  }

  /// T4.8/L11：取消正在进行的文件发送（接收端保留已收分片用于断点续传）。
  void cancelFileTransfer() {
    _pendingFilePaths.clear();
    final fileId = _activeFileTransferId;
    final connection = _nativeConnection;
    if (fileId == null || connection == null || !sendingFile) return;
    try {
      connection.cancelFileTransfer(fileId);
    } catch (_) {
      // 会话已关闭或传输已结束时忽略
    }
  }

  /// T4.8/L11：暂停或继续正在进行的文件发送。
  void toggleFileTransferPause() {
    final fileId = _activeFileTransferId;
    final connection = _nativeConnection;
    if (fileId == null || connection == null || !sendingFile) return;
    final next = !fileTransferPaused;
    try {
      connection.setFileTransferPaused(fileId, next);
      fileTransferPaused = next;
      notifyListeners();
      addToast(next ? '文件发送已暂停' : '文件发送已继续');
    } catch (error) {
      addToast('无法切换文件发送暂停状态：$error');
    }
  }

  void _onFileProgress(FfiSessionEvent event) {
    if (event.fileId.isEmpty) return;
    final index = fileTransfers.indexWhere(
      (item) => item.id == event.fileId && item.status == 'sending',
    );
    if (index < 0) return;
    final current = fileTransfers[index];
    final total = event.fileTotalBytes;
    final resumedFrom = event.fileChunksSent == 0 && event.fileSentBytes > 0
        ? event.fileSentBytes
        : current.resumedFrom;
    fileTransfers[index] = FileTransferEntry(
      id: current.id,
      path: current.path,
      name: current.name,
      status: current.status,
      size: total > 0 ? total : current.size,
      sentBytes: event.fileSentBytes,
      sha256: current.sha256,
      chunksSent: event.fileChunksSent,
      resumedFrom: resumedFrom,
      message: current.message,
    );
    notifyListeners();
  }

  /// T4.4：相对指针模式下按归一化位移增量移动远端指针并钳位到 0–1。
  void sendNativePointerMoveRelative(double dx, double dy) {
    final nx = (cursorX + dx).clamp(0.0, 1.0);
    final ny = (cursorY + dy).clamp(0.0, 1.0);
    sendNativePointerMove(nx, ny);
  }

  /// 切换相对/绝对指针模式；开启时重置远端指针到画面中心。
  void toggleRelativePointer() {
    relativePointer = !relativePointer;
    if (relativePointer) {
      cursorX = 0.5;
      cursorY = 0.5;
      if (nativeSessionActive) {
        sendNativePointerMove(cursorX, cursorY);
      }
    }
    notifyListeners();
    addToast(relativePointer ? '相对指针已开启：移动鼠标按位移增量控制远端' : '相对指针已关闭：恢复绝对坐标定位');
  }

  /// T4.4：向真实会话发送鼠标按键（1 左/2 中/3 右）。
  void sendNativeMouseButton(int button, bool down) {
    _sendNativeInput(
      FfiInputEvent(
        kind: 'mouse_button',
        x: cursorX,
        y: cursorY,
        button: button,
        down: down,
        dx: 0,
        dy: 0,
        keysym: 0,
      ),
    );
  }

  /// T4.4：向真实会话发送滚轮增量。
  void sendNativeWheel(double dx, double dy) {
    _sendNativeInput(
      FfiInputEvent(
        kind: 'wheel',
        x: cursorX,
        y: cursorY,
        button: 0,
        down: false,
        dx: dx,
        dy: dy,
        keysym: 0,
      ),
    );
  }

  /// T4.4：向真实会话发送键盘事件（X11 keysym）。
  void sendNativeKey(int keysym, bool down) {
    _sendNativeInput(
      FfiInputEvent(
        kind: 'key',
        x: cursorX,
        y: cursorY,
        button: 0,
        down: down,
        dx: 0,
        dy: 0,
        keysym: keysym,
      ),
    );
  }

  /// 文本输入面板单次最多发送的 Unicode 标量数（T4.4）。
  static const int maxTextInputRunes = 4096;

  /// T4.4：向真实会话发送文本（本地输入法组合后的整段文字，逐字符发送键事件）。
  ///
  /// ASCII 可打印字符按 US 布局发送（大写字母与需 Shift 的符号自动配合 Shift_L）；
  /// 非 ASCII 标量发送 X11 Unicode keysym（`0x01000000 + 码点`，含代理对/emoji）；
  /// `\n` 发送 Return、`\t` 发送 Tab，`\r` 与其它的控制字符忽略；单次最多
  /// [maxTextInputRunes] 个 Unicode 标量，超出部分截断并提示。
  int sendNativeText(String text) {
    final connection = _nativeConnection;
    if (!nativeSessionActive || connection == null || connection.isClosed) {
      return 0;
    }
    final runes = text.runes.toList(growable: false);
    final truncated = runes.length > maxTextInputRunes;
    final count = truncated ? maxTextInputRunes : runes.length;
    var sent = 0;
    for (var index = 0; index < count; index++) {
      final chords = _keyChordsForRune(runes[index]);
      if (chords.isEmpty) continue;
      var ok = true;
      for (final chord in chords) {
        for (final keysym in chord) {
          if (!_sendKeysym(keysym, true)) {
            ok = false;
            break;
          }
        }
        if (ok) {
          for (final keysym in chord.reversed) {
            if (!_sendKeysym(keysym, false)) {
              ok = false;
              break;
            }
          }
        }
        if (!ok) break;
      }
      if (!ok) break;
      sent++;
    }
    if (sent > 0) {
      addToast(truncated ? '文本过长，已发送前 $sent 个字符到远端' : '已发送 $sent 个字符到远端');
    }
    return sent;
  }

  bool _sendKeysym(int keysym, bool down) {
    return _sendNativeInput(
      FfiInputEvent(
        kind: 'key',
        x: cursorX,
        y: cursorY,
        button: 0,
        down: down,
        dx: 0,
        dy: 0,
        keysym: keysym,
      ),
    );
  }

  static List<List<int>> _keyChordsForRune(int rune) {
    if (rune == 0x0A) {
      return const [
        [0xFF0D],
      ];
    }
    if (rune == 0x09) {
      return const [
        [0xFF09],
      ];
    }
    if (rune < 0x20 || rune == 0x7F) return const [];
    if (rune < 0x80) {
      if (rune >= 0x41 && rune <= 0x5A) {
        return [
          [0xFFE1, rune + 0x20],
        ];
      }
      final shifted = _asciiShiftedKey[rune];
      if (shifted != null) {
        return [
          [0xFFE1, shifted],
        ];
      }
      return [
        [rune],
      ];
    }
    return [
      [0x01000000 + rune],
    ];
  }

  void clearConnectError() {
    if (connectError == null) return;
    connectError = null;
    notifyListeners();
  }

  /// 切换被控端显示器（T4.6）：更新诊断分辨率、重置归一化光标并提示。
  void selectMonitor(int index) {
    if (index == selectedMonitorIndex ||
        index < 0 ||
        index >= remoteMonitors.length) {
      return;
    }
    selectedMonitorIndex = index;
    if (!nativeSessionActive) {
      diagnostics = diagnostics.copyWith(
        resolution: selectedMonitor.resolution,
      );
    }
    cursorX = 0.58;
    cursorY = 0.44;
    notifyListeners();
    addToast('已切换到 ${selectedMonitor.summary}');
  }

  void cycleMonitor() {
    if (remoteMonitors.length <= 1) return;
    selectMonitor((selectedMonitorIndex + 1) % remoteMonitors.length);
  }

  /// 切换全屏会话布局（T4.6）。
  void toggleFullscreen() {
    fullscreen = !fullscreen;
    notifyListeners();
    addToast(fullscreen ? '已进入全屏模式，点击「退出全屏」恢复' : '已退出全屏模式');
  }

  /// 切换分辨率适配模式：`fit`（保持比例完整显示） / `fill`（铺满窗口）。
  void cycleFitMode() {
    fitMode = fitMode == 'fit' ? 'fill' : 'fit';
    notifyListeners();
    addToast('分辨率适配：$fitModeLabel（${selectedMonitor.resolution}）');
  }

  void openDiagnostics() {
    diagnosticsOpen = true;
    notifyListeners();
  }

  void closeDiagnostics() {
    diagnosticsOpen = false;
    notifyListeners();
  }

  void toggleDiagnostics() {
    diagnosticsOpen = !diagnosticsOpen;
    notifyListeners();
  }

  /// 发起连接：四步握手动画 → 进入远程会话（本地演示/无原生 FFI 时使用）。
  void startConnect(String name) {
    if (connecting) return;
    _cancelNativeSubscription();
    connectError = null;
    diagnosticsOpen = false;
    deviceName = name.isEmpty ? 'Windows 工作站' : name;
    connecting = true;
    connectingStep = 0;
    requestDialogOpen = false;
    selectedMonitorIndex = 0;
    fullscreen = false;
    relativePointer = false;
    fileTransfers.clear();
    sendingFile = false;
    fileTransferPaused = false;
    _activeFileTransferId = null;
    nativeSessionActive = false;
    nativeFrameBytes = null;
    nativeSasCode = null;
    nativePeerTrusted = false;
    nativeStatusMessage = null;
    nativeFrameWidth = null;
    nativeFrameHeight = null;
    nativeFrameSeq = 0;
    _nativeIpFamily = null;
    _nativePreferredAddress = null;
    _connectTimer?.cancel();
    _finishTimer?.cancel();
    notifyListeners();

    _connectTimer = Timer.periodic(const Duration(milliseconds: 430), (timer) {
      if (!connecting) {
        timer.cancel();
        return;
      }
      connectingStep++;
      notifyListeners();
      if (connectingStep >= 4) {
        timer.cancel();
        _finishTimer = Timer(const Duration(milliseconds: 380), () {
          if (!connecting) return;
          connecting = false;
          connectingStep = 0;
          _rememberRecentConnection();
          view = PcView.session;
          cursorX = 0.58;
          cursorY = 0.44;
          _startDiagnostics();
          notifyListeners();
          addToast('已通过 P2P 直连 $deviceName · 12 ms');
        });
      }
    });
  }

  void disconnect() {
    _cancelNativeSubscription();
    _connectTimer?.cancel();
    _finishTimer?.cancel();
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    reconnecting = false;
    reconnectAttempt = 0;
    _lastConnectRequest = null;
    _stopClipboardSync();
    _stopDiagnostics();
    _recordHistory();
    connecting = false;
    connectingStep = 0;
    diagnosticsOpen = false;
    connectError = null;
    directBusy = false;
    directPrompt = null;
    directResolution = null;
    activeDirect = null;
    _pendingDirectCode = null;
    fullscreen = false;
    selectedMonitorIndex = 0;
    relativePointer = false;
    fileTransfers.clear();
    sendingFile = false;
    fileTransferPaused = false;
    _activeFileTransferId = null;
    nativeSessionActive = false;
    nativeFrameBytes = null;
    nativeFrameFormat = 'jpeg';
    nativeFrameSeq = 0;
    nativeFrameWidth = null;
    nativeFrameHeight = null;
    nativeSasCode = null;
    nativePeerTrusted = false;
    nativeStatusMessage = null;
    _nativeIpFamily = null;
    _nativePreferredAddress = null;
    view = PcView.devices;
    notifyListeners();
    addToast('会话已断开');
  }

  void _startDiagnostics() {
    _statsTimer?.cancel();
    _sessionStartedAt = DateTime.now();
    _statsTick = 0;
    final direct = activeDirect;
    diagnostics = SessionDiagnostics.preview.copyWith(
      resolution: selectedMonitor.resolution,
      ipFamily: direct?.resolution.ipFamilyLabel,
      remoteCandidate: direct?.resolution.preferredAddress,
    );
    _statsTimer = Timer.periodic(const Duration(seconds: 1), (_) {
      if (_disposed) return;
      _statsTick++;
      final tick = _statsTick;
      const rttDeltas = [-2, -1, 0, 1, 2];
      final rtt = (12 + rttDeltas[tick % rttDeltas.length]).clamp(6, 60);
      final bitrate = 4200 + (tick % 7) * 80;
      final fps = tick % 10 == 9 ? 59 : 60;
      final loss = tick % 17 == 0 ? 0.2 : 0.0;
      diagnostics = diagnostics.copyWith(
        rttMs: rtt,
        bitrateKbps: bitrate,
        fps: fps,
        lossPercent: loss,
      );
      notifyListeners();
    });
  }

  void _stopDiagnostics() {
    _statsTimer?.cancel();
    _statsTimer = null;
  }

  /// 记录最近成功连接的地址/显示名；连接码永远不持久化。
  void _rememberRecentConnection() {
    final address = deviceCode.trim();
    if (address.isEmpty) return;
    if (!remember) return;
    recentConnections.removeWhere((item) => item.address == address);
    recentConnections.insert(
      0,
      RecentConnection(
        name: deviceName,
        address: address,
        lastConnectedAt: DateTime.now(),
      ),
    );
    if (recentConnections.length > 8) {
      recentConnections.removeRange(8, recentConnections.length);
    }
    final store = recentStore;
    if (store != null) {
      unawaited(store.save(recentConnections));
    }
  }

  Future<void> _loadRecentConnections() async {
    final store = recentStore;
    if (store == null) return;
    final stored = await store.load();
    if (stored.isEmpty) return;
    final current = recentConnections;
    recentConnections = <RecentConnection>[
      ...current,
      ...stored.where(
        (item) => !current.any((existing) => existing.address == item.address),
      ),
    ].take(8).toList();
    notifyListeners();
  }

  /// 清空本机最近连接（同时更新持久化文件；不保存连接码）。
  void clearRecentConnections() {
    if (recentConnections.isEmpty) return;
    recentConnections.clear();
    final store = recentStore;
    if (store != null) {
      unawaited(store.save(recentConnections));
    }
    addToast('最近连接已清空');
    notifyListeners();
  }

  /// 删除单条最近连接（同时更新持久化文件）。
  void removeRecentConnection(RecentConnection connection) {
    if (!recentConnections.remove(connection)) return;
    final store = recentStore;
    if (store != null) {
      unawaited(store.save(recentConnections));
    }
    notifyListeners();
  }

  void _recordHistory() {
    final startedAt = _sessionStartedAt;
    if (startedAt == null) return;
    final elapsed = DateTime.now().difference(startedAt);
    final minutes = elapsed.inMinutes;
    final seconds = (elapsed.inSeconds % 60).toString().padLeft(2, '0');
    final os = _guessOs(deviceName);
    history.insert(
      0,
      HistoryEntry(
        name: deviceName,
        id: deviceCode,
        os: os,
        date: '刚刚',
        duration: '$minutes 分 $seconds 秒',
        latency: '${diagnostics.rttMs} ms',
        status: '已结束',
        recordedAt: DateTime.now(),
      ),
    );
    if (history.length > 20) {
      history.removeRange(20, history.length);
    }
    final store = historyStore;
    if (store != null) {
      unawaited(store.save(history));
    }
    _sessionStartedAt = null;
  }

  Future<void> _loadHistory() async {
    final store = historyStore;
    if (store == null) return;
    final stored = await store.load();
    if (stored.isEmpty) return;
    final current = history;
    history = <HistoryEntry>[
      ...current,
      ...stored.where(
        (item) => !current.any(
          (existing) =>
              existing.id == item.id &&
              existing.recordedAt == item.recordedAt,
        ),
      ),
    ].take(20).toList();
    notifyListeners();
  }

  Future<void> _loadSettings() async {
    final store = settingsStore;
    if (store == null) return;
    final loaded = await store.load();
    if (loaded == null) return;
    remember = loaded.remember;
    autoReconnect = loaded.autoReconnect;
    clipboard = loaded.clipboard;
    audio = loaded.audio;
    audioMuted = loaded.audioMuted;
    audioVolume = loaded.audioVolume;
    quality = loaded.quality;
    fps = loaded.fps;
    decode = loaded.decode;
    hardware = loaded.hardware;
    notifyListeners();
  }

  void _persistSettings() {
    final store = settingsStore;
    if (store == null) return;
    unawaited(
      store.save(
        DesktopSettings(
          remember: remember,
          autoReconnect: autoReconnect,
          clipboard: clipboard,
          audio: audio,
          audioMuted: audioMuted,
          audioVolume: audioVolume,
          quality: quality,
          fps: fps,
          decode: decode,
          hardware: hardware,
        ),
      ),
    );
  }

  /// 恢复本机偏好默认值（不删除最近连接/历史）。
  void resetSettings() {
    remember = true;
    autoReconnect = true;
    clipboard = true;
    audio = false;
    audioMuted = false;
    audioVolume = 100;
    quality = 'balanced';
    fps = '60';
    decode = 'auto';
    hardware = true;
    _persistSettings();
    addToast('本机设置已恢复默认值');
    notifyListeners();
  }

  /// 清空本机会话历史（同时更新持久化文件）。
  void clearHistory() {
    if (history.isEmpty) return;
    history.clear();
    final store = historyStore;
    if (store != null) {
      unawaited(store.save(history));
    }
    addToast('会话历史已清空');
    notifyListeners();
  }

  /// 删除单条会话历史（同时更新持久化文件）。
  void removeHistoryEntry(HistoryEntry entry) {
    if (!history.remove(entry)) return;
    final store = historyStore;
    if (store != null) {
      unawaited(store.save(history));
    }
    notifyListeners();
  }

  String _guessOs(String name) {
    final lower = name.toLowerCase();
    if (lower.contains('ubuntu') ||
        lower.contains('linux') ||
        lower.contains('debian')) {
      return 'linux';
    }
    if (lower.contains('imac') || lower.contains('mac')) {
      return 'mac';
    }
    return 'win';
  }

  void setHostAllowed(bool value) {
    hostAllowed = value;
    notifyListeners();
    addToast(value ? '已恢复允许被控' : '已暂停被控，拒绝新连接');
  }

  void updateCursor(double x, double y) {
    cursorX = x.clamp(0.0, 1.0);
    cursorY = y.clamp(0.0, 1.0);
    notifyListeners();
  }

  /// 复制文本到剪贴板；[toastText] 可自定义提示，避免把长连接码直接显示在 Toast 中。
  void copyText(String text, {String? toastText}) {
    unawaited(_writeClipboard(text));
    addToast(toastText ?? '已复制：$text');
  }

  void addToast(String message) {
    final toast = ToastMessage(id: ++_toastSeq, text: message);
    toasts.add(toast);
    if (toasts.length > 4) {
      toasts.removeAt(0);
    }
    notifyListeners();
    Timer(const Duration(milliseconds: 2200), () {
      if (_disposed) return;
      toasts.removeWhere((item) => item.id == toast.id);
      notifyListeners();
    });
  }

  @override
  void dispose() {
    _disposed = true;
    _nativeEvents?.cancel();
    _nativeEvents = null;
    final connection = _nativeConnection;
    _nativeConnection = null;
    if (connection != null) {
      unawaited(connection.close());
    }
    _connectTimer?.cancel();
    _finishTimer?.cancel();
    _statsTimer?.cancel();
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    _lastConnectRequest = null;
    _stopHostStatePolling();
    _stopClipboardSync();
    super.dispose();
  }
}
