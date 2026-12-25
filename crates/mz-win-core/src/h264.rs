//! Windows Media Foundation H.264 编码（MFT）、RGB → NV12 转换与 16 像素对齐裁剪。
//!
//! 编码在独立线程内完成（COM MTA 线程亲和 + 不阻塞 Tokio 会话循环），输出 Annex-B 码流，
//! 可直接写入 WebRTC 的 `TrackLocalStaticSample` 的 H.264 样本通道。

use anyhow::{anyhow, bail, Context, Result};
use mz_core::image::RgbImage;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use windows::core::{Interface, GUID};
use windows::Win32::Media::MediaFoundation::{
    eAVEncCommonRateControlMode_CBR, eAVEncH264VProfile_Base, CODECAPI_AVEncCommonBufferSize,
    CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonRateControlMode,
    CODECAPI_AVEncMPVDefaultBPictureCount, CODECAPI_AVEncMPVGOPSize,
    CODECAPI_AVEncVideoForceKeyFrame, CODECAPI_AVEncVideoMaxNumRefFrame, CODECAPI_AVLowLatencyMode,
    ICodecAPI, IMFActivate, IMFAttributes, IMFSample, IMFTransform, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFMediaType_Video, MFShutdown, MFStartup, MFTEnumEx,
    MFT_ENUM_HARDWARE_VENDOR_ID_Attribute, MFT_FRIENDLY_NAME_Attribute, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive, MFSTARTUP_LITE, MFT_CATEGORY_VIDEO_ENCODER,
    MFT_ENUM_FLAG, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_LOCALMFT, MFT_ENUM_FLAG_SORTANDFILTER,
    MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
    MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MFT_REGISTER_TYPE_INFO,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_LOW_LATENCY, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MAX_KEYFRAME_SPACING,
    MF_MT_MPEG2_PROFILE, MF_MT_SUBTYPE, MF_TRANSFORM_ASYNC, MF_TRANSFORM_ASYNC_UNLOCK, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_BOOL, VT_UI4,
};

/// H.264 目标码率下限（bps）：低到再低画面已不可用，同时给拥塞回退留出安全边界。
pub const MIN_BITRATE_BPS: u32 = 200_000;
/// H.264 目标码率上限（bps）：防止带宽估计异常放大导致发送端过载。
pub const MAX_BITRATE_BPS: u32 = 8_000_000;

/// 把画面裁剪到 16 像素对齐尺寸（H.264 宏块对齐要求）。
pub fn crop_to_multiple_of_16(image: &RgbImage) -> Result<RgbImage> {
    let width = (image.width / 16) * 16;
    let height = (image.height / 16) * 16;
    if width == 0 || height == 0 {
        bail!(
            "帧尺寸过小，无法对齐到 16 像素: {}x{}",
            image.width,
            image.height
        );
    }
    if width == image.width && height == image.height {
        return Ok(image.clone());
    }
    let src_stride = image.width as usize * 3;
    let dst_stride = width as usize * 3;
    let mut data = Vec::with_capacity(dst_stride * height as usize);
    for y in 0..height as usize {
        let start = y * src_stride;
        data.extend_from_slice(&image.data[start..start + dst_stride]);
    }
    RgbImage::new(width, height, data)
}

/// 按 `max_width` 计算与 [`crop_to_multiple_of_16`] 一致的目标编码尺寸。
pub fn video_dimensions(screen_width: u16, screen_height: u16, max_width: u16) -> (u16, u16) {
    let sw = screen_width as u32;
    let sh = screen_height as u32;
    let dw = if max_width == 0 || sw <= max_width as u32 {
        sw
    } else {
        max_width as u32
    };
    let dh = ((sh * dw + sw / 2) / sw).max(1);
    (
        ((dw / 16) * 16).max(16) as u16,
        ((dh / 16) * 16).max(16) as u16,
    )
}

