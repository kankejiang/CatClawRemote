import 'dart:async';
import 'dart:convert';
import 'dart:io';

/// 信令地址解析结果：支持局域网 `ws://主机:端口/ws`（默认 8080）与公网 `wss://`（默认 8443）。
class DirectEndpoint {
  const DirectEndpoint({
    this.scheme = 'ws',
    required this.host,
    required this.port,
    required this.path,
  });

  final String scheme;
  final String host;
  final int port;
  final String path;

  static const int defaultWsPort = 8080;
  static const int defaultWssPort = 8443;

  bool get isSecure => scheme == 'wss';

  /// 解析用户输入的 IP、域名（含 DDNS）或完整 ws/wss 地址；非法输入抛出带中文说明的 [FormatException]。
  static DirectEndpoint parse(String input) {
    var raw = input.trim();
    if (raw.isEmpty) {
      throw const FormatException('请输入被控电脑的 IP 或域名（例如 10.0.0.110 或 pc.example.com）');
    }
    final schemeIndex = raw.indexOf('://');
    if (schemeIndex >= 0) {
      final scheme = raw.substring(0, schemeIndex).toLowerCase();
      if (scheme != 'ws' && scheme != 'wss') {
        throw FormatException('地址仅支持 ws://（局域网）或 wss://（TLS 直连），不支持 $scheme://');
      }
    } else {
      // 裸 IPv6 字面量没有方括号时先补方括号；带端口请使用 [addr]:port。
      final looksBareIpv6 = raw.contains(':') &&
          !raw.startsWith('[') &&
          raw.split(':').length > 2;
      raw = 'ws://${looksBareIpv6 ? '[$raw]' : raw}';
    }
    final uri = Uri.tryParse(raw);
    if (uri == null || uri.host.isEmpty) {
      throw const FormatException('地址格式无效（示例：10.0.0.110 或 wss://desktop.example.test:8443/ws）');
    }
    if (uri.userInfo.isNotEmpty) {
      throw const FormatException('地址不支持用户名或密码');
    }
    if (uri.hasQuery || uri.hasFragment) {
      throw const FormatException('地址不支持查询参数或片段');
    }
    final host = uri.host;
    if (host.contains(RegExp(r'\s')) || host.contains('!')) {
      throw const FormatException('主机名或 IP 格式无效');
    }
    final isIp = InternetAddress.tryParse(host) != null;
    if (!isIp &&
        !RegExp(r'^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?)*$')
            .hasMatch(host)) {
      throw const FormatException('主机名或 IP 格式无效（示例：pc.example.com 或 10.0.0.110）');
    }
    final scheme = uri.scheme.toLowerCase();
    final fallbackPort = scheme == 'wss' ? defaultWssPort : defaultWsPort;
    final port = uri.hasPort ? uri.port : fallbackPort;
    if (port <= 0 || port > 65535) {
      throw const FormatException('端口无效：需在 1–65535 之间');
    }
    var path = uri.path.isEmpty ? '/ws' : uri.path;
    if (!path.startsWith('/')) {
      path = '/$path';
    }
    return DirectEndpoint(scheme: scheme, host: host, port: port, path: path);
  }

  bool get isIpLiteral => InternetAddress.tryParse(host) != null;

  String get _bracketedHost => host.contains(':') ? '[$host]' : host;

  /// 完整信令地址。
  String get url => '$scheme://$_bracketedHost:$port$path';

  /// TOFU 信任记录键（`host:port`，IPv6 使用方括号）；仅 wss 使用。
  String get hostKey => '$_bracketedHost:$port';

  /// 界面展示的主机地址（默认端口省略端口号）。
  String get displayAddress {
    final defaultForScheme = isSecure ? defaultWssPort : defaultWsPort;
    return port == defaultForScheme ? _bracketedHost : '$_bracketedHost:$port';
  }
}

/// DNS 查询函数（可注入测试替身）。
typedef HostLookup = Future<List<InternetAddress>> Function(String host);

Future<List<InternetAddress>> systemHostLookup(String host) {
  return InternetAddress.lookup(host, type: InternetAddressType.any);
}

/// A/AAAA 解析结果（过滤 IPv6 链路本地地址并去重）。
class HostResolution {
  const HostResolution({
    required this.host,
    required this.ipv4,
    required this.ipv6,
  });

  final String host;
  final List<String> ipv4;
  final List<String> ipv6;

