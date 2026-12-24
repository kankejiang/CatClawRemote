/// PC 端会话诊断数据模型（T4.5）：RTT、码率、路径、ICE 候选与排查提示。
///
/// 当前由前端模拟统计更新；接入 Rust FFI 后由 `session.stats` / WebRTC 统计替换。
class SessionDiagnostics {
  const SessionDiagnostics({
    required this.rttMs,
    required this.bitrateKbps,
    required this.fps,
    required this.lossPercent,
    required this.path,
    required this.transport,
    required this.localCandidate,
    required this.remoteCandidate,
    required this.ipFamily,
    required this.codec,
    required this.resolution,
    required this.reconnectCount,
    required this.signalReachable,
    required this.encrypted,
    required this.iceGatheringDone,
    required this.natType,
  });

  final int rttMs;
  final int bitrateKbps;
  final int fps;
  final double lossPercent;
  final String path;
  final String transport;
  final String localCandidate;
  final String remoteCandidate;
  final String ipFamily;
  final String codec;
  final String resolution;
  final int reconnectCount;
  final bool signalReachable;
  final bool encrypted;
  final bool iceGatheringDone;
  final String natType;

  /// 未建立会话时的预览值（连接诊断弹窗展示）。
  static const preview = SessionDiagnostics(
    rttMs: 12,
    bitrateKbps: 4200,
    fps: 60,
    lossPercent: 0.0,
    path: 'P2P 直连',
    transport: 'UDP',
    localCandidate: '192.168.1.20:51822',
    remoteCandidate: '10.0.0.108:49812',
    ipFamily: 'IPv4 + IPv6 双栈',
    codec: 'H.264 · 硬件解码',
    resolution: '1920×1080',
    reconnectCount: 0,
    signalReachable: true,
    encrypted: true,
    iceGatheringDone: true,
    natType: '端口受限锥形（NAT4）',
  );

  bool get isP2p => path.contains('P2P');

  SessionDiagnostics copyWith({
    int? rttMs,
    int? bitrateKbps,
    int? fps,
    double? lossPercent,
    String? path,
    String? transport,
    String? localCandidate,
    String? remoteCandidate,
    String? ipFamily,
    String? codec,
    String? resolution,
    int? reconnectCount,
    bool? signalReachable,
    bool? encrypted,
    bool? iceGatheringDone,
    String? natType,
  }) {
    return SessionDiagnostics(
      rttMs: rttMs ?? this.rttMs,
      bitrateKbps: bitrateKbps ?? this.bitrateKbps,
      fps: fps ?? this.fps,
      lossPercent: lossPercent ?? this.lossPercent,
      path: path ?? this.path,
      transport: transport ?? this.transport,
      localCandidate: localCandidate ?? this.localCandidate,
      remoteCandidate: remoteCandidate ?? this.remoteCandidate,
      ipFamily: ipFamily ?? this.ipFamily,
      codec: codec ?? this.codec,
      resolution: resolution ?? this.resolution,
      reconnectCount: reconnectCount ?? this.reconnectCount,
      signalReachable: signalReachable ?? this.signalReachable,
      encrypted: encrypted ?? this.encrypted,
      iceGatheringDone: iceGatheringDone ?? this.iceGatheringDone,
      natType: natType ?? this.natType,
    );
  }

  /// 排查提示列表（延迟/丢包偏高时给出可操作建议）。
  List<DiagnosticTip> get tips {
    final tips = <DiagnosticTip>[
      DiagnosticTip(
        title: signalReachable ? '信令已连接' : '信令不可达',
        detail: signalReachable
            ? 'WSS 信令通道可用，设备注册与会话协商正常'
            : '检查网络/防火墙与信令地址（直连模式核对 8443 端口）',
        ok: signalReachable,
      ),
      DiagnosticTip(
        title: iceGatheringDone ? 'ICE 候选已就绪' : 'ICE 候选收集中',
        detail: iceGatheringDone
            ? '已收集 host / srflx 候选，$ipFamily'
            : '候选收集较慢：可稍候或检查 STUN/TURN 配置',
        ok: iceGatheringDone,
      ),
      DiagnosticTip(
        title: isP2p ? 'P2P 直连生效' : '已回退 TURN 中继',
        detail: isP2p
            ? '$transport 打洞成功，媒体不经中继'
            : '打洞失败，媒体经 TURN 中继加密转发（延迟可能略高）',
        ok: isP2p,
      ),
      DiagnosticTip(
        title: rttMs <= 30
            ? '延迟优秀（$rttMs ms）'
            : rttMs <= 80
            ? '延迟一般（$rttMs ms）'
            : '延迟偏高（$rttMs ms）',
        detail: rttMs <= 80
            ? '满足远程桌面操作要求'
            : '建议优先使用有线或 5GHz Wi-Fi，关闭占用带宽的应用',
        ok: rttMs <= 80,
      ),
      DiagnosticTip(
        title: lossPercent <= 1.0
            ? '丢包正常（${lossPercent.toStringAsFixed(1)}%）'
            : '丢包偏高（${lossPercent.toStringAsFixed(1)}%）',
        detail: lossPercent <= 1.0
            ? '可切到均衡/高清画质获得更好体验'
            : '建议在工具栏切换“流畅”画质或更换网络',
        ok: lossPercent <= 1.0,
      ),
      DiagnosticTip(
        title: encrypted ? '端到端加密' : '未加密',
        detail: encrypted ? 'DTLS-SRTP 加密媒体与 DataChannel，信令/中继无法解密' : '请立即断开并检查配置',
        ok: encrypted,
      ),
    ];
    return tips;
  }
}

class DiagnosticTip {
  const DiagnosticTip({
    required this.title,
    required this.detail,
    required this.ok,
  });

  final String title;
  final String detail;
  final bool ok;
}
