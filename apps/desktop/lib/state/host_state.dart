import 'dart:convert';
import 'dart:io';

/// 被控端实时状态文件版本（与 Rust `mz_core::host_state::HOST_STATE_VERSION` 保持一致）。
const int hostStateVersion = 1;

/// 永久连接码前缀：含设备信息的 AES-256-GCM 加密长令牌。
const String permanentCodePrefix = 'MZP1.';

/// 主控端可接受的最长连接码长度。
const int maxConnectionCodeLength = 512;

/// 临时连接码固定为 6 位数字。
const int temporaryCodeLength = 6;

/// 被控端启动后发布的实时连接状态（来自本机 `host-state.json`）。
class HostRuntimeState {
  const HostRuntimeState({
    required this.version,
    required this.pid,
    required this.deviceId,
    required this.name,
    required this.platform,
    required this.lanWsUrl,
    required this.permanentCode,
    required this.temporaryCode,
    required this.startedAtMs,
    this.directWsUrl,
    this.tlsFingerprint,
  });

  final int version;
  final int pid;
  final String deviceId;
  final String name;
  final String platform;
  final String lanWsUrl;
  final String? directWsUrl;
  final String? tlsFingerprint;

  /// `MZP1.` 开头的加密永久连接码。
  final String permanentCode;

  /// 本次被控端启动随机生成的 6 位临时连接码。
  final String temporaryCode;
  final int startedAtMs;

  static HostRuntimeState? tryParse(Map<String, dynamic> json) {
    final version = (json['version'] as num?)?.toInt();
    final pid = (json['pid'] as num?)?.toInt();
    final deviceId = json['device_id'];
    final name = json['name'];
    final platform = json['platform'];
    final lanWsUrl = json['lan_ws_url'];
    final permanentCode = json['permanent_code'];
    final temporaryCode = json['temporary_code'];
    if (version == null ||
        version != hostStateVersion ||
        pid == null ||
        pid <= 0 ||
        deviceId is! String ||
        deviceId.isEmpty ||
        name is! String ||
        platform is! String ||
        lanWsUrl is! String ||
        permanentCode is! String ||
        permanentCode.isEmpty ||
        temporaryCode is! String ||
        temporaryCode.isEmpty) {
      return null;
    }
    final direct = json['direct_ws_url'];
    final fingerprint = json['tls_fingerprint'];
    return HostRuntimeState(
      version: version,
      pid: pid,
      deviceId: deviceId,
      name: name,
      platform: platform,
      lanWsUrl: lanWsUrl,
      directWsUrl: direct is String && direct.isNotEmpty ? direct : null,
      tlsFingerprint: fingerprint is String && fingerprint.isNotEmpty
          ? fingerprint
          : null,
      permanentCode: permanentCode,
      temporaryCode: temporaryCode,
      startedAtMs: (json['started_at_ms'] as num?)?.toInt() ?? 0,
    );
  }

  /// 状态是否完整可用：永久码需符合 `MZP1.` 长令牌结构，临时码需为 6 位数字。
  bool get isValid =>
      version == hostStateVersion &&
      pid > 0 &&
      deviceId.isNotEmpty &&
      isPermanentConnectionCode(permanentCode) &&
      isTemporaryConnectionCode(temporaryCode);

  String get platformLabel => switch (platform.toLowerCase()) {
    'windows' => 'Windows',
    'linux' => 'Linux',
    'android' => 'Android',
    'macos' => 'macOS',
    _ => platform,
  };

  @override
  bool operator ==(Object other) {
    return other is HostRuntimeState &&
        other.version == version &&
        other.pid == pid &&
        other.deviceId == deviceId &&
        other.name == name &&
        other.platform == platform &&
        other.lanWsUrl == lanWsUrl &&
        other.directWsUrl == directWsUrl &&
        other.tlsFingerprint == tlsFingerprint &&
        other.permanentCode == permanentCode &&
        other.temporaryCode == temporaryCode &&
        other.startedAtMs == startedAtMs;
  }

  @override
  int get hashCode => Object.hash(
    version,
    pid,
    deviceId,
    name,
    platform,
    lanWsUrl,
    directWsUrl,
    tlsFingerprint,
    permanentCode,
    temporaryCode,
    startedAtMs,
  );