  static Future<HostResolution> resolve(
    DirectEndpoint endpoint, {
    HostLookup? lookup,
  }) async {
    final literal = InternetAddress.tryParse(endpoint.host);
    if (literal != null) {
      final address = literal.address;
      return HostResolution(
        host: endpoint.host,
        ipv4: literal.type == InternetAddressType.IPv4 ? [address] : const [],
        ipv6: literal.type == InternetAddressType.IPv6 ? [address] : const [],
      );
    }
    final resolver = lookup ?? systemHostLookup;
    List<InternetAddress> addresses;
    try {
      addresses = await resolver(endpoint.host).timeout(const Duration(seconds: 4));
    } on TimeoutException {
      throw FormatException('DNS 解析超时：${endpoint.host}');
    } catch (error) {
      throw FormatException('DNS 解析失败：${endpoint.host}（$error）');
    }
    final ipv4 = <String>[];
    final ipv6 = <String>[];
    for (final address in addresses) {
      final value = address.address;
      if (address.type == InternetAddressType.IPv4) {
        if (!ipv4.contains(value)) ipv4.add(value);
      } else {
        if (value.toLowerCase().startsWith('fe80:')) continue;
        if (!ipv6.contains(value)) ipv6.add(value);
      }
    }
    if (ipv4.isEmpty && ipv6.isEmpty) {
      throw FormatException('DNS 解析失败：${endpoint.host} 未找到 A/AAAA 记录');
    }
    return HostResolution(host: endpoint.host, ipv4: ipv4, ipv6: ipv6);
  }

  String get ipv4Label => ipv4.isEmpty ? 'A 无' : 'A ${ipv4.join(', ')}';

  String get ipv6Label => ipv6.isEmpty ? 'AAAA 无' : 'AAAA ${ipv6.join(', ')}';

  String get summary => '解析结果 · $ipv4Label · $ipv6Label';

  String get ipFamilyLabel {
    if (ipv4.isNotEmpty && ipv6.isNotEmpty) return 'IPv4 + IPv6 双栈';
    if (ipv4.isNotEmpty) return 'IPv4';
    if (ipv6.isNotEmpty) return 'IPv6';
    return '未知';
  }

  /// 用于会话诊断展示的首选远端地址。
  String get preferredAddress =>
      ipv4.isNotEmpty ? ipv4.first : (ipv6.isNotEmpty ? ipv6.first : host);
}

/// 证书指纹探测函数（返回十六进制 SHA-256，可注入测试替身）。
typedef CertificateProbe = Future<String> Function(DirectEndpoint endpoint);

/// 通过只读 TLS 握手获取叶证书并计算 SHA-256 指纹（不发送应用数据）。
Future<String> probeCertificateFingerprint(DirectEndpoint endpoint) async {
  SecureSocket? socket;
  try {
    socket = await SecureSocket.connect(
      endpoint.host,
      endpoint.port,
      onBadCertificate: (_) => true,
    ).timeout(const Duration(seconds: 5));
  } on TimeoutException {
    throw FormatException('证书指纹探测超时：${endpoint.host}:${endpoint.port}');
  } catch (error) {
    throw FormatException('证书指纹探测失败：${endpoint.host}:${endpoint.port}（$error）');
  }
  try {
    final certificate = socket.peerCertificate;
    if (certificate == null) {
      throw const FormatException('证书指纹探测失败：未获取到对端证书');
    }
    return sha256Hex(certificate.der);
  } finally {
    socket.destroy();
  }
}

/// 规范化证书指纹：接受大写、冒号/空格/连字符分隔，返回 64 位小写十六进制。
String normalizeFingerprint(String raw) {
  final cleaned = raw
      .trim()
      .toLowerCase()
      .replaceAll(RegExp(r'[\s:\-]'), '');
  if (cleaned.length != 64 || !RegExp(r'^[0-9a-f]{64}$').hasMatch(cleaned)) {
    throw const FormatException('证书指纹应为 64 位十六进制 SHA-256');
  }
  return cleaned;
}

/// 将 64 位十六进制指纹按每 8 位分组，默认每行 4 组（便于逐位核对）。
List<String> fingerprintRows(String raw, {int groupsPerRow = 4}) {
  final normalized = normalizeFingerprint(raw);
  final groups = <String>[
    for (var i = 0; i < normalized.length; i += 8)
      normalized.substring(i, i + 8),
  ];
  final rows = <String>[];
  for (var i = 0; i < groups.length; i += groupsPerRow) {
    final end = (i + groupsPerRow).clamp(0, groups.length);
    rows.add(groups.sublist(i, end).join(' '));
  }
  return rows;
}