/// RGB24 → NV12（BT.601 limited range，2×2 色度下采样）。
pub fn rgb_to_nv12(rgb: &[u8], width: usize, height: usize, out: &mut [u8]) -> Result<()> {
    let y_size = width * height;
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        bail!("NV12 需要偶数宽高: {width}x{height}");
    }
    if rgb.len() < y_size * 3 || out.len() < y_size * 3 / 2 {
        bail!("NV12 缓冲区长度不足");
    }
    for y in 0..height {
        for x in 0..width {
            let i = (y * width + x) * 3;
            let (r, g, b) = (rgb[i] as i32, rgb[i + 1] as i32, rgb[i + 2] as i32);
            let luma = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
            out[y * width + x] = luma.clamp(16, 235) as u8;
        }
    }
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let (mut r_sum, mut g_sum, mut b_sum) = (0i32, 0i32, 0i32);
            for dy in 0..2 {
                for dx in 0..2 {
                    let i = ((y + dy) * width + (x + dx)) * 3;
                    r_sum += rgb[i] as i32;
                    g_sum += rgb[i + 1] as i32;
                    b_sum += rgb[i + 2] as i32;
                }
            }
            let (r, g, b) = (r_sum / 4, g_sum / 4, b_sum / 4);
            let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
            let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
            let uv = y_size + (y / 2) * width + x;
            out[uv] = u.clamp(16, 240) as u8;
            out[uv + 1] = v.clamp(16, 240) as u8;
        }
    }
    Ok(())
}

/// 把宽/高打包为 Media Foundation 的 `UINT64` 属性（高 32 位 + 低 32 位）。
fn pack_u32(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | low as u64
}

fn make_variant(vt: VARENUM, raw: u64) -> VARIANT {
    let inner = VARIANT_0_0 {
        vt,
        wReserved1: 0,
        wReserved2: 0,
        wReserved3: 0,
        Anonymous: VARIANT_0_0_0 { llVal: raw as i64 },
    };
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(inner),
        },
    }
}

fn variant_bool(value: bool) -> VARIANT {
    make_variant(VT_BOOL, if value { 0xFFFF } else { 0 })
}

fn variant_u32(value: u32) -> VARIANT {
    make_variant(VT_UI4, value as u64)
}

/// 输出类型设置前的参数：低延迟模式、无 B 帧、CBR 码控（减小首帧延迟）。
unsafe fn configure_before_output_type(mft: &IMFTransform, bitrate: u32) {
    if let Ok(attributes) = mft.GetAttributes() {
        let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
    }
    let Ok(codec) = mft.cast::<ICodecAPI>() else {
        tracing::debug!("H.264 编码器未实现 ICodecAPI，沿用默认编码参数");
        return;
    };
    let settings: [(&GUID, VARIANT, &str); 5] = [
        (
            &CODECAPI_AVLowLatencyMode,
            variant_bool(true),
            "LowLatencyMode",
        ),
        (
            &CODECAPI_AVEncMPVDefaultBPictureCount,
            variant_u32(0),
            "BPictureCount=0",
        ),
        (
            &CODECAPI_AVEncCommonRateControlMode,
            make_variant(VT_UI4, eAVEncCommonRateControlMode_CBR.0 as u64),
            "RateControlMode=CBR",
        ),
        (
            &CODECAPI_AVEncCommonMeanBitRate,
            variant_u32(bitrate),
            "MeanBitRate",
        ),
        (
            &CODECAPI_AVEncCommonBufferSize,
            variant_u32((bitrate / 8).max(65536)),
            "BufferSize",
        ),
    ];
    for (guid, value, name) in settings {
        match codec.SetValue(guid, &value) {
            Ok(()) => tracing::info!(property = name, "H.264 编码器属性已设置"),
            Err(err) => tracing::debug!(property = name, %err, "H.264 编码器属性不支持"),
        }
    }
}

/// 输入类型设置后的参数：GOP、参考帧数与首帧强制关键帧。
unsafe fn configure_after_input_type(mft: &IMFTransform, fps: u32) {
    let Ok(codec) = mft.cast::<ICodecAPI>() else {
        return;
    };
    let gop = fps.clamp(1, 60) * 2;
    let settings: [(&GUID, VARIANT, &str); 3] = [
        (
            &CODECAPI_AVEncVideoMaxNumRefFrame,
            variant_u32(1),
            "MaxNumRefFrame=1",
        ),
        (&CODECAPI_AVEncMPVGOPSize, variant_u32(gop), "GOPSize"),
        (
            &CODECAPI_AVEncVideoForceKeyFrame,
            variant_u32(1),
            "ForceKeyFrame",
        ),
    ];
    for (guid, value, name) in settings {
        match codec.SetValue(guid, &value) {
            Ok(()) => tracing::info!(property = name, "H.264 编码器属性已设置"),
            Err(err) => tracing::debug!(property = name, %err, "H.264 编码器属性不支持"),
        }
    }
}

