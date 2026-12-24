//! T3.7 音频端到端测试：被控端经真实 WebRTC Opus 音频轨发送 20ms 帧，
//! 主控端收到远端音频轨并用 `mz_core::audio::OpusAudioDecoder` 解码验证。

use mz_core::audio::{
    OpusAudioDecoder, OpusAudioEncoder, DEFAULT_AUDIO_BITRATE_BPS, OPUS_FRAME_MS,
    OPUS_FRAME_PCM_SAMPLES, OPUS_FRAME_SAMPLES, OPUS_SAMPLE_RATE,
};
use mz_core::identity::DeviceIdentity;
use mz_core::pairing::PairingStore;
use mz_core::Platform;
use mz_lan::{connect_session_with_media, ControllerConfig, HostConfig, HostRuntime};
use rtc::rtp_transceiver::rtp_sender::RtpCodecKind;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{timeout, MissedTickBehavior};
use webrtc::data_channel::DataChannelEvent;
use webrtc::media_stream::track_remote::TrackRemoteEvent;

fn test_identity() -> Arc<DeviceIdentity> {
    Arc::new(DeviceIdentity::generate().expect("生成测试设备身份失败"))
}

fn stereo_sine_pcm() -> Vec<i16> {
    let mut pcm = Vec::with_capacity(OPUS_FRAME_PCM_SAMPLES);
    for i in 0..OPUS_FRAME_SAMPLES {
        let t = i as f32 / OPUS_SAMPLE_RATE as f32;
        let sample = ((t * 440.0 * std::f32::consts::TAU).sin() * 0.4 * 32768.0).round() as i16;
        pcm.push(sample);
        pcm.push(sample);
    }
    pcm
}

async fn start_host(device_id: &str, password: &str) -> HostRuntime {
    HostRuntime::start(HostConfig {
        bind: "0.0.0.0:0".to_string(),
        device_id: device_id.to_string(),
        password: password.to_string(),
        name: "音频测试主机".to_string(),
        platform: Platform::Windows,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
        require_confirmation: false,
    })
    .await
    .expect("启动 HostRuntime 失败")
}

