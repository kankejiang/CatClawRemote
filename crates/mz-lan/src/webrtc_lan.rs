//! 纯局域网 WebRTC 连接封装：无 ICE 服务器，仅使用 host candidate + DataChannel。
//!
//! 采用非 trickle ICE：SDP 中直接携带收集完成的 host candidate，通过局域网信令交换
//! `offer` / `answer` 即可完成 DTLS 握手并打开 `control` DataChannel。

use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use rtc::interceptor::{
    Attribute, CongestionControlBuilder, Gcc, Interceptor, PacerBuilder, Packet, Slot, StreamInfo,
    TaggedPacket, TwccSenderBuilder,
};
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::interceptor_registry::register_default_interceptors;
use rtc::peer_connection::configuration::media_engine::MediaEngine;
use rtc::peer_connection::configuration::setting_engine::SctpMaxMessageSize;
use rtc::rtcp::payload_feedbacks::full_intra_request::FullIntraRequest;
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtcp::receiver_report::ReceiverReport;
use rtc::rtcp::transport_feedbacks::transport_layer_cc::TransportLayerCc;
use rtc::rtp_transceiver::rtp_sender::{
    RTCPFeedback, RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind,
};
use rtc::rtp_transceiver::{PayloadType, RTCRtpTransceiverDirection, RTCRtpTransceiverInit};
use rtc::sansio::Protocol;
use rtc::shared::error::Error as RtcError;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::timeout;
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::TrackRemote;
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceGatheringState, RTCPeerConnectionState, RTCSessionDescription, Registry,
    SettingEngineBuilder,
};
use webrtc::rtp_transceiver::RtpSender;
use webrtc::runtime::default_runtime;

#[derive(Clone)]
struct LanHandler {
    gather_tx: mpsc::UnboundedSender<RTCIceGatheringState>,
    state_tx: mpsc::UnboundedSender<RTCPeerConnectionState>,
    data_channel_tx: Option<mpsc::UnboundedSender<Arc<dyn DataChannel>>>,
    track_tx: Option<mpsc::UnboundedSender<Arc<dyn TrackRemote>>>,
}

#[async_trait]
impl PeerConnectionEventHandler for LanHandler {
    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        let _ = self.gather_tx.send(state);
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        tracing::debug!(?state, "WebRTC 连接状态变化");
        let _ = self.state_tx.send(state);
    }

    async fn on_data_channel(&self, dc: Arc<dyn DataChannel>) {
        if let Some(tx) = &self.data_channel_tx {
            let _ = tx.send(dc);
        }
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        tracing::info!("收到远端媒体轨");
        if let Some(tx) = &self.track_tx {
            let _ = tx.send(track);
        }
    }
}

/// 视频发送端拥塞控制（GCC/TWCC）默认初始码率与上下限（bps）。
pub const DEFAULT_VIDEO_BITRATE_BPS: u32 = 2_600_000;
pub const MIN_VIDEO_BITRATE_BPS: u32 = 300_000;
pub const MAX_VIDEO_BITRATE_BPS: u32 = 6_000_000;

/// 视频发送端带宽/丢包观测快照（由 RTCP 反馈拦截器更新）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BandwidthStats {
    /// TWCC/GCC 给出的目标码率估算（bps）；尚未收到估计更新时为 `None`。
    pub target_bps: Option<u32>,
    /// 收到拥塞控制估计变更的次数。
    pub estimate_updates: u64,
    /// 收到的 TransportLayerCC（TWCC）反馈包数量。
    pub twcc_feedback_packets: u64,
    /// 最近一次 RTCP Receiver Report 报告的本路视频丢包率（0.0–1.0）；无 RR 时为 `None`。
    pub rr_fraction_lost: Option<f32>,
    /// 收到的匹配本视频 SSRC 的 RR 报告次数。
    pub rr_reports: u64,
}

#[derive(Default)]
struct BandwidthSignals {
    target_bps: AtomicU32,
    estimate_updates: AtomicU64,
    twcc_feedback_packets: AtomicU64,
    rr_fraction_lost: AtomicU32,
    rr_reports: AtomicU64,
}

fn snapshot_bandwidth(signals: &BandwidthSignals) -> BandwidthStats {
    let estimate_updates = signals.estimate_updates.load(Ordering::Acquire);
    let rr_reports = signals.rr_reports.load(Ordering::Acquire);
    BandwidthStats {
        target_bps: (estimate_updates > 0).then(|| signals.target_bps.load(Ordering::Acquire)),
        estimate_updates,
        twcc_feedback_packets: signals.twcc_feedback_packets.load(Ordering::Acquire),
        rr_fraction_lost: (rr_reports > 0)
            .then(|| signals.rr_fraction_lost.load(Ordering::Acquire) as f32 / 256.0),
        rr_reports,
    }
}

struct BuiltPeer {
    pc: Arc<dyn PeerConnection>,
    gather_rx: mpsc::UnboundedReceiver<RTCIceGatheringState>,
    state_rx: mpsc::UnboundedReceiver<RTCPeerConnectionState>,
    data_channel_rx: Option<mpsc::UnboundedReceiver<Arc<dyn DataChannel>>>,
    track_rx: Option<mpsc::UnboundedReceiver<Arc<dyn TrackRemote>>>,
    keyframe_requested: Option<Arc<AtomicBool>>,
    bandwidth: Option<Arc<BandwidthSignals>>,
}

/// 观察入站 RTCP：PLI/FIR 置位关键帧请求；GCC/TWCC 估计更新记录目标码率；RR 记录丢包率。
struct KeyframeRequestObserver {
    requested: Arc<AtomicBool>,
    bandwidth: Arc<BandwidthSignals>,
    local_ssrc: Option<u32>,
    read_queue: VecDeque<TaggedPacket>,
    write_queue: VecDeque<TaggedPacket>,
}

impl KeyframeRequestObserver {
    fn new(requested: Arc<AtomicBool>, bandwidth: Arc<BandwidthSignals>) -> Self {
        Self {
            requested,
            bandwidth,
            local_ssrc: None,
            read_queue: VecDeque::new(),
            write_queue: VecDeque::new(),
        }
    }
}

impl Interceptor for KeyframeRequestObserver {
    fn bind_local_stream(&mut self, info: &StreamInfo) {
        self.local_ssrc = Some(info.ssrc);
    }