struct EncodeRequest {
    image: RgbImage,
    reply: mpsc::SyncSender<Result<Vec<u8>>>,
}

/// Windows Media Foundation H.264 编码器（后台线程 + 同步请求/响应）。
pub struct H264Encoder {
    tx: Option<mpsc::SyncSender<EncodeRequest>>,
    join: Option<JoinHandle<()>>,
    width: u16,
    height: u16,
    fps: u32,
    bitrate: Arc<AtomicU32>,
    force_keyframe: Arc<AtomicBool>,
}

impl H264Encoder {
    /// 创建固定尺寸的 H.264 编码器；`width`/`height` 需为 16 的倍数。
    pub fn new(width: u16, height: u16, fps: u32, bitrate: u32) -> Result<Self> {
        Self::new_with_preference(width, height, fps, bitrate, true)
    }

    /// `allow_hardware=false` 时跳过硬件 MFT，直接使用软件编码器（便于排查驱动/兼容性问题）。
    pub fn new_with_preference(
        width: u16,
        height: u16,
        fps: u32,
        bitrate: u32,
        allow_hardware: bool,
    ) -> Result<Self> {
        if width == 0 || height == 0 || !width.is_multiple_of(16) || !height.is_multiple_of(16) {
            bail!("H.264 编码尺寸需为 16 的正整数倍: {width}x{height}");
        }
        let fps = fps.clamp(1, 60);
        let bitrate = bitrate.clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS);
        let (tx, rx) = mpsc::sync_channel::<EncodeRequest>(2);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        // 首帧默认请求一次强制关键帧，确保解码端可立即开始解码。
        let force_keyframe = Arc::new(AtomicBool::new(true));
        let worker_flag = Arc::clone(&force_keyframe);
        let bitrate_state = Arc::new(AtomicU32::new(bitrate));
        let worker_bitrate = Arc::clone(&bitrate_state);
        let join = std::thread::Builder::new()
            .name("mz-win-h264".to_string())
            .spawn(move || {
                encoder_worker(
                    width,
                    height,
                    fps,
                    bitrate,
                    allow_hardware,
                    worker_flag,
                    worker_bitrate,
                    rx,
                    ready_tx,
                )
            })
            .context("启动 H.264 编码线程失败")?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                tx: Some(tx),
                join: Some(join),
                width,
                height,
                fps,
                bitrate: bitrate_state,
                force_keyframe,
            }),
            Ok(Err(message)) => {
                let _ = join.join();
                Err(anyhow!(message))
            }
            Err(_) => {
                let _ = join.join();
                Err(anyhow!("H.264 编码线程初始化中断"))
            }
        }
    }

    pub fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// 当前目标码率（bps，最后一次通过 [`set_bitrate`](Self::set_bitrate) 设置的值）。
    pub fn bitrate(&self) -> u32 {
        self.bitrate.load(Ordering::Acquire)
    }

    /// 动态调整目标码率（bps），在编码线程处理下一帧前通过 `CODECAPI_AVEncCommonMeanBitRate`
    /// 应用到正在运行的 Media Foundation 编码器，无需重建编码器。
    pub fn set_bitrate(&self, bitrate: u32) -> u32 {
        let clamped = bitrate.clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS);
        self.bitrate.store(clamped, Ordering::Release);
        clamped
    }

    /// 请求编码器在下一帧输出关键帧（IDR），用于响应主控端 RTCP PLI/FIR。
    pub fn request_key_frame(&self) {
        self.force_keyframe.store(true, Ordering::Release);
    }

    /// 编码一帧 RGB 画面（尺寸需与创建时一致），返回本次编码器可输出的 Annex-B 数据（可能为空）。
    pub fn encode(&self, image: RgbImage) -> Result<Vec<u8>> {
        if image.width != self.width || image.height != self.height {
            bail!(
                "H.264 输入尺寸不匹配: 期望 {}x{}，实际 {}x{}",
                self.width,
                self.height,
                image.width,
                image.height
            );
        }
        let tx = self.tx.as_ref().context("H.264 编码器已关闭")?;
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        tx.send(EncodeRequest {
            image,
            reply: reply_tx,
        })
        .context("发送 H.264 编码请求失败")?;
        reply_rx.recv().context("H.264 编码线程已退出")?
    }
}