fn controller_config(lan_ws_url: &str, device_id: &str, password: &str) -> ControllerConfig {
    ControllerConfig {
        ws_url: lan_ws_url.to_string(),
        device_id: device_id.to_string(),
        password: password.to_string(),
        controller_name: "音频测试主控".to_string(),
        platform: Platform::Linux,
        tls_fingerprint: None,
        identity: Some(test_identity()),
        pairing: Some(PairingStore::in_memory()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn streams_opus_audio_track_end_to_end() {
    let device_id = "MZ-AUDIO-OK";
    let password = "123456";
    let mut runtime = start_host(device_id, password).await;
    let ws_url = runtime.info().lan_ws_url.clone();
    let (stop_tx, mut stop_rx) = tokio::sync::watch::channel(false);

    let host_task = tokio::spawn(async move {
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session_with_media(Duration::from_secs(10), false, true, 0),
        )
        .await
        .expect("等待主机接受会话超时")
        .expect("主机接受会话失败");
        assert!(session.has_audio(), "被控端应协商出 Opus 音频发送轨");
        assert!(!session.has_video(), "未启用视频时不应创建视频轨");
        let sender = session
            .audio_sender()
            .await
            .expect("读取音频发送句柄失败")
            .expect("未协商出 Opus 音频轨");
        let dc = session.channel.clone();
        timeout(Duration::from_secs(10), async {
            loop {
                match dc.poll().await {
                    Some(DataChannelEvent::OnOpen) => return Ok::<(), &'static str>(()),
                    Some(DataChannelEvent::OnClose) | None => {
                        return Err("DataChannel 在打开前关闭")
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("等待控制 DataChannel 打开超时")
        .expect("控制 DataChannel 打开失败");

        let mut encoder = OpusAudioEncoder::new(DEFAULT_AUDIO_BITRATE_BPS).unwrap();
        let packet = encoder
            .encode_frame(&stereo_sine_pcm())
            .expect("编码测试音频失败");
        let frame_duration = Duration::from_millis(OPUS_FRAME_MS as u64);
        let mut ticker = tokio::time::interval(frame_duration);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut sent = 0u32;
        loop {
            tokio::select! {
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    if sent >= 300 {
                        break;
                    }
                    if sender.write_opus(&packet, frame_duration).await.is_err() {
                        break;
                    }
                    sent += 1;
                }
                event = dc.poll() => {
                    if matches!(event, Some(DataChannelEvent::OnClose) | None) {
                        break;
                    }
                }
            }
        }
        // 留出最后几帧经 SRTP 送达的时间，再结束会话。
        tokio::time::sleep(Duration::from_millis(150)).await;
        let session_id = session.session_id.clone();
        session.close().await;
        runtime.end_session(&session_id, "audio_done").await;
        sent
    });

    let mut session = timeout(
        Duration::from_secs(15),
        connect_session_with_media(controller_config(&ws_url, device_id, password), false, true),
    )
    .await
    .expect("主控连接超时")
    .expect("主控连接失败");
    let mut tracks = session
        .take_media_tracks()
        .expect("未创建远端媒体轨接收通道");
    let audio_track = timeout(Duration::from_secs(10), async {
        while let Some(track) = tracks.recv().await {
            if track.kind().await == RtpCodecKind::Audio {
                return Some(track);
            }
        }
        None
    })
    .await
    .expect("等待远端音频轨超时")
    .expect("未收到远端音频轨");

    assert!(
        audio_track.label().await.contains("audio"),
        "远端音频轨标签应含 audio，实际 {}",
        audio_track.label().await
    );
    let ssrcs = audio_track.ssrcs().await;
    assert!(!ssrcs.is_empty(), "远端音频轨应携带 SSRC");
    let codec = audio_track
        .codec(ssrcs[0])
        .await
        .expect("远端音频轨缺少编解码信息");
    assert!(
        codec.mime_type.eq_ignore_ascii_case("audio/opus"),
        "音频轨应为 audio/opus，实际 {}",
        codec.mime_type
    );
    assert_eq!(codec.clock_rate, 48_000);
    assert_eq!(codec.channels, 2);

    let mut decoder = OpusAudioDecoder::new().unwrap();
    let mut decoded_frames = 0usize;
    let mut peak = 0i32;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while decoded_frames < 5 {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match timeout(remaining, audio_track.poll()).await {
            Ok(Some(TrackRemoteEvent::OnRtpPacket(packet))) => {
                if let Ok(pcm) = decoder.decode_frame(&packet.payload) {
                    assert_eq!(pcm.len(), OPUS_FRAME_PCM_SAMPLES);
                    let frame_peak = pcm
                        .iter()
                        .map(|sample| (*sample as i32).abs())
                        .max()
                        .unwrap_or(0);
                    peak = peak.max(frame_peak);
                    decoded_frames += 1;
                }
            }
            Ok(Some(TrackRemoteEvent::OnEnded)) | Ok(None) => break,
            Ok(Some(_)) => {}
            Err(_) => break,
        }
    }
    assert!(
        decoded_frames >= 5,
        "应至少收到并解码 5 帧音频，实际 {decoded_frames}"
    );
    assert!(peak > 2000, "解码音频应非静音，peak={peak}");

    let _ = stop_tx.send(true);
    let sent = timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
    assert!(sent >= 5, "被控端至少应发送 5 帧，实际 {sent}");
    session.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn negotiates_and_streams_video_and_audio_together() {
    let device_id = "MZ-AUDIO-VIDEO";
    let password = "123456";
    let mut runtime = start_host(device_id, password).await;
    let ws_url = runtime.info().lan_ws_url.clone();
    let (stop_tx, mut stop_rx) = tokio::sync::watch::channel(false);

    let host_task = tokio::spawn(async move {
        let session = timeout(
            Duration::from_secs(10),
            runtime.accept_session_with_media(Duration::from_secs(10), true, true, 1_000_000),
        )
        .await
        .expect("等待主机接受会话超时")
        .expect("主机接受会话失败");
        assert!(session.has_video(), "应协商出 H.264 视频发送轨");
        assert!(session.has_audio(), "应协商出 Opus 音频发送轨");
        let video_sender = session
            .video_sender()
            .await
            .expect("读取视频发送句柄失败")
            .expect("未协商出 H.264 视频轨");
        let audio_sender = session
            .audio_sender()
            .await
            .expect("读取音频发送句柄失败")
            .expect("未协商出 Opus 音频轨");
        let dc = session.channel.clone();
        timeout(Duration::from_secs(10), async {
            loop {
                match dc.poll().await {
                    Some(DataChannelEvent::OnOpen) => return Ok::<(), &'static str>(()),
                    Some(DataChannelEvent::OnClose) | None => {
                        return Err("DataChannel 在打开前关闭")
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("等待控制 DataChannel 打开超时")
        .expect("控制 DataChannel 打开失败");

        let mut encoder = OpusAudioEncoder::new(DEFAULT_AUDIO_BITRATE_BPS).unwrap();
        let packet = encoder
            .encode_frame(&stereo_sine_pcm())
            .expect("编码测试音频失败");
        // 最小 Annex-B 样本，仅用于触发主控端建立远端视频轨。
        let video_sample = [
            0u8, 0, 0, 1, 0x67, 0x42, 0x00, 0x1e, 0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80, 0, 0, 0, 1,
            0x65, 0x88, 0x84, 0x00,
        ];
        let frame_duration = Duration::from_millis(OPUS_FRAME_MS as u64);
        let mut ticker = tokio::time::interval(frame_duration);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut sent = 0u32;
        loop {
            tokio::select! {
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    if sent >= 200 {
                        break;
                    }
                    if video_sender.write_h264(&video_sample, frame_duration).await.is_err() {
                        break;
                    }
                    if audio_sender.write_opus(&packet, frame_duration).await.is_err() {
                        break;
                    }
                    sent += 1;
                }
                event = dc.poll() => {
                    if matches!(event, Some(DataChannelEvent::OnClose) | None) {
                        break;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let session_id = session.session_id.clone();
        session.close().await;
        runtime.end_session(&session_id, "audio_video_done").await;
        sent
    });

    let mut session = timeout(
        Duration::from_secs(15),
        connect_session_with_media(controller_config(&ws_url, device_id, password), true, true),
    )
    .await
    .expect("主控连接超时")
    .expect("主控连接失败");
    let mut tracks = session
        .take_media_tracks()
        .expect("未创建远端媒体轨接收通道");
    let mut video_track = None;
    let mut audio_track = None;
    timeout(Duration::from_secs(10), async {
        while video_track.is_none() || audio_track.is_none() {
            let Some(track) = tracks.recv().await else {
                break;
            };
            match track.kind().await {
                RtpCodecKind::Video => video_track = Some(track),
                RtpCodecKind::Audio => audio_track = Some(track),
                _ => {}
            }
        }
    })
    .await
    .expect("等待远端视频/音频轨超时");
    let video_track = video_track.expect("未收到远端视频轨");
    let audio_track = audio_track.expect("未收到远端音频轨");

    let video_ssrcs = video_track.ssrcs().await;
    let video_codec = video_track
        .codec(video_ssrcs[0])
        .await
        .expect("远端视频轨缺少编解码信息");
    assert!(
        video_codec.mime_type.eq_ignore_ascii_case("video/H264"),
        "视频轨应为 video/H264，实际 {}",
        video_codec.mime_type
    );
    let audio_ssrcs = audio_track.ssrcs().await;
    let audio_codec = audio_track
        .codec(audio_ssrcs[0])
        .await
        .expect("远端音频轨缺少编解码信息");
    assert!(
        audio_codec.mime_type.eq_ignore_ascii_case("audio/opus"),
        "音频轨应为 audio/opus，实际 {}",
        audio_codec.mime_type
    );

    let mut decoder = OpusAudioDecoder::new().unwrap();
    let mut decoded_frames = 0usize;
    let mut peak = 0i32;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while decoded_frames < 3 {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match timeout(remaining, audio_track.poll()).await {
            Ok(Some(TrackRemoteEvent::OnRtpPacket(packet))) => {
                if let Ok(pcm) = decoder.decode_frame(&packet.payload) {
                    let frame_peak = pcm
                        .iter()
                        .map(|sample| (*sample as i32).abs())
                        .max()
                        .unwrap_or(0);
                    peak = peak.max(frame_peak);
                    decoded_frames += 1;
                }
            }
            Ok(Some(TrackRemoteEvent::OnEnded)) | Ok(None) => break,
            Ok(Some(_)) => {}
            Err(_) => break,
        }
    }
    assert!(
        decoded_frames >= 3,
        "应解码至少 3 帧音频，实际 {decoded_frames}"
    );
    assert!(peak > 2000, "视频+音频会话中音频应非静音，peak={peak}");

    let _ = stop_tx.send(true);
    let sent = timeout(Duration::from_secs(10), host_task)
        .await
        .expect("等待主机任务超时")
        .expect("主机任务异常");
    assert!(sent >= 3, "被控端至少应发送 3 帧，实际 {sent}");
    session.close().await;
}