/// TOFU 判定结果。
enum TofuStatus { firstSeen, trusted, mismatch }

TofuStatus evaluateTofu({
  required Map<String, String> trusted,
  required String hostKey,
  required String fingerprint,
}) {
  final normalized = normalizeFingerprint(fingerprint);
  final existing = trusted[hostKey];
  if (existing == null) return TofuStatus.firstSeen;
  final normalizedExisting = existing.trim().toLowerCase();
  return normalizedExisting == normalized
      ? TofuStatus.trusted
      : TofuStatus.mismatch;
}

/// 直连主机证书信任（TOFU）记录存储接口（T4.7）。
abstract class DirectTrustStore {
  Map<String, String> load();

  void save(Map<String, String> trusted);
}

/// 进程内存 TOFU 存储（测试或无法确定用户数据目录时使用）。
class MemoryDirectTrustStore implements DirectTrustStore {
  MemoryDirectTrustStore([Map<String, String>? initial])
    : _trusted = {...?initial};

  final Map<String, String> _trusted;

  @override
  Map<String, String> load() => Map<String, String>.of(_trusted);

  @override
  void save(Map<String, String> trusted) {
    _trusted
      ..clear()
      ..addAll(trusted);
  }
}

/// JSON 文件 TOFU 存储：`{"version":1,"hosts":{"host:port":"<64位SHA-256>"}}`。
///
/// 文件损坏或条目指纹非法时按「未信任」处理（fail-closed），下次连接重新要求确认；
/// 写入经临时文件 + 原子重命名，避免半写导致记录损坏。
class FileDirectTrustStore implements DirectTrustStore {
  FileDirectTrustStore(this.path);

  final String path;

  @override
  Map<String, String> load() {
    final file = File(path);
    try {
      if (!file.existsSync()) return {};
      final decoded = jsonDecode(file.readAsStringSync());
      if (decoded is! Map) return {};
      final hosts = decoded['hosts'];
      if (hosts is! Map) return {};
      final trusted = <String, String>{};
      hosts.forEach((key, value) {
        if (key is! String || value is! String) return;
        final hostKey = key.trim();
        if (hostKey.isEmpty) return;
        try {
          trusted[hostKey] = normalizeFingerprint(value);
        } on FormatException {
          // 忽略非法条目：视为未信任，下次连接重新确认。
        }
      });
      return trusted;
    } on FileSystemException {
      return {};
    } on FormatException {
      return {};
    }
  }

  @override
  void save(Map<String, String> trusted) {
    final normalized = <String, String>{};
    trusted.forEach((key, value) {
      try {
        normalized[key] = normalizeFingerprint(value);
      } on FormatException {
        // 非法指纹不写入持久化记录。
      }
    });
    final file = File(path);
    final parent = file.parent;
    if (!parent.existsSync()) {
      parent.createSync(recursive: true);
    }
    final payload = jsonEncode(<String, Object>{
      'version': 1,
      'hosts': normalized,
    });
    final temp = File('$path.tmp');
    temp.writeAsStringSync(payload, flush: true);
    try {
      temp.renameSync(path);
    } on FileSystemException {
      // 少数平台不允许重命名覆盖现有文件，回退为直接写入。
      file.writeAsStringSync(payload, flush: true);
      if (temp.existsSync()) {
        temp.deleteSync();
      }
    }
  }
}

/// 平台默认 TOFU 信任文件路径；无法确定用户数据目录时返回 `null`。
String? defaultDirectTrustFilePath() {
  final env = Platform.environment;
  String join(String base, List<String> parts) =>
      [base, ...parts].join(Platform.pathSeparator);

  if (Platform.isWindows) {
    final base = env['LOCALAPPDATA'] ?? env['APPDATA'];
    if (base == null || base.isEmpty) return null;
    return join(base, const ['CatClawRemote', 'direct-trust.json']);
  }
  if (Platform.isMacOS) {
    final home = env['HOME'];
    if (home == null || home.isEmpty) return null;
    return join(home, const [
      'Library',
      'Application Support',
      'CatClawRemote',
      'direct-trust.json',
    ]);
  }
  final xdg = env['XDG_CONFIG_HOME'];
  if (xdg != null && xdg.isNotEmpty) {
    return join(xdg, const ['catclaw-remote', 'direct-trust.json']);
  }
  final home = env['HOME'];
  if (home == null || home.isEmpty) return null;
  return join(home, const ['.config', 'catclaw-remote', 'direct-trust.json']);
}