impl Drop for H264Encoder {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn encoder_worker(
    width: u16,
    height: u16,
    fps: u32,
    bitrate: u32,
    allow_hardware: bool,
    force_keyframe: Arc<AtomicBool>,
    target_bitrate: Arc<AtomicU32>,
    rx: mpsc::Receiver<EncodeRequest>,
    ready_tx: mpsc::SyncSender<Result<(), String>>,
) {
    let mut com_initialized = false;
    let mut mf_started = false;
    let setup = || -> Result<MfEncoder> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            com_initialized = hr.is_ok();
            MFStartup(MF_VERSION, MFSTARTUP_LITE).context("MFStartup 失败")?;
            mf_started = true;
        }
        MfEncoder::new(
            width as u32,
            height as u32,
            fps,
            bitrate,
            force_keyframe,
            allow_hardware,
        )
    };
    let mut encoder = match setup() {
        Ok(encoder) => {
            let _ = ready_tx.send(Ok(()));
            encoder
        }
        Err(err) => {
            let _ = ready_tx.send(Err(format!("{err:#}")));
            if mf_started {
                unsafe {
                    let _ = MFShutdown();
                }
            }
            if com_initialized {
                unsafe {
                    CoUninitialize();
                }
            }
            return;
        }
    };

    let mut applied_bitrate = bitrate;
    while let Ok(req) = rx.recv() {
        let desired = target_bitrate
            .load(Ordering::Acquire)
            .clamp(MIN_BITRATE_BPS, MAX_BITRATE_BPS);
        if desired != applied_bitrate {
            match encoder.set_bitrate(desired) {
                Ok(()) => {
                    tracing::info!(
                        previous_bitrate = applied_bitrate,
                        bitrate = desired,
                        "H.264 编码器目标码率已动态更新"
                    );
                    applied_bitrate = desired;
                }
                Err(err) => {
                    tracing::warn!(%err, bitrate = desired, "动态更新 H.264 编码码率失败");
                    // 避免每一帧重复重试并刷日志；等待下一次码率变化再尝试。
                    applied_bitrate = desired;
                }
            }
        }
        let result = encoder.encode(&req.image);
        let _ = req.reply.send(result);
    }
    drop(encoder);
    if mf_started {
        unsafe {
            let _ = MFShutdown();
        }
    }
    if com_initialized {
        unsafe {
            CoUninitialize();
        }
    }
}

struct MfEncoder {
    mft: IMFTransform,
    codec: Option<ICodecAPI>,
    force_keyframe: Arc<AtomicBool>,
    width: u32,
    height: u32,
    frame_duration_ns: i64,
    frame_count: i64,
    output_size: u32,
    provides_samples: bool,
    nv12: Vec<u8>,
}