    fn unbind_local_stream(&mut self, info: &StreamInfo) {
        if self.local_ssrc == Some(info.ssrc) {
            self.local_ssrc = None;
        }
    }

    fn bind_remote_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _info: &StreamInfo) {}
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for KeyframeRequestObserver {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = RtcError;
    type Time = std::time::Instant;

    fn handle_read(&mut self, msg: TaggedPacket) -> Result<(), Self::Error> {
        // 拥塞控制拦截器（Slot::CongestionControl，最靠近网络）在反馈包上附加目标码率。
        if let Some(Attribute::TargetBitrateChanged { bits_per_second }) =
            msg.message.get(&Attribute::TargetBitrateChanged {
                bits_per_second: 0.0,
            })
        {
            let target = bits_per_second.clamp(0.0, u32::MAX as f64) as u32;
            if target > 0 {
                self.bandwidth.target_bps.store(target, Ordering::Release);
                let updates = self
                    .bandwidth
                    .estimate_updates
                    .fetch_add(1, Ordering::AcqRel)
                    + 1;
                tracing::debug!(target_bps = target, updates, "收到拥塞控制带宽估计更新");
            }
        }
        if let Packet::Rtcp(packets) = &msg.message.packet {
            let mut requested = false;
            for packet in packets {
                let payload = packet.as_any();
                if payload.downcast_ref::<TransportLayerCc>().is_some() {
                    self.bandwidth
                        .twcc_feedback_packets
                        .fetch_add(1, Ordering::AcqRel);
                }
                if let Some(report) = payload.downcast_ref::<ReceiverReport>() {
                    for block in &report.reports {
                        if self.local_ssrc.is_none_or(|local| local == block.ssrc) {
                            self.bandwidth
                                .rr_fraction_lost
                                .store(block.fraction_lost as u32, Ordering::Release);
                            self.bandwidth.rr_reports.fetch_add(1, Ordering::AcqRel);
                            tracing::debug!(
                                ssrc = block.ssrc,
                                fraction_lost = block.fraction_lost,
                                total_lost = block.total_lost,
                                "收到接收端 RTCP RR 丢包统计"
                            );
                        }
                    }
                }
                if payload.downcast_ref::<PictureLossIndication>().is_some()
                    || payload.downcast_ref::<FullIntraRequest>().is_some()
                {
                    requested = true;
                }
            }
            if requested {
                self.requested.store(true, Ordering::Release);
                tracing::info!("收到主控端 RTCP PLI/FIR 关键帧请求");
            }
        }
        self.read_queue.push_back(msg);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.read_queue.pop_front()
    }

    fn handle_write(&mut self, msg: TaggedPacket) -> Result<(), Self::Error> {
        self.write_queue.push_back(msg);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.write_queue.pop_front()
    }
}