  @override
  String toString() =>
      'HostRuntimeState(pid: $pid, deviceId: $deviceId, name: $name)';
}

/// 临时连接码：6 位 ASCII 数字。
bool isTemporaryConnectionCode(String code) =>
    code.length == temporaryCodeLength && RegExp(r'^\d{6}$').hasMatch(code);

/// 永久连接码结构预检：`MZP1.` 前缀 + 合法 base64url 数据且长度达到密文最小长度。
///
/// 只做格式校验，不验证认证标签；真正的解密与设备身份校验在被控端完成。
bool isPermanentConnectionCode(String code) {
  if (code.length > maxConnectionCodeLength ||
      !code.startsWith(permanentCodePrefix)) {
    return false;
  }
  final payload = code.substring(permanentCodePrefix.length);
  if (payload.isEmpty || !RegExp(r'^[A-Za-z0-9_-]+$').hasMatch(payload)) {
    return false;
  }
  try {
    // 与 Rust 端一致：nonce(12) + version(1) + issued_at(8) + 设备码长度(1) +
    // 设备码 + 设备名长度(2) + 设备名 + secret(16) + GCM tag(16)，最短密文 > 56 字节。
    final blob = base64Url.decode(base64Url.normalize(payload));
    return blob.length > 56;
  } on FormatException {
    return false;
  }
}

/// 校验主控端输入的连接码：6 位临时连接码或 `MZP1.` 加密永久连接码。
String? validateConnectionCode(String raw) {
  final code = raw.trim();
  if (code.isEmpty) {
    return '请输入连接码（6 位临时连接码或 MZP1. 开头的永久连接码）';
  }
  if (isTemporaryConnectionCode(code)) return null;
  if (isPermanentConnectionCode(code)) return null;
  if (code.startsWith(permanentCodePrefix)) {
    return '永久连接码格式无效，应为 MZP1. 开头的加密长令牌';
  }
  if (code.length > maxConnectionCodeLength) {
    return '连接码过长（最多 $maxConnectionCodeLength 个字符）';
  }
  return '连接码应为 6 位数字，或 MZP1. 开头的加密永久连接码';
}

/// 默认被控状态文件路径（与 Rust `default_host_state_path` 保持一致）：
/// 环境变量 `CATCLAW_HOST_STATE_FILE` 优先；Windows 为
/// `%LOCALAPPDATA%\\CatClawRemote\\host-state.json`；Linux 为
/// `$XDG_CONFIG_HOME/catclaw-remote/host-state.json` 或 `~/.config/catclaw-remote/host-state.json`。
String defaultHostStatePath() {
  final override = Platform.environment['CATCLAW_HOST_STATE_FILE']?.trim();
  if (override != null && override.isNotEmpty) return override;
  if (Platform.isWindows) {
    final local = Platform.environment['LOCALAPPDATA']?.trim();
    if (local != null && local.isNotEmpty) {
      return '$local${Platform.pathSeparator}CatClawRemote${Platform.pathSeparator}host-state.json';
    }
  }
  final xdg = Platform.environment['XDG_CONFIG_HOME']?.trim();
  if (xdg != null && xdg.isNotEmpty) {
    return '$xdg${Platform.pathSeparator}catclaw-remote${Platform.pathSeparator}host-state.json';
  }
  final home =
      Platform.environment['HOME']?.trim() ??
      Platform.environment['USERPROFILE']?.trim();
  if (home != null && home.isNotEmpty) {
    return '$home${Platform.pathSeparator}.config${Platform.pathSeparator}catclaw-remote${Platform.pathSeparator}host-state.json';
  }
  return '.catclaw-host-state.json';
}

/// 读取指定路径的被控状态文件；不存在、损坏或字段不合法时返回 `null`。
Future<HostRuntimeState?> readHostStateAt(String path) async {
  try {
    final raw = await File(path).readAsString();
    final decoded = jsonDecode(raw);
    if (decoded is! Map<String, dynamic>) return null;
    final state = HostRuntimeState.tryParse(decoded);
    if (state == null || !state.isValid) return null;
    return state;
  } catch (_) {
    return null;
  }
}

/// 读取默认路径的被控状态文件。
Future<HostRuntimeState?> readDefaultHostState() =>
    readHostStateAt(defaultHostStatePath());