impl MfEncoder {
    fn new(
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        force_keyframe: Arc<AtomicBool>,
        allow_hardware: bool,
    ) -> Result<Self> {
        // 硬件编码 MFT 优先（含异步 MFT，激活后需解锁）；硬件不可用或初始化失败时回退软件 MFT。
        let hardware_pass: (&str, MFT_ENUM_FLAG) = (
            "hardware",
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        );
        let software_pass: (&str, MFT_ENUM_FLAG) = (
            "software",
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_LOCALMFT | MFT_ENUM_FLAG_SORTANDFILTER,
        );
        let passes: &[(&str, MFT_ENUM_FLAG)] = if allow_hardware {
            &[hardware_pass, software_pass]
        } else {
            &[software_pass]
        };
        let mut failures: Vec<String> = Vec::new();
        for &(pass, flags) in passes {
            let candidates = match enumerate_encoder_mfts(flags) {
                Ok(candidates) => candidates,
                Err(err) => {
                    tracing::debug!(pass, error = %format!("{err:#}"), "枚举 H.264 编码器 MFT 失败");
                    failures.push(format!("{pass} 枚举失败: {err:#}"));
                    continue;
                }
            };
            tracing::debug!(
                pass,
                count = candidates.len(),
                "枚举 Media Foundation H.264 编码器 MFT"
            );
            for activate in candidates {
                let name = mft_friendly_name(&activate);
                let vendor = mft_hardware_vendor(&activate);
                tracing::debug!(
                    pass,
                    encoder = %name,
                    vendor = vendor.as_deref().unwrap_or(""),
                    "尝试候选 H.264 编码器 MFT"
                );
                match Self::configure(
                    &activate,
                    width,
                    height,
                    fps,
                    bitrate,
                    Arc::clone(&force_keyframe),
                    &name,
                    pass,
                    vendor.as_deref(),
                ) {
                    Ok(encoder) => {
                        tracing::info!(
                            pass,
                            encoder = %name,
                            vendor = vendor.as_deref().unwrap_or(""),
                            width,
                            height,
                            fps,
                            bitrate,
                            "已选择 H.264 编码器 MFT"
                        );
                        return Ok(encoder);
                    }
                    Err(err) => {
                        tracing::warn!(
                            pass,
                            encoder = %name,
                            error = %format!("{err:#}"),
                            "候选 H.264 编码器 MFT 初始化失败，尝试下一个"
                        );
                        failures.push(format!("{name}[{pass}]: {err:#}"));
                    }
                }
            }
        }
        if failures.is_empty() {
            bail!("系统未找到可用的 H.264 编码器 MFT（需要 Media Foundation）");
        }
        bail!("没有可用的 H.264 编码器 MFT: {}", failures.join("; "))
    }