async fn build_lan_peer(
    want_incoming_channel: bool,
    enable_video: bool,
    enable_audio: bool,
    initial_video_bitrate: u32,
) -> Result<BuiltPeer> {
    let runtime = default_runtime().ok_or_else(|| anyhow!("WebRTC 运行时不可用"))?;
    let (gather_tx, gather_rx) = mpsc::unbounded_channel();
    let (state_tx, state_rx) = mpsc::unbounded_channel();
    let (data_channel_tx, data_channel_rx) = if want_incoming_channel {
        let (tx, rx) = mpsc::unbounded_channel();
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    let (track_tx, track_rx) = if enable_video || enable_audio {
        let (tx, rx) = mpsc::unbounded_channel();
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };

    let handler = Arc::new(LanHandler {
        gather_tx,
        state_tx,
        data_channel_tx,
        track_tx,
    });
    let config = RTCConfigurationBuilder::new()
        .with_ice_servers(vec![])
        .build();

    // 文件传输单块载荷为 64KB，需在 SDP/本端放宽 SCTP 最大消息尺寸（含分块头）；同时启用
    // DataChannel 发送缓冲上限，让大文件分块发送受背压约束而不是无限堆积在内存。
    let setting_engine = SettingEngineBuilder::new()
        .with_sctp_max_message_size(SctpMaxMessageSize::Bounded(256 * 1024))
        .build();
    let mut builder = PeerConnectionBuilder::<String>::new()
        .with_configuration(config)
        .with_setting_engine(setting_engine)
        .with_data_channel_send_buffer_limit(4 * 1024 * 1024)
        .with_handler(handler)
        .with_runtime(runtime)
        .with_udp_addrs(vec!["0.0.0.0:0".to_string()]);
    let mut keyframe_requested = None;
    let mut bandwidth = None;
    if enable_video || enable_audio {
        // 默认媒体引擎包含 H.264/VP8/VP9 与 Opus 等编解码器；默认拦截器提供 NACK/TWCC 接收/RTCP 报告。
        let mut media_engine = MediaEngine::default();
        media_engine
            .register_default_codecs()
            .map_err(|err| anyhow!("注册默认媒体编解码器失败: {err}"))?;
        let mut registry = register_default_interceptors(Registry::new(), &mut media_engine)
            .map_err(|err| anyhow!("注册默认拦截器失败: {err}"))?;
        if enable_video {
            let initial = initial_video_bitrate.clamp(MIN_VIDEO_BITRATE_BPS, MAX_VIDEO_BITRATE_BPS);
            let estimator = Gcc::new(
                initial as f64,
                MIN_VIDEO_BITRATE_BPS as f64,
                MAX_VIDEO_BITRATE_BPS as f64,
            );
            // 关键帧可达上百 KB：给 pacer 半秒码率预算的突发，避免关键帧被逐包摊开引入额外延迟。
            let pacer = PacerBuilder::new()
                .with_target_bitrate(initial as f64)
                .with_burst_bits(initial as f64 * 0.5);
            let flag = Arc::new(AtomicBool::new(false));
            let signals = Arc::new(BandwidthSignals::default());
            registry = registry
                .with(
                    Slot::CongestionControl,
                    CongestionControlBuilder::new(estimator).build(),
                )
                .with(Slot::TwccSender, TwccSenderBuilder::new().build())
                .with(Slot::Pacer, pacer.build())
                .with(
                    // 位于 IntervalPli(12000) 与 JitterBuffer(13000) 之间，仅观察、不产生数据包。
                    Slot::from(12_500),
                    KeyframeRequestObserver::new(Arc::clone(&flag), Arc::clone(&signals)),
                );
            keyframe_requested = Some(flag);
            bandwidth = Some(signals);
        }
        builder = builder
            .with_media_engine(media_engine)
            .with_interceptor_registry(registry);
    }

    let pc = builder
        .build()
        .await
        .context("创建 WebRTC PeerConnection 失败")?;

    Ok(BuiltPeer {
        pc: Arc::new(pc),
        gather_rx,
        state_rx,
        data_channel_rx,
        track_rx,
        keyframe_requested,
        bandwidth,
    })
}

async fn wait_gathering_complete(
    gather_rx: &mut mpsc::UnboundedReceiver<RTCIceGatheringState>,
    limit: Duration,
) -> Result<()> {
    let wait = async {
        while let Some(state) = gather_rx.recv().await {
            if state == RTCIceGatheringState::Complete {
                return;
            }
        }
    };
    timeout(limit, wait)
        .await
        .map_err(|_| anyhow!("等待 ICE candidate 收集超时"))
}

fn log_candidates(side: &str, description: &RTCSessionDescription) {
    let candidates: Vec<&str> = description
        .sdp
        .lines()
        .filter(|line| line.starts_with("a=candidate:"))
        .collect();
    tracing::info!(
        side,
        count = candidates.len(),
        "ICE host candidate 收集完成"
    );
    for candidate in candidates {
        tracing::debug!(side, %candidate, "ICE candidate");
    }
}

fn encode_sdp(description: &RTCSessionDescription) -> Result<String> {
    serde_json::to_string(description).context("序列化 SDP 失败")
}

fn decode_sdp(sdp: &str) -> Result<RTCSessionDescription> {
    serde_json::from_str(sdp).context("解析 SDP 失败")
}

/// 在已建立的 `control` DataChannel 上发送 `ping:<nonce>` 并等待 `pong:<nonce>`。
pub async fn send_ping_and_wait_pong(
    dc: Arc<dyn DataChannel>,
    nonce: &str,
    limit: Duration,
) -> Result<()> {
    let expected = format!("pong:{nonce}");
    let ping = format!("ping:{nonce}");
    let exchange = async move {
        loop {
            match dc.poll().await {
                Some(DataChannelEvent::OnOpen) => {
                    tracing::info!("主控端 DataChannel 已打开，发送 ping");
                    dc.send_text(&ping).await.context("发送 ping 失败")?;
                }
                Some(DataChannelEvent::OnMessage(message)) => {
                    let text = String::from_utf8_lossy(&message.data).to_string();
                    if text == expected {
                        return Ok::<(), anyhow::Error>(());
                    }
                    tracing::debug!(len = text.len(), "收到未知 DataChannel 消息");
                }
                Some(DataChannelEvent::OnClose) | None => {
                    bail!("DataChannel 在收到 pong 前关闭");
                }
                _ => {}
            }
        }
    };
    timeout(limit, exchange)
        .await
        .map_err(|_| anyhow!("等待 pong 超时（局域网 WebRTC 未连通）"))??;
    Ok(())
}

/// 等待主控端发送 `ping:<nonce>`，回复 `pong:<nonce>` 并返回 nonce。
pub async fn wait_ping_and_reply(dc: Arc<dyn DataChannel>, limit: Duration) -> Result<String> {
    let nonce = timeout(limit, async {
        loop {
            match dc.poll().await {
                Some(DataChannelEvent::OnOpen) => {
                    tracing::info!("被控端 DataChannel 已打开");
                }
                Some(DataChannelEvent::OnMessage(message)) => {
                    let text = String::from_utf8_lossy(&message.data).to_string();
                    if let Some(nonce) = text.strip_prefix("ping:") {
                        dc.send_text(&format!("pong:{nonce}"))
                            .await
                            .context("发送 pong 失败")?;
                        return Ok::<String, anyhow::Error>(nonce.to_string());
                    }
                }
                Some(DataChannelEvent::OnClose) | None => {
                    bail!("DataChannel 在收到 ping 前关闭");
                }
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| anyhow!("等待 ping 超时"))??;

    // 让 pong 有时间经 DTLS/SCTP 发出后再关闭 PeerConnection。
    tokio::time::sleep(Duration::from_millis(200)).await;
    Ok(nonce)
}

/// H.264 视频轨发送参数（协商完成后通过 [`LanAnswerer::video_sender`] 获取）。
const H264_CODEC_MIME: &str = "video/H264";
const H264_FMTP_LINE: &str =
    "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f";
/// Opus 音频轨发送参数（协商完成后通过 [`LanAnswerer::audio_sender`] 获取）。
const OPUS_CODEC_MIME: &str = "audio/opus";
const OPUS_FMTP_LINE: &str = "minptime=10;useinbandfec=1";

struct VideoTrackParts {
    track: Arc<TrackLocalStaticSample>,
    sender: Arc<dyn RtpSender>,
    ssrc: u32,
    keyframe_requested: Arc<AtomicBool>,
    bandwidth: Arc<BandwidthSignals>,
}

/// 已协商的 H.264 视频轨写入句柄：把 Annex-B 码流样本打包为 RTP 发送。
#[derive(Clone)]
pub struct VideoSampleSender {
    track: Arc<TrackLocalStaticSample>,
    ssrc: u32,
    payload_type: PayloadType,
    keyframe_requested: Arc<AtomicBool>,
    bandwidth: Arc<BandwidthSignals>,
}

impl VideoSampleSender {
    pub fn ssrc(&self) -> u32 {
        self.ssrc
    }

    pub fn payload_type(&self) -> PayloadType {
        self.payload_type
    }

    /// 主控端是否通过 RTCP PLI/FIR 请求了关键帧（读取后清零）。
    pub fn take_keyframe_request(&self) -> bool {
        self.keyframe_requested.swap(false, Ordering::AcqRel)
    }

    /// 读取当前 TWCC/GCC 拥塞控制估计与接收端 RR 丢包统计快照，供应用层调整编码码率。
    pub fn bandwidth_stats(&self) -> BandwidthStats {
        snapshot_bandwidth(&self.bandwidth)
    }

    /// 写入一帧 Annex-B H.264 样本（例如 Media Foundation 编码器输出）。
    pub async fn write_h264(&self, data: &[u8], duration: Duration) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let sample = Sample {
            data: bytes::Bytes::copy_from_slice(data),
            duration,
            ..Sample::new(std::time::Instant::now())
        };
        self.track
            .sample_writer(self.ssrc, self.payload_type)
            .write_sample(&sample)
            .await
            .map_err(|err| anyhow!("写入 H.264 视频样本失败: {err}"))
    }
}

struct AudioTrackParts {
    track: Arc<TrackLocalStaticSample>,
    sender: Arc<dyn RtpSender>,
    ssrc: u32,
}

/// 已协商的 Opus 音频轨写入句柄：把 20ms Opus 包打包为 RTP 发送。
#[derive(Clone)]
pub struct AudioSampleSender {
    track: Arc<TrackLocalStaticSample>,
    ssrc: u32,
    payload_type: PayloadType,
}

impl AudioSampleSender {
    pub fn ssrc(&self) -> u32 {
        self.ssrc
    }

    pub fn payload_type(&self) -> PayloadType {
        self.payload_type
    }

    /// 写入一帧 Opus 包（例如 20ms 48 kHz 立体声编码结果）。
    pub async fn write_opus(&self, data: &[u8], duration: Duration) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let sample = Sample {
            data: bytes::Bytes::copy_from_slice(data),
            duration,
            ..Sample::new(std::time::Instant::now())
        };
        self.track
            .sample_writer(self.ssrc, self.payload_type)
            .write_sample(&sample)
            .await
            .map_err(|err| anyhow!("写入 Opus 音频样本失败: {err}"))
    }
}

fn new_video_track(ssrc: u32) -> Result<Arc<TrackLocalStaticSample>> {
    Ok(Arc::new(
        TrackLocalStaticSample::new(
            std::time::Instant::now(),
            MediaStreamTrack::new(
                "catclaw-screen".to_string(),
                "screen-video".to_string(),
                "screen".to_string(),
                RtpCodecKind::Video,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters {
                        ssrc: Some(ssrc),
                        ..Default::default()
                    },
                    codec: RTCRtpCodec {
                        mime_type: H264_CODEC_MIME.to_string(),
                        clock_rate: 90000,
                        channels: 0,
                        sdp_fmtp_line: H264_FMTP_LINE.to_string(),
                        rtcp_feedback: vec![
                            RTCPFeedback {
                                typ: "nack".to_string(),
                                parameter: String::new(),
                            },
                            RTCPFeedback {
                                typ: "nack".to_string(),
                                parameter: "pli".to_string(),
                            },
                            RTCPFeedback {
                                typ: "transport-cc".to_string(),
                                parameter: String::new(),
                            },
                        ],
                    },
                    ..Default::default()
                }],
            ),
        )
        .map_err(|err| anyhow!("创建 H.264 视频轨失败: {err}"))?,
    ))
}