/// 平台默认 TOFU 存储；无法确定路径时回退为内存存储。
DirectTrustStore defaultDirectTrustStore() {
  final path = defaultDirectTrustFilePath();
  return path == null ? MemoryDirectTrustStore() : FileDirectTrustStore(path);
}

/// 已确认/已连接直连会话信息（用于诊断与会话展示）。
class DirectSessionInfo {
  const DirectSessionInfo({
    required this.endpoint,
    required this.resolution,
    required this.fingerprint,
  });

  final DirectEndpoint endpoint;
  final HostResolution resolution;
  final String fingerprint;
}

enum DirectPromptKind { confirm, mismatch }

/// 证书指纹确认/变化拒绝弹窗模型（T4.7）。
class DirectPrompt {
  const DirectPrompt({
    required this.kind,
    required this.endpoint,
    required this.resolution,
    required this.fingerprint,
    this.expectedFingerprint,
  });

  final DirectPromptKind kind;
  final DirectEndpoint endpoint;
  final HostResolution resolution;
  final String fingerprint;
  final String? expectedFingerprint;
}

/// 纯 Dart SHA-256（FIPS 180-4），用于计算叶证书 DER 的指纹，避免引入额外依赖。
String sha256Hex(List<int> data) {
  const k = <int>[
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1,
    0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
  ];
  final bitLength = data.length * 8;
  final bytes = <int>[...data, 0x80];
  while (bytes.length % 64 != 56) {
    bytes.add(0);
  }
  final high = (bitLength ~/ 0x100000000) & 0xffffffff;
  final low = bitLength & 0xffffffff;
  for (var shift = 24; shift >= 0; shift -= 8) {
    bytes.add((high >> shift) & 0xff);
  }
  for (var shift = 24; shift >= 0; shift -= 8) {
    bytes.add((low >> shift) & 0xff);
  }
  var h0 = 0x6a09e667;
  var h1 = 0xbb67ae85;
  var h2 = 0x3c6ef372;
  var h3 = 0xa54ff53a;
  var h4 = 0x510e527f;
  var h5 = 0x9b05688c;
  var h6 = 0x1f83d9ab;
  var h7 = 0x5be0cd19;
  int rotr(int x, int n) =>
      (((x & 0xffffffff) >> n) | (((x & 0xffffffff) << (32 - n)) & 0xffffffff)) &
      0xffffffff;
  for (var offset = 0; offset < bytes.length; offset += 64) {
    final w = List<int>.filled(64, 0);
    for (var i = 0; i < 16; i++) {
      final j = offset + i * 4;
      w[i] = ((bytes[j] << 24) |
              (bytes[j + 1] << 16) |
              (bytes[j + 2] << 8) |
              bytes[j + 3]) &
          0xffffffff;
    }
    for (var i = 16; i < 64; i++) {
      final s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >> 3);
      final s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) & 0xffffffff;
    }
    var a = h0;
    var b = h1;
    var c = h2;
    var d = h3;
    var e = h4;
    var f = h5;
    var g = h6;
    var h = h7;
    for (var i = 0; i < 64; i++) {
      final s1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
      final ch = (e & f) ^ ((~e & 0xffffffff) & g);
      final temp1 = (h + s1 + ch + k[i] + w[i]) & 0xffffffff;
      final s0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
      final maj = (a & b) ^ (a & c) ^ (b & c);
      final temp2 = (s0 + maj) & 0xffffffff;
      h = g;
      g = f;
      f = e;
      e = (d + temp1) & 0xffffffff;
      d = c;
      c = b;
      b = a;
      a = (temp1 + temp2) & 0xffffffff;
    }
    h0 = (h0 + a) & 0xffffffff;
    h1 = (h1 + b) & 0xffffffff;
    h2 = (h2 + c) & 0xffffffff;
    h3 = (h3 + d) & 0xffffffff;
    h4 = (h4 + e) & 0xffffffff;
    h5 = (h5 + f) & 0xffffffff;
    h6 = (h6 + g) & 0xffffffff;
    h7 = (h7 + h) & 0xffffffff;
  }
  final output = StringBuffer();
  for (final word in [h0, h1, h2, h3, h4, h5, h6, h7]) {
    output.write(word.toRadixString(16).padLeft(8, '0'));
  }
  return output.toString();
}