    #[allow(clippy::too_many_arguments)]
    fn configure(
        activate: &IMFActivate,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        force_keyframe: Arc<AtomicBool>,
        name: &str,
        pass: &str,
        vendor: Option<&str>,
    ) -> Result<Self> {
        unsafe {
            let mft: IMFTransform = activate
                .ActivateObject()
                .context("激活 H.264 编码器 MFT 失败")?;
            let mut async_mft = false;
            if let Ok(attributes) = mft.GetAttributes() {
                async_mft = attributes
                    .GetUINT32(&MF_TRANSFORM_ASYNC)
                    .map(|value| value != 0)
                    .unwrap_or(false);
                if async_mft {
                    attributes
                        .SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)
                        .context("解锁异步 H.264 编码器 MFT 失败")?;
                }
            }
            configure_before_output_type(&mft, bitrate);
            let output_type = MFCreateMediaType().context("创建输出媒体类型失败")?;
            output_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .context("设置输出主类型失败")?;
            output_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .context("设置 H.264 输出子类型失败")?;
            output_type
                .SetUINT32(&MF_MT_AVG_BITRATE, bitrate)
                .context("设置码率失败")?;
            output_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u32(width, height))
                .context("设置输出帧尺寸失败")?;
            output_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u32(fps, 1))
                .context("设置输出帧率失败")?;
            output_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .context("设置逐行扫描失败")?;
            // Baseline Profile：无 B 帧、低延迟，Android 兼容性最好。
            let _ = output_type.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32);
            let _ = output_type.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, fps.clamp(1, 60) * 2);
            mft.SetOutputType(0, &output_type, 0)
                .context("设置 H.264 输出类型失败")?;

            let input_type = MFCreateMediaType().context("创建输入媒体类型失败")?;
            input_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .context("设置输入主类型失败")?;
            input_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)
                .context("设置 NV12 输入子类型失败")?;
            input_type
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u32(width, height))
                .context("设置输入帧尺寸失败")?;
            input_type
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u32(fps, 1))
                .context("设置输入帧率失败")?;
            input_type
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .context("设置输入逐行扫描失败")?;
            mft.SetInputType(0, &input_type, 0)
                .context("设置 NV12 输入类型失败")?;
            configure_after_input_type(&mft, fps);

            let output_info = mft.GetOutputStreamInfo(0).context("读取输出流信息失败")?;
            let provides_samples =
                (output_info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
            let min_size = width.saturating_mul(height).saturating_mul(2);
            let output_size = output_info.cbSize.max(min_size).max(256 * 1024);

            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)
                .context("启动编码器流失败")?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)
                .context("通知编码器流开始失败")?;

            let codec = mft.cast::<ICodecAPI>().ok();
            tracing::info!(
                encoder = name,
                pass,
                vendor = vendor.unwrap_or("-"),
                async_mft,
                width,
                height,
                fps,
                bitrate,
                "Media Foundation H.264 编码器已初始化"
            );
            Ok(Self {
                mft,
                codec,
                force_keyframe,
                width,
                height,
                frame_duration_ns: 10_000_000 / fps.max(1) as i64,
                frame_count: 0,
                output_size,
                provides_samples,
                nv12: vec![0u8; (width * height * 3 / 2) as usize],
            })
        }
    }

    fn force_keyframe_now(&self) {
        let Some(codec) = &self.codec else {
            tracing::warn!("当前 H.264 编码器未实现 ICodecAPI，无法强制关键帧");
            return;
        };
        let value = variant_u32(1);
        match unsafe { codec.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &value) } {
            Ok(()) => tracing::info!("已强制下一帧输出 IDR 关键帧"),
            Err(err) => tracing::warn!(%err, "设置 ForceKeyFrame 失败"),
        }
    }

    /// 在线更新 CBR 目标码率（不重建 MFT）。
    fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        let Some(codec) = &self.codec else {
            bail!("当前 H.264 编码器未实现 ICodecAPI，无法动态调整码率");
        };
        let value = variant_u32(bitrate);
        let buffer_size = variant_u32((bitrate / 8).max(65536));
        unsafe {
            codec
                .SetValue(&CODECAPI_AVEncCommonMeanBitRate, &value)
                .context("设置动态 MeanBitRate 失败")?;
            if let Err(err) = codec.SetValue(&CODECAPI_AVEncCommonBufferSize, &buffer_size) {
                tracing::debug!(%err, "动态更新 H.264 BufferSize 不受支持");
            }
        }
        Ok(())
    }

    fn encode(&mut self, image: &RgbImage) -> Result<Vec<u8>> {
        if self.force_keyframe.swap(false, Ordering::AcqRel) {
            self.force_keyframe_now();
        }
        rgb_to_nv12(
            &image.data,
            self.width as usize,
            self.height as usize,
            &mut self.nv12,
        )?;
        let timestamp = self.frame_count * self.frame_duration_ns;
        self.frame_count += 1;
        unsafe {
            let buffer =
                MFCreateMemoryBuffer(self.nv12.len() as u32).context("创建输入缓冲失败")?;
            {
                let mut ptr: *mut u8 = std::ptr::null_mut();
                buffer
                    .Lock(&mut ptr, None, None)
                    .context("锁定输入缓冲失败")?;
                std::ptr::copy_nonoverlapping(self.nv12.as_ptr(), ptr, self.nv12.len());
                buffer.Unlock().context("解锁输入缓冲失败")?;
            }
            buffer
                .SetCurrentLength(self.nv12.len() as u32)
                .context("设置输入缓冲长度失败")?;
            let sample = MFCreateSample().context("创建输入样本失败")?;
            sample.AddBuffer(&buffer).context("挂载输入缓冲失败")?;
            sample
                .SetSampleTime(timestamp)
                .context("设置样本时间失败")?;
            sample
                .SetSampleDuration(self.frame_duration_ns)
                .context("设置样本时长失败")?;
            self.mft
                .ProcessInput(0, &sample, 0)
                .context("H.264 编码输入失败")?;
        }
        self.drain_output()
    }

    fn drain_output(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let mut status = 0u32;
            let output_sample = if self.provides_samples {
                None
            } else {
                Some(unsafe { make_output_sample(self.output_size) }?)
            };
            let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(output_sample),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let result = unsafe { self.mft.ProcessOutput(0, &mut buffers, &mut status) };
            // 无论成功失败都取回样本/事件，避免 ManuallyDrop 泄漏 COM 引用。
            let sample = unsafe { ManuallyDrop::take(&mut buffers[0].pSample) };
            let events = unsafe { ManuallyDrop::take(&mut buffers[0].pEvents) };
            drop(events);
            match result {
                Ok(()) => {
                    if let Some(sample) = sample {
                        let bytes = unsafe { read_sample_bytes(&sample) }?;
                        out.extend_from_slice(&bytes);
                    }
                }
                Err(err) if err.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => break,
                Err(err) => return Err(err).context("H.264 编码输出失败"),
            }
            let _ = status;
        }
        Ok(out)
    }
}