fn new_audio_track(ssrc: u32) -> Result<Arc<TrackLocalStaticSample>> {
    Ok(Arc::new(
        TrackLocalStaticSample::new(
            std::time::Instant::now(),
            MediaStreamTrack::new(
                "catclaw-screen".to_string(),
                "screen-audio".to_string(),
                "screen-audio".to_string(),
                RtpCodecKind::Audio,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters {
                        ssrc: Some(ssrc),
                        ..Default::default()
                    },
                    codec: RTCRtpCodec {
                        mime_type: OPUS_CODEC_MIME.to_string(),
                        clock_rate: 48000,
                        channels: 2,
                        sdp_fmtp_line: OPUS_FMTP_LINE.to_string(),
                        rtcp_feedback: vec![],
                    },
                    ..Default::default()
                }],
            ),
        )
        .map_err(|err| anyhow!("创建 Opus 音频轨失败: {err}"))?,
    ))
}

/// 被控端（answerer）：接收 offer、生成 answer，并等待主控端在 DataChannel 上发来 ping。
pub struct LanAnswerer {
    pc: Arc<dyn PeerConnection>,
    gather_rx: mpsc::UnboundedReceiver<RTCIceGatheringState>,
    state_rx: Option<mpsc::UnboundedReceiver<RTCPeerConnectionState>>,
    data_channel_rx: Option<mpsc::UnboundedReceiver<Arc<dyn DataChannel>>>,
    /// 在等待 `control` 期间已到达并暂存的 `file` DataChannel（T3.9）。
    pending_file: Option<Arc<dyn DataChannel>>,
    /// 在等待 `control` 期间已到达并暂存的 `terminal` DataChannel。
    pending_terminal: Option<Arc<dyn DataChannel>>,
    video: Option<VideoTrackParts>,
    audio: Option<AudioTrackParts>,
}

impl LanAnswerer {
    pub async fn new() -> Result<Self> {
        Self::new_with_tracks(false, false, 0).await
    }

    /// 创建启用 H.264 视频发送轨的 answerer（需在 [`accept_offer`](Self::accept_offer) 前调用）。
    ///
    /// 主控端 offer 需包含 `video` 媒体段（例如 Android 端添加的 recvonly 视频 transceiver）；
    /// 协商成功后可通过 [`video_sender`](Self::video_sender) 写入 H.264 样本。
    pub async fn new_with_video() -> Result<Self> {
        Self::new_with_video_bitrate(DEFAULT_VIDEO_BITRATE_BPS).await
    }

    /// 与 [`new_with_video`](Self::new_with_video) 相同，并用 `initial_bitrate`（bps）初始化
    /// GCC/TWCC 发送端拥塞控制估计器与 pacer 的起始码率。
    pub async fn new_with_video_bitrate(initial_bitrate: u32) -> Result<Self> {
        Self::new_with_tracks(true, false, initial_bitrate).await
    }

    /// 创建仅启用 Opus 音频发送轨的 answerer（主控端 offer 需包含 `m=audio`）。
    pub async fn new_with_audio() -> Result<Self> {
        Self::new_with_tracks(false, true, 0).await
    }

    /// 创建同时启用 H.264 视频与 Opus 音频发送轨的 answerer（主控端 offer 需含 `m=video` 与 `m=audio`）。
    pub async fn new_with_video_and_audio(initial_bitrate: u32) -> Result<Self> {
        Self::new_with_tracks(true, true, initial_bitrate).await
    }

    async fn new_with_tracks(
        enable_video: bool,
        enable_audio: bool,
        initial_bitrate: u32,
    ) -> Result<Self> {
        let BuiltPeer {
            pc,
            gather_rx,
            state_rx,
            data_channel_rx,
            keyframe_requested,
            bandwidth,
            ..
        } = build_lan_peer(true, enable_video, enable_audio, initial_bitrate).await?;
        let video = if enable_video {
            let ssrc = uuid::Uuid::new_v4().as_u128() as u32;
            let track = new_video_track(ssrc)?;
            let sender = pc
                .add_track(Arc::clone(&track) as Arc<dyn TrackLocal>)
                .await
                .context("添加 H.264 视频轨失败")?;
            Some(VideoTrackParts {
                track,
                sender,
                ssrc,
                keyframe_requested: keyframe_requested.unwrap_or_default(),
                bandwidth: bandwidth.unwrap_or_default(),
            })
        } else {
            None
        };
        let audio = if enable_audio {
            let ssrc = uuid::Uuid::new_v4().as_u128() as u32;
            let track = new_audio_track(ssrc)?;
            let sender = pc
                .add_track(Arc::clone(&track) as Arc<dyn TrackLocal>)
                .await
                .context("添加 Opus 音频轨失败")?;
            Some(AudioTrackParts {
                track,
                sender,
                ssrc,
            })
        } else {
            None
        };
        Ok(Self {
            pc,
            gather_rx,
            state_rx: Some(state_rx),
            data_channel_rx: Some(
                data_channel_rx.ok_or_else(|| anyhow!("缺少 DataChannel 接收通道"))?,
            ),
            pending_file: None,
            pending_terminal: None,
            video,
            audio,
        })
    }

    /// 是否启用了 H.264 发送视频轨。
    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    /// 是否启用了 Opus 发送音频轨。
    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// 获取协商后的 H.264 视频轨句柄；未启用视频或协商无视频编解码器时返回 `None`。
    pub async fn video_sender(&self) -> Result<Option<VideoSampleSender>> {
        let Some(parts) = &self.video else {
            return Ok(None);
        };
        let params = parts
            .sender
            .get_parameters()
            .await
            .context("读取视频发送参数失败")?;
        let codec = params
            .rtp_parameters
            .codecs
            .iter()
            .find(|codec| {
                codec
                    .rtp_codec
                    .mime_type
                    .eq_ignore_ascii_case(H264_CODEC_MIME)
            })
            .or_else(|| params.rtp_parameters.codecs.first());
        let Some(codec) = codec else {
            return Ok(None);
        };
        Ok(Some(VideoSampleSender {
            track: Arc::clone(&parts.track),
            ssrc: parts.ssrc,
            payload_type: codec.payload_type,
            keyframe_requested: Arc::clone(&parts.keyframe_requested),
            bandwidth: Arc::clone(&parts.bandwidth),
        }))
    }

    /// 获取协商后的 Opus 音频轨句柄；未启用音频或协商无音频编解码器时返回 `None`。
    pub async fn audio_sender(&self) -> Result<Option<AudioSampleSender>> {
        let Some(parts) = &self.audio else {
            return Ok(None);
        };
        let params = parts
            .sender
            .get_parameters()
            .await
            .context("读取音频发送参数失败")?;
        let codec = params
            .rtp_parameters
            .codecs
            .iter()
            .find(|codec| {
                codec
                    .rtp_codec
                    .mime_type
                    .eq_ignore_ascii_case(OPUS_CODEC_MIME)
            })
            .or_else(|| params.rtp_parameters.codecs.first());
        let Some(codec) = codec else {
            return Ok(None);
        };
        Ok(Some(AudioSampleSender {
            track: Arc::clone(&parts.track),
            ssrc: parts.ssrc,
            payload_type: codec.payload_type,
        }))
    }

    /// 设置远端 offer，生成并收集 answer SDP（包含 host candidate）。
    pub async fn accept_offer(&mut self, offer_sdp: &str) -> Result<String> {
        let offer = decode_sdp(offer_sdp)?;
        self.pc
            .set_remote_description(offer)
            .await
            .context("设置远端 offer 失败")?;
        let answer = self
            .pc
            .create_answer(None)
            .await
            .context("创建 answer 失败")?;
        self.pc
            .set_local_description(answer)
            .await
            .context("设置本地 answer 失败")?;
        wait_gathering_complete(&mut self.gather_rx, Duration::from_secs(5)).await?;
        let local = self
            .pc
            .local_description()
            .await
            .ok_or_else(|| anyhow!("没有本地 answer 描述"))?;
        log_candidates("host", &local);
        encode_sdp(&local)
    }