fn enumerate_encoder_mfts(flags: MFT_ENUM_FLAG) -> Result<Vec<IMFActivate>> {
    unsafe {
        let output_info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let mut activates_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            None,
            Some(&output_info),
            &mut activates_ptr,
            &mut count,
        )
        .context("枚举 Media Foundation H.264 编码器失败")?;
        if activates_ptr.is_null() || count == 0 {
            return Ok(Vec::new());
        }
        let mut result = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let item = std::ptr::read(activates_ptr.add(i));
            if let Some(item) = item {
                result.push(item);
            }
        }
        CoTaskMemFree(Some(activates_ptr as *const core::ffi::c_void));
        Ok(result)
    }
}

fn mft_friendly_name(activate: &IMFActivate) -> String {
    mft_string_attribute(activate, &MFT_FRIENDLY_NAME_Attribute)
        .unwrap_or_else(|| "未知编码器".to_string())
}

fn mft_hardware_vendor(activate: &IMFActivate) -> Option<String> {
    mft_string_attribute(activate, &MFT_ENUM_HARDWARE_VENDOR_ID_Attribute)
}

fn mft_string_attribute(activate: &IMFActivate, key: &GUID) -> Option<String> {
    unsafe {
        let attributes: IMFAttributes = activate.cast().ok()?;
        let mut buf = [0u16; 256];
        let mut len = 0u32;
        attributes.GetString(key, &mut buf, Some(&mut len)).ok()?;
        let len = (len as usize).min(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]);
        let text = text.trim_end_matches('\0').to_string();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

unsafe fn make_output_sample(size: u32) -> Result<IMFSample> {
    let buffer = MFCreateMemoryBuffer(size).context("创建输出缓冲失败")?;
    let sample = MFCreateSample().context("创建输出样本失败")?;
    sample.AddBuffer(&buffer).context("挂载输出缓冲失败")?;
    Ok(sample)
}

unsafe fn read_sample_bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    let contiguous = sample
        .ConvertToContiguousBuffer()
        .context("读取输出缓冲失败")?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut len = 0u32;
    contiguous
        .Lock(&mut ptr, None, Some(&mut len))
        .context("锁定输出缓冲失败")?;
    let data = if len > 0 && !ptr.is_null() {
        std::slice::from_raw_parts(ptr, len as usize).to_vec()
    } else {
        Vec::new()
    };
    let _ = contiguous.Unlock();
    Ok(data)
}