    /// 等待主控端创建并移交 `control` DataChannel，返回可读写的原始通道。
    ///
    /// 若主控端同时创建了 `file` DataChannel，会在等待期间暂存（可通过
    /// [`take_file_channel`](Self::take_file_channel) 或
    /// [`wait_file_channel`](Self::wait_file_channel) 取出）。
    /// 返回时通道可能尚未触发 `OnOpen`，调用方仍需首次 `poll()` 等待打开事件。
    pub async fn wait_data_channel(&mut self, limit: Duration) -> Result<Arc<dyn DataChannel>> {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                bail!("等待主控端 DataChannel 超时");
            }
            let channel = {
                let rx = self
                    .data_channel_rx
                    .as_mut()
                    .ok_or_else(|| anyhow!("DataChannel 接收通道已取出"))?;
                timeout(remaining, rx.recv())
                    .await
                    .map_err(|_| anyhow!("等待主控端 DataChannel 超时"))?
                    .ok_or_else(|| anyhow!("DataChannel 通道已关闭"))?
            };
            let label = channel.label().await.unwrap_or_default();
            match label.as_str() {
                "control" => return Ok(channel),
                "file" => {
                    tracing::debug!("主控端已创建 file DataChannel");
                    self.pending_file = Some(channel);
                }
                "terminal" => {
                    tracing::debug!("主控端已创建 terminal DataChannel");
                    self.pending_terminal = Some(channel);
                }
                other => tracing::debug!(label = other, "忽略未知 DataChannel"),
            }
        }
    }

    /// 取出等待 `control` 期间已暂存的 `file` DataChannel。
    pub fn take_file_channel(&mut self) -> Option<Arc<dyn DataChannel>> {
        self.pending_file.take()
    }

    /// 取出等待 `control` 期间已暂存的 `terminal` DataChannel。
    pub fn take_terminal_channel(&mut self) -> Option<Arc<dyn DataChannel>> {
        self.pending_terminal.take()
    }

    /// 等待主控端的 `file` DataChannel（不存在或超时返回 `None`，不阻塞会话建立）。
    pub async fn wait_file_channel(&mut self, limit: Duration) -> Option<Arc<dyn DataChannel>> {
        if let Some(channel) = self.pending_file.take() {
            return Some(channel);
        }
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let channel = {
                let rx = self.data_channel_rx.as_mut()?;
                match timeout(remaining, rx.recv()).await {
                    Ok(Some(channel)) => channel,
                    _ => return None,
                }
            };
            let label = channel.label().await.unwrap_or_default();
            if label == "file" {
                return Some(channel);
            }
            if label == "terminal" {
                self.pending_terminal = Some(channel);
            }
            tracing::debug!(label = %label, "等待 file DataChannel 时忽略其他通道");
        }
    }

    /// 等待主控端的 `terminal` DataChannel（不存在或超时返回 `None`）。
    pub async fn wait_terminal_channel(&mut self, limit: Duration) -> Option<Arc<dyn DataChannel>> {
        if let Some(channel) = self.pending_terminal.take() {
            return Some(channel);
        }
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let channel = {
                let rx = self.data_channel_rx.as_mut()?;
                match timeout(remaining, rx.recv()).await {
                    Ok(Some(channel)) => channel,
                    _ => return None,
                }
            };
            let label = channel.label().await.unwrap_or_default();
            if label == "terminal" {
                return Some(channel);
            }
            if label == "file" {
                self.pending_file = Some(channel);
            }
            tracing::debug!(label = %label, "等待 terminal DataChannel 时忽略其他通道");
        }
    }

    /// 取出剩余的 DataChannel 接收端（用于后台等待 `file` 通道，不阻塞 `control` 使用）。
    pub fn take_channel_receiver(
        &mut self,
    ) -> Option<mpsc::UnboundedReceiver<Arc<dyn DataChannel>>> {
        self.data_channel_rx.take()
    }

    /// 等待主控端打开 `control` DataChannel 并发来 `ping:<nonce>`，回复 `pong:<nonce>`。
    pub async fn wait_ping_and_reply(&mut self, limit: Duration) -> Result<String> {
        let dc = self.wait_data_channel(limit).await?;
        wait_ping_and_reply(dc, limit).await
    }

    /// 取出 PeerConnection 状态流（`Connected` / `Failed` / `Closed` 等），用于在 DataChannel
    /// 未及时触发关闭事件时感知对端异常断开。
    pub fn take_state_rx(&mut self) -> Option<mpsc::UnboundedReceiver<RTCPeerConnectionState>> {
        self.state_rx.take()
    }

    pub async fn close(&self) {
        let _ = self.pc.close().await;
    }
}

/// 主控端（offerer）：创建 `control` / `file` DataChannel、生成 offer，收到 answer 后发送 ping。
pub struct LanOfferer {
    pc: Arc<dyn PeerConnection>,
    gather_rx: mpsc::UnboundedReceiver<RTCIceGatheringState>,
    state_rx: Option<mpsc::UnboundedReceiver<RTCPeerConnectionState>>,
    control: Arc<dyn DataChannel>,
    file: Arc<dyn DataChannel>,
    terminal: Arc<dyn DataChannel>,
    media_track_rx: Option<mpsc::UnboundedReceiver<Arc<dyn TrackRemote>>>,
}

impl LanOfferer {
    pub async fn new() -> Result<Self> {
        Self::new_with_media(false, false).await
    }

    /// 创建带 `recvonly` H.264 视频 transceiver 的 offerer：被控端支持时通过 WebRTC 视频轨
    /// 发送 H.264 画面，否则仍可使用 DataChannel（例如旧版 JPEG 被控端）。
    pub async fn new_with_video() -> Result<Self> {
        Self::new_with_media(true, false).await
    }

    /// 创建带 `recvonly` 音频 transceiver 的 offerer：被控端支持时通过 Opus 音频轨发送系统声音。
    pub async fn new_with_audio() -> Result<Self> {
        Self::new_with_media(false, true).await
    }

    /// 按需添加 `recvonly` 视频/音频 transceiver；两者都禁用时等价于 [`new`](Self::new)。
    pub async fn new_with_media(enable_video: bool, enable_audio: bool) -> Result<Self> {
        let built = build_lan_peer(false, enable_video, enable_audio, 0).await?;
        if enable_video {
            built
                .pc
                .add_transceiver_from_kind(
                    RtpCodecKind::Video,
                    Some(RTCRtpTransceiverInit {
                        direction: RTCRtpTransceiverDirection::Recvonly,
                        streams: vec![],
                        send_encodings: vec![],
                    }),
                )
                .await
                .context("添加 recvonly 视频 transceiver 失败")?;
        }
        if enable_audio {
            built
                .pc
                .add_transceiver_from_kind(
                    RtpCodecKind::Audio,
                    Some(RTCRtpTransceiverInit {
                        direction: RTCRtpTransceiverDirection::Recvonly,
                        streams: vec![],
                        send_encodings: vec![],
                    }),
                )
                .await
                .context("添加 recvonly 音频 transceiver 失败")?;
        }
        let control = built
            .pc
            .create_data_channel("control", None)
            .await
            .context("创建 control DataChannel 失败")?;
        let file = built
            .pc
            .create_data_channel("file", None)
            .await
            .context("创建 file DataChannel 失败")?;
        let terminal = built
            .pc
            .create_data_channel("terminal", None)
            .await
            .context("创建 terminal DataChannel 失败")?;
        Ok(Self {
            pc: built.pc,
            gather_rx: built.gather_rx,
            state_rx: Some(built.state_rx),
            control,
            file,
            terminal,
            media_track_rx: built.track_rx,
        })
    }

    /// 取出远端媒体轨接收通道（启用视频/音频 transceiver 的 offerer 才有值）。
    /// 同一会话只会创建一条接收通道，视频与音频轨都经由此通道到达，可按轨的 `kind()` 区分。
    pub fn take_media_tracks(&mut self) -> Option<mpsc::UnboundedReceiver<Arc<dyn TrackRemote>>> {
        self.media_track_rx.take()
    }

    /// 与 [`take_media_tracks`](Self::take_media_tracks) 相同（为既有视频调用方保留的名称）。
    pub fn take_video_tracks(&mut self) -> Option<mpsc::UnboundedReceiver<Arc<dyn TrackRemote>>> {
        self.take_media_tracks()
    }

    /// 创建 offer 并等待 host candidate 收集完成，返回 SDP JSON。
    pub async fn create_offer(&mut self) -> Result<String> {
        let offer = self
            .pc
            .create_offer(None)
            .await
            .context("创建 offer 失败")?;
        self.pc
            .set_local_description(offer)
            .await
            .context("设置本地 offer 失败")?;
        wait_gathering_complete(&mut self.gather_rx, Duration::from_secs(5)).await?;
        let local = self
            .pc
            .local_description()
            .await
            .ok_or_else(|| anyhow!("没有本地 offer 描述"))?;
        log_candidates("controller", &local);
        encode_sdp(&local)
    }

    pub async fn accept_answer(&self, answer_sdp: &str) -> Result<()> {
        let answer = decode_sdp(answer_sdp)?;
        self.pc
            .set_remote_description(answer)
            .await
            .context("设置远端 answer 失败")
    }

    /// 返回主控端创建的 `control` DataChannel（已随 offer 协商）。
    pub fn control(&self) -> Arc<dyn DataChannel> {
        self.control.clone()
    }

    /// 返回主控端创建的 `file` DataChannel（64KB 文件分块传输，T3.9）。
    pub fn file(&self) -> Arc<dyn DataChannel> {
        self.file.clone()
    }

    /// 返回主控端创建的 `terminal` DataChannel（终端输出专用，可选）。
    pub fn terminal(&self) -> Arc<dyn DataChannel> {
        self.terminal.clone()
    }

    /// 取出 PeerConnection 状态流，用于感知连接失败/关闭。
    pub fn take_state_rx(&mut self) -> Option<mpsc::UnboundedReceiver<RTCPeerConnectionState>> {
        self.state_rx.take()
    }

    /// 等待 DataChannel 打开，发送 `ping:<nonce>` 并等待 `pong:<nonce>`。
    pub async fn ping_and_wait_pong(&self, nonce: &str, limit: Duration) -> Result<()> {
        send_ping_and_wait_pong(self.control.clone(), nonce, limit).await
    }