/// 检查 Annex-B 码流中是否包含指定 NAL 类型（`nal_type` 为低 5 位，例如 5=IDR、7=SPS、8=PPS）。
#[allow(dead_code)]
pub fn contains_nal_type(stream: &[u8], nal_type: u8) -> bool {
    let mut i = 0usize;
    while i + 3 < stream.len() {
        let start_len = if stream[i] == 0 && stream[i + 1] == 0 {
            if stream[i + 2] == 1 {
                3
            } else if stream[i + 2] == 0 && stream[i + 3] == 1 {
                4
            } else {
                i += 1;
                continue;
            }
        } else {
            i += 1;
            continue;
        };
        let header = i + start_len;
        if header < stream.len() && (stream[header] & 0x1f) == nal_type {
            return true;
        }
        i = header;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_image(width: u16, height: u16, shift: u8) -> RgbImage {
        let mut data = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height {
            for x in 0..width {
                let cell = (((x + shift as u16) / 16) + (y / 16)) % 2;
                if cell == 0 {
                    data.extend_from_slice(&[220, 40, 40]);
                } else {
                    data.extend_from_slice(&[30, 200, 240]);
                }
            }
        }
        RgbImage::new(width, height, data).unwrap()
    }

    #[test]
    fn nv12_conversion_layout_and_ranges() {
        let rgb = vec![255u8, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255]; // 2x2
        let mut nv12 = vec![0u8; 6];
        rgb_to_nv12(&rgb, 2, 2, &mut nv12).unwrap();
        assert_eq!(nv12.len(), 6);
        assert!(nv12[0] > 16 && nv12[0] <= 235, "Y 应在 limited range 内");
        assert!(nv12[4] >= 16 && nv12[4] <= 240, "U 应在范围内");
        assert!(nv12[5] >= 16 && nv12[5] <= 240, "V 应在范围内");
        assert!(rgb_to_nv12(&rgb, 3, 2, &mut nv12).is_err());
    }

    #[test]
    fn crop_to_multiple_of_16_drops_odd_tail() {
        let img = test_image(80, 45, 0);
        let cropped = crop_to_multiple_of_16(&img).unwrap();
        assert_eq!((cropped.width, cropped.height), (80, 32));
        let scaled = mz_core::image::scale_down(&test_image(230, 108, 0), 128);
        let dims = video_dimensions(230, 108, 128);
        let cropped = crop_to_multiple_of_16(&scaled).unwrap();
        assert_eq!((cropped.width, cropped.height), dims);
        assert_eq!(dims.0 % 16, 0);
        assert_eq!(dims.1 % 16, 0);
    }

    #[test]
    fn encodes_annexb_h264_with_sps_pps_and_idr() {
        let width = 320u16;
        let height = 240u16;
        let encoder = H264Encoder::new(width, height, 10, 800_000).expect("创建 H.264 编码器失败");
        let mut stream = Vec::new();
        for i in 0..10u8 {
            let out = encoder
                .encode(test_image(width, height, i * 4))
                .expect("H.264 编码失败");
            stream.extend_from_slice(&out);
        }
        assert!(!stream.is_empty(), "编码器没有输出 H.264 数据");
        let has_start_code = stream.windows(4).any(|w| w == [0, 0, 0, 1])
            || stream.windows(3).any(|w| w == [0, 0, 1]);
        assert!(has_start_code, "输出不是 Annex-B 码流");
        assert!(contains_nal_type(&stream, 7), "缺少 SPS");
        assert!(contains_nal_type(&stream, 8), "缺少 PPS");
        assert!(contains_nal_type(&stream, 5), "缺少 IDR 关键帧");
    }

    #[test]
    fn set_bitrate_updates_target_and_keeps_encoding() {
        let width = 320u16;
        let height = 240u16;
        let encoder = H264Encoder::new(width, height, 10, 800_000).expect("创建 H.264 编码器失败");
        assert_eq!(encoder.bitrate(), 800_000);
        let first = encoder
            .encode(test_image(width, height, 0))
            .expect("首帧编码失败");
        assert!(contains_nal_type(&first, 5), "首帧应为 IDR 关键帧");
        assert_eq!(encoder.set_bitrate(400_000), 400_000);
        assert_eq!(encoder.bitrate(), 400_000);
        let mut stream = Vec::new();
        for i in 1..=6u8 {
            let out = encoder
                .encode(test_image(width, height, i * 4))
                .expect("调整码率后编码失败");
            stream.extend_from_slice(&out);
        }
        assert!(!stream.is_empty(), "动态调整码率后仍应持续输出码流");
        assert_eq!(encoder.set_bitrate(10), MIN_BITRATE_BPS);
        assert_eq!(encoder.set_bitrate(100_000_000), MAX_BITRATE_BPS);
    }

    #[test]
    fn request_key_frame_forces_idr() {
        let width = 320u16;
        let height = 240u16;
        let encoder = H264Encoder::new(width, height, 10, 800_000).expect("创建 H.264 编码器失败");
        let first = encoder
            .encode(test_image(width, height, 0))
            .expect("首帧编码失败");
        assert!(contains_nal_type(&first, 5), "首帧应为 IDR 关键帧");
        let mut saw_inter = false;
        for i in 1..=6u8 {
            let out = encoder
                .encode(test_image(width, height, i * 4))
                .expect("编码失败");
            if !contains_nal_type(&out, 5) {
                saw_inter = true;
                break;
            }
        }
        assert!(saw_inter, "连续编码应出现非 IDR 帧");
        encoder.request_key_frame();
        let forced = encoder
            .encode(test_image(width, height, 40))
            .expect("强制关键帧编码失败");
        assert!(contains_nal_type(&forced, 5), "请求关键帧后下一帧应为 IDR");
    }
}