    pub async fn close(&self) {
        let _ = self.pc.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtc::interceptor::AttributedPacket;
    use rtc::rtcp::payload_feedbacks::full_intra_request::FirEntry;
    use rtc::rtcp::reception_report::ReceptionReport;
    use rtc::shared::TransportContext;
    use webrtc::media_stream::track_remote::TrackRemote;

    fn tagged_rtcp(packets: Vec<Box<dyn rtc::rtcp::Packet>>) -> TaggedPacket {
        TaggedPacket {
            now: std::time::Instant::now(),
            transport: TransportContext::default(),
            message: AttributedPacket::new(Packet::Rtcp(packets)),
        }
    }

    #[test]
    fn keyframe_observer_detects_pli_and_fir() {
        let flag = Arc::new(AtomicBool::new(false));
        let signals = Arc::new(BandwidthSignals::default());
        let mut observer = KeyframeRequestObserver::new(Arc::clone(&flag), Arc::clone(&signals));

        observer
            .handle_read(tagged_rtcp(vec![Box::new(PictureLossIndication {
                sender_ssrc: 1,
                media_ssrc: 2,
            })]))
            .unwrap();
        assert!(observer.poll_read().is_some(), "PLI 应继续透传");
        assert!(flag.swap(false, Ordering::AcqRel), "PLI 应置位关键帧请求");

        observer
            .handle_read(tagged_rtcp(vec![Box::new(FullIntraRequest {
                sender_ssrc: 1,
                media_ssrc: 2,
                fir: vec![FirEntry {
                    ssrc: 2,
                    sequence_number: 1,
                }],
            })]))
            .unwrap();
        assert!(observer.poll_read().is_some(), "FIR 应继续透传");
        assert!(flag.swap(false, Ordering::AcqRel), "FIR 应置位关键帧请求");

        observer.handle_read(tagged_rtcp(vec![])).unwrap();
        assert!(observer.poll_read().is_some(), "其他 RTCP 应继续透传");
        assert!(
            !flag.load(Ordering::Acquire),
            "非 PLI/FIR 不应置位关键帧请求"
        );

        observer.handle_write(tagged_rtcp(vec![])).unwrap();
        assert!(observer.poll_write().is_some(), "写出方向应原样透传");
    }

    #[test]
    fn feedback_observer_tracks_bandwidth_estimate_twcc_and_receiver_report() {
        let flag = Arc::new(AtomicBool::new(false));
        let signals = Arc::new(BandwidthSignals::default());
        let mut observer = KeyframeRequestObserver::new(Arc::clone(&flag), Arc::clone(&signals));
        observer.bind_local_stream(&StreamInfo {
            ssrc: 77,
            ..Default::default()
        });

        let mut msg = tagged_rtcp(vec![
            Box::new(ReceiverReport {
                ssrc: 9,
                reports: vec![
                    ReceptionReport {
                        ssrc: 77,
                        fraction_lost: 64,
                        total_lost: 10,
                        ..Default::default()
                    },
                    ReceptionReport {
                        ssrc: 123,
                        fraction_lost: 200,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }),
            Box::new(TransportLayerCc::default()),
        ]);
        msg.message.add(Attribute::TargetBitrateChanged {
            bits_per_second: 1_500_000.0,
        });
        observer.handle_read(msg).unwrap();
        assert!(observer.poll_read().is_some(), "反馈包应继续透传");
        let stats = snapshot_bandwidth(&signals);
        assert_eq!(stats.target_bps, Some(1_500_000));
        assert_eq!(stats.estimate_updates, 1);
        assert_eq!(stats.twcc_feedback_packets, 1);
        assert_eq!(stats.rr_reports, 1, "只统计本路视频 SSRC 的 RR");
        assert!((stats.rr_fraction_lost.unwrap() - 0.25).abs() < 1e-6);
        assert!(!flag.load(Ordering::Acquire), "带宽反馈不应触发关键帧");
    }

    #[derive(Clone)]
    struct TestClientHandler {
        gather_tx: mpsc::UnboundedSender<RTCIceGatheringState>,
        track_tx: mpsc::UnboundedSender<Arc<dyn TrackRemote>>,
    }

    #[async_trait]
    impl PeerConnectionEventHandler for TestClientHandler {
        async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
            let _ = self.gather_tx.send(state);
        }

        async fn on_track(&self, track: Arc<dyn TrackRemote>) {
            let _ = self.track_tx.send(track);
        }
    }

    async fn create_recvonly_video_client() -> (
        Arc<dyn PeerConnection>,
        mpsc::UnboundedReceiver<Arc<dyn TrackRemote>>,
        String,
    ) {
        use rtc::rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit};

        let runtime = default_runtime().expect("WebRTC 运行时不可用");
        let (gather_tx, mut gather_rx) = mpsc::unbounded_channel();
        let (track_tx, track_rx) = mpsc::unbounded_channel();
        let mut media_engine = MediaEngine::default();
        media_engine
            .register_default_codecs()
            .expect("注册客户端默认编解码器失败");
        let registry = register_default_interceptors(Registry::new(), &mut media_engine)
            .expect("注册客户端默认拦截器失败");
        let config = RTCConfigurationBuilder::new()
            .with_ice_servers(vec![])
            .build();
        let client = PeerConnectionBuilder::<String>::new()
            .with_configuration(config)
            .with_handler(Arc::new(TestClientHandler {
                gather_tx,
                track_tx,
            }))
            .with_runtime(runtime)
            .with_media_engine(media_engine)
            .with_interceptor_registry(registry)
            .with_udp_addrs(vec!["0.0.0.0:0".to_string()])
            .build()
            .await
            .expect("创建测试客户端 PeerConnection 失败");
        client
            .add_transceiver_from_kind(
                RtpCodecKind::Video,
                Some(RTCRtpTransceiverInit {
                    direction: RTCRtpTransceiverDirection::Recvonly,
                    streams: vec![],
                    send_encodings: vec![],
                }),
            )
            .await
            .expect("添加 recvonly 视频 transceiver 失败");
        let offer = client.create_offer(None).await.expect("创建 offer 失败");
        client
            .set_local_description(offer)
            .await
            .expect("设置本地 offer 失败");
        timeout(Duration::from_secs(5), async {
            while let Some(state) = gather_rx.recv().await {
                if state == RTCIceGatheringState::Complete {
                    break;
                }
            }
        })
        .await
        .expect("等待客户端 ICE 候选收集超时");
        let local_offer = client
            .local_description()
            .await
            .expect("缺少本地 offer 描述");
        let offer_sdp = encode_sdp(&local_offer).expect("编码 offer 失败");
        (
            Arc::new(client) as Arc<dyn PeerConnection>,
            track_rx,
            offer_sdp,
        )
    }

    #[tokio::test]
    async fn answerer_receives_remote_pli_keyframe_request() {
        let mut answerer = LanAnswerer::new_with_video()
            .await
            .expect("创建带视频轨的 answerer 失败");
        let (client, mut track_rx, offer_sdp) = create_recvonly_video_client().await;

        let answer_sdp = answerer
            .accept_offer(&offer_sdp)
            .await
            .expect("answerer 接受 offer 失败");
        let answer = decode_sdp(&answer_sdp).expect("解析 answer 失败");
        client
            .set_remote_description(answer)
            .await
            .expect("客户端设置 answer 失败");

        let sender = answerer
            .video_sender()
            .await
            .expect("读取视频发送句柄失败")
            .expect("未协商出 H.264 视频轨");
        assert!(!sender.take_keyframe_request(), "初始不应有关键帧请求");

        // 发送最小 Annex-B 样本，触发客户端远端 Track 建立。
        let sample = [
            0u8, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e, 0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80, 0, 0, 0, 1,
            0x65, 0x88, 0x84, 0x00,
        ];
        let mut remote_track = None;
        for _ in 0..30 {
            let _ = sender.write_h264(&sample, Duration::from_millis(40)).await;
            if let Ok(Some(track)) = timeout(Duration::from_millis(100), track_rx.recv()).await {
                remote_track = Some(track);
                break;
            }
        }
        let track = remote_track.expect("客户端未收到远端视频轨");

        track
            .write_rtcp(vec![Box::new(PictureLossIndication {
                sender_ssrc: 0,
                media_ssrc: sender.ssrc(),
            })])
            .await
            .expect("发送 PLI 失败");

        let mut got_request = false;
        for _ in 0..60 {
            if sender.take_keyframe_request() {
                got_request = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(got_request, "answerer 应收到主控端 PLI 并置位关键帧请求");

        let _ = answerer.close().await;
        let _ = client.close().await;
    }

    #[tokio::test]
    async fn answerer_estimates_bandwidth_from_twcc_feedback() {
        let mut answerer = LanAnswerer::new_with_video_bitrate(1_000_000)
            .await
            .expect("创建带视频轨的 answerer 失败");
        let (client, mut track_rx, offer_sdp) = create_recvonly_video_client().await;

        let answer_sdp = answerer
            .accept_offer(&offer_sdp)
            .await
            .expect("answerer 接受 offer 失败");
        assert!(
            answer_sdp.contains("transport-cc"),
            "answer SDP 应协商 transport-cc 反馈"
        );
        assert!(
            answer_sdp.contains("draft-holmer-rmcat-transport-wide-cc-extensions-01"),
            "answer SDP 应协商 transport-wide-cc 头扩展"
        );
        let answer = decode_sdp(&answer_sdp).expect("解析 answer 失败");
        client
            .set_remote_description(answer)
            .await
            .expect("客户端设置 answer 失败");

        let sender = answerer
            .video_sender()
            .await
            .expect("读取视频发送句柄失败")
            .expect("未协商出 H.264 视频轨");

        // 构造约 4KB 的 Annex-B IDR 样本（含起始码与 NAL 头），持续写入让主控端产生 TWCC 反馈。
        let mut sample = vec![0u8, 0, 0, 1, 0x65];
        sample.resize(4096, 0x55);
        let mut remote_track = None;
        for _ in 0..30 {
            let _ = sender.write_h264(&sample, Duration::from_millis(20)).await;
            if let Ok(Some(track)) = timeout(Duration::from_millis(100), track_rx.recv()).await {
                remote_track = Some(track);
                break;
            }
        }
        assert!(remote_track.is_some(), "客户端未收到远端视频轨");

        let mut stats = BandwidthStats::default();
        for _ in 0..60 {
            let _ = sender.write_h264(&sample, Duration::from_millis(20)).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            stats = sender.bandwidth_stats();
            if stats.estimate_updates > 0 {
                break;
            }
        }
        println!("TWCC/GCC bandwidth stats: {stats:?}");
        assert!(
            stats.twcc_feedback_packets > 0,
            "answerer 应收到主控端 TWCC 反馈: {stats:?}"
        );
        assert!(
            stats.target_bps.is_some(),
            "GCC 应产生带宽估计更新: {stats:?}"
        );

        let _ = answerer.close().await;
        let _ = client.close().await;
    }
}
