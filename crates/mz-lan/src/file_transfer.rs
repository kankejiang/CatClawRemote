//! 文件传输后端（T3.9）：`control` DataChannel 承载 offer/accept/reject/complete/result，
//! `file` DataChannel 承载 64KB 分块；接收端支持 SHA-256 校验与跨会话断点续传。
//!
//! 安全约束：
//! - 文件名经 `mz_core::file::sanitize_file_name` 校验（拒绝路径穿越、非法字符与 Windows 保留名）；
//! - 只能写入配置的接收目录（目录在创建时 canonicalize 并校验 parent）；
//! - 拒绝覆盖已存在的同名不同内容文件；临时分片按内容哈希命名（`.mz-<hash>.part`）；
//! - 单文件大小受 `FileReceiveConfig::max_file_size` 限制；
//! - 完成后校验大小与 SHA-256，再原子重命名到最终文件名。

use anyhow::{anyhow, bail, Context, Result};
use bytes::BytesMut;
use mz_core::file::{
    available_space, decode_file_chunk, encode_file_chunk, partial_file_name, sha256_file,
    validate_file_id, validate_file_offer, DEFAULT_MAX_FILE_SIZE, FILE_CHUNK_SIZE, MAX_FILE_ID_LEN,
};
use mz_core::stream::ControlMessage;
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelState};

/// 接收端配置。
#[derive(Clone, Debug)]
pub struct FileReceiveConfig {
    /// 接收文件保存目录（不存在时自动创建）。
    pub output_dir: PathBuf,
    /// 单文件最大字节数（默认 4 GiB）。
    pub max_file_size: u64,
    /// 磁盘空间预检保留余量（字节，默认 0）：接收前要求可用空间不少于“待接收字节数 + 余量”。
    pub min_free_bytes: u64,
}

impl FileReceiveConfig {
    pub fn new(output_dir: impl Into<PathBuf>) -> Self {
        Self {
            output_dir: output_dir.into(),
            max_file_size: DEFAULT_MAX_FILE_SIZE,
            min_free_bytes: 0,
        }
    }

    pub fn with_max_file_size(mut self, max_file_size: u64) -> Self {
        self.max_file_size = max_file_size;
        self
    }

    pub fn with_min_free_bytes(mut self, min_free_bytes: u64) -> Self {
        self.min_free_bytes = min_free_bytes;
        self
    }
}

/// 当前接收进度快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProgress {
    pub id: String,
    pub received: u64,
    pub size: u64,
}

/// 文件发送控制句柄（可克隆）：支持暂停/继续与取消；取消会通知接收端保留已收分片用于断点续传。
#[derive(Clone, Default)]
pub struct FileTransferControl {
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl FileTransferControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::Release);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Release);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// 等待取消标志置位（50ms 轮询；用于在等待对端控制回复时响应取消）。
    async fn wait_cancelled(&self) {
        while !self.is_cancelled() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// 文件发送进度快照（供发送端进度回调使用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSendProgress {
    pub total_bytes: u64,
    /// 已发送/已确认接收端持有的字节数（含断点续传起点）。
    pub sent_bytes: u64,
    pub resumed_from: u64,
    pub chunks_sent: u64,
}

struct ActiveReceive {
    id: String,
    size: u64,
    sha256: String,
    part_path: PathBuf,
    final_path: PathBuf,
    file: File,
    next_seq: u32,
    received: u64,
}

/// 文件接收状态机：`on_control` 处理控制消息，`on_chunk` 处理 `file` DataChannel 二进制分块。
///
/// 返回值是需回传给对端的控制消息（由调用方经 `control` DataChannel 发送）。
pub struct FileReceiver {
    config: FileReceiveConfig,
    active: Option<ActiveReceive>,
    results: VecDeque<(String, ControlMessage)>,
}

impl FileReceiver {
    /// 创建接收端并确保输出目录存在（canonicalize 后限定所有写入都在该目录内）。
    pub fn new(config: FileReceiveConfig) -> Result<Self> {
        fs::create_dir_all(&config.output_dir)
            .with_context(|| format!("创建文件接收目录失败: {}", config.output_dir.display()))?;
        let output_dir = fs::canonicalize(&config.output_dir).context("解析文件接收目录失败")?;
        Ok(Self {
            config: FileReceiveConfig {
                output_dir,
                max_file_size: config.max_file_size,
                min_free_bytes: config.min_free_bytes,
            },
            active: None,
            results: VecDeque::new(),
        })
    }

    pub fn output_dir(&self) -> &Path {
        &self.config.output_dir
    }

    /// 当前是否正在接收文件。
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// 当前接收进度（无进行中传输时为 `None`）。
    pub fn progress(&self) -> Option<FileProgress> {
        self.active.as_ref().map(|active| FileProgress {
            id: active.id.clone(),
            received: active.received,
            size: active.size,
        })
    }

    /// 处理来自 `control` DataChannel 的控制消息；仅文件传输相关消息会返回回复。
    pub fn on_control(&mut self, message: ControlMessage) -> Option<ControlMessage> {
        match message {
            ControlMessage::FileOffer {
                id,
                name,
                size,
                sha256,
            } => Some(self.handle_offer(id, name, size, sha256)),
            ControlMessage::FileComplete { id } => self.handle_complete(id),
            ControlMessage::FileCancel { id } => self.handle_cancel(&id),
            _ => None,
        }
    }

    /// 处理来自 `file` DataChannel 的二进制分块；完成/出错时返回 `FileResult`。
    pub fn on_chunk(&mut self, data: &[u8]) -> Option<ControlMessage> {
        let Some(chunk) = decode_file_chunk(data) else {
            return self.fail_active("invalid_chunk", false);
        };
        let active = self.active.as_mut()?;
        let same_id = chunk.file_id == active.id;
        let seq = chunk.seq;
        let next_seq = active.next_seq;
        let size = active.size;
        let received = active.received;
        if !same_id {
            return None;
        }
        if seq < next_seq {
            // 重复分块（例如重传），忽略。
            return None;
        }
        if seq > next_seq {
            return self.fail_active("sequence_error", false);
        }
        let end = received.saturating_add(chunk.payload.len() as u64);
        if end > size || (chunk.payload.len() < FILE_CHUNK_SIZE && end != size) {
            return self.fail_active("size_mismatch", false);
        }
        let active = self.active.as_mut()?;
        if active.file.write_all(chunk.payload).is_err() {
            return self.fail_active("io_error", false);
        }
        active.received = end;
        active.next_seq = seq.saturating_add(1);
        if end == size {
            return self.finalize_active();
        }
        None
    }

    fn handle_offer(
        &mut self,
        id: String,
        name: String,
        size: u64,
        sha256: String,
    ) -> ControlMessage {
        let reply_id = safe_reply_id(&id);
        let validated = match validate_file_offer(&id, &name, size, &sha256) {
            Ok(validated) => validated,
            Err(err) => {
                return ControlMessage::FileReject {
                    id: reply_id,
                    reason: err.reason().to_string(),
                };
            }
        };
        if self.active.is_some() {
            return ControlMessage::FileReject {
                id: validated.id,
                reason: "busy".to_string(),
            };
        }
        if validated.size > self.config.max_file_size
            || validated.size / FILE_CHUNK_SIZE as u64 > u32::MAX as u64
        {
            return ControlMessage::FileReject {
                id: validated.id,
                reason: "too_large".to_string(),
            };
        }
        let final_path = self.config.output_dir.join(&validated.name);
        if final_path.parent() != Some(self.config.output_dir.as_path()) {
            return ControlMessage::FileReject {
                id: validated.id,
                reason: "invalid_name".to_string(),
            };
        }
        if let Ok(meta) = fs::symlink_metadata(&final_path) {
            if meta.file_type().is_file() && meta.len() == validated.size {
                if let Ok((len, hash)) = sha256_file(&final_path) {
                    if len == validated.size && hash == validated.sha256 {
                        // 目标文件已完整存在且内容一致：告知从末尾续传（发送方不再发分块）。
                        self.remember_result(validated.id.clone(), true, None);
                        return ControlMessage::FileAccept {
                            id: validated.id,
                            offset: validated.size,
                        };
                    }
                }
            }
            return ControlMessage::FileReject {
                id: validated.id,
                reason: "destination_exists".to_string(),
            };
        }
        let part_name = match partial_file_name(&validated.sha256) {
            Ok(name) => name,
            Err(err) => {
                return ControlMessage::FileReject {
                    id: validated.id,
                    reason: err.reason().to_string(),
                };
            }
        };
        let part_path = self.config.output_dir.join(part_name);
        if let Ok(meta) = fs::symlink_metadata(&part_path) {
            if !meta.file_type().is_file() {
                return ControlMessage::FileReject {
                    id: validated.id,
                    reason: "destination_exists".to_string(),
                };
            }
        }
        let prepared = match self.prepare_partial(
            &part_path,
            validated.size,
            &validated.sha256,
            &final_path,
        ) {
            Ok(prepared) => prepared,
            Err(_) => {
                return ControlMessage::FileReject {
                    id: validated.id,
                    reason: "io_error".to_string(),
                };
            }
        };
        if prepared.finalized {
            self.remember_result(validated.id.clone(), true, None);
            return ControlMessage::FileAccept {
                id: validated.id,
                offset: prepared.offset,
            };
        }
        // 磁盘空间预检：在打开/写入分片前确认剩余空间足够（已有断点分片计入 offset）。
        let needed = validated.size.saturating_sub(prepared.offset);
        match available_space(&self.config.output_dir) {
            Ok(free) if free.saturating_sub(self.config.min_free_bytes) < needed => {
                tracing::warn!(
                    file_id = %validated.id,
                    needed,
                    available = free,
                    min_free = self.config.min_free_bytes,
                    "接收端磁盘空间不足，拒绝 file_offer"
                );
                return ControlMessage::FileReject {
                    id: validated.id,
                    reason: "insufficient_space".to_string(),
                };
            }
            Ok(_) => {}
            Err(err) => {
                tracing::debug!(%err, "查询接收目录可用空间失败，跳过磁盘空间预检");
            }
        }
        let mut file = match OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .read(false)
            .open(&part_path)
        {
            Ok(file) => file,
            Err(_) => {
                return ControlMessage::FileReject {
                    id: validated.id,
                    reason: "io_error".to_string(),
                };
            }
        };
        if file
            .set_len(prepared.offset)
            .and_then(|_| file.seek(SeekFrom::Start(prepared.offset)).map(|_| ()))
            .is_err()
        {
            return ControlMessage::FileReject {
                id: validated.id,
                reason: "io_error".to_string(),
            };
        }
        let next_seq = (prepared.offset / FILE_CHUNK_SIZE as u64) as u32;
        self.active = Some(ActiveReceive {
            id: validated.id.clone(),
            size: validated.size,
            sha256: validated.sha256,
            part_path,
            final_path,
            file,
            next_seq,
            received: prepared.offset,
        });
        ControlMessage::FileAccept {
            id: validated.id,
            offset: prepared.offset,
        }
    }

    /// 发送方取消传输：同步并保留 `.mz-*.part` 分片（下次同内容 offer 断点续传），清除当前活动状态。
    fn handle_cancel(&mut self, id: &str) -> Option<ControlMessage> {
        if let Some(active) = self.active.as_ref() {
            if active.id == id {
                if let Some(active) = self.active.take() {
                    let _ = active.file.sync_all();
                }
                tracing::debug!(file_id = id, "文件传输已被发送方取消，保留分片用于断点续传");
            }
        }
        None
    }

    fn handle_complete(&mut self, id: String) -> Option<ControlMessage> {
        if let Some(active) = self.active.as_ref() {
            if active.id == id {
                if active.received == active.size {
                    // 零字节文件无分块，收到 complete 时再落盘校验。
                    return self.finalize_active();
                }
                // 控制与文件通道属于不同 SCTP 流，complete 可能先于最后分块到达：等待分块自动完成。
                return None;
            }
        }
        if let Some((_, result)) = self.results.iter().find(|(result_id, _)| *result_id == id) {
            return Some(result.clone());
        }
        Some(ControlMessage::FileResult {
            id: safe_reply_id(&id),
            ok: false,
            reason: Some("unknown_file".to_string()),
        })
    }

    fn prepare_partial(
        &self,
        part_path: &Path,
        size: u64,
        sha256: &str,
        final_path: &Path,
    ) -> io::Result<PreparedPartial> {
        let meta = match fs::symlink_metadata(part_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Ok(PreparedPartial {
                    offset: 0,
                    finalized: false,
                });
            }
            Err(err) => return Err(err),
        };
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "partial path is not a regular file",
            ));
        }
        let len = meta.len();
        if len == size {
            if let Ok((actual_len, actual_hash)) = sha256_file(part_path) {
                if actual_len == size && actual_hash == sha256 {
                    fs::rename(part_path, final_path)?;
                    return Ok(PreparedPartial {
                        offset: size,
                        finalized: true,
                    });
                }
            }
            fs::remove_file(part_path)?;
            return Ok(PreparedPartial {
                offset: 0,
                finalized: false,
            });
        }
        if len > size {
            fs::remove_file(part_path)?;
            return Ok(PreparedPartial {
                offset: 0,
                finalized: false,
            });
        }
        // 仅保留完整的 64KB 分块，丢弃崩溃可能留下的未完整尾块。
        let aligned = (len / FILE_CHUNK_SIZE as u64) * FILE_CHUNK_SIZE as u64;
        if aligned != len {
            let file = OpenOptions::new().write(true).open(part_path)?;
            file.set_len(aligned)?;
        }
        Ok(PreparedPartial {
            offset: aligned,
            finalized: false,
        })
    }

    fn fail_active(&mut self, reason: &str, remove_partial: bool) -> Option<ControlMessage> {
        let active = self.active.take()?;
        let id = active.id.clone();
        let part_path = active.part_path.clone();
        drop(active);
        if remove_partial {
            let _ = fs::remove_file(&part_path);
        }
        Some(self.remember_result(id, false, Some(reason.to_string())))
    }

    fn finalize_active(&mut self) -> Option<ControlMessage> {
        let active = self.active.take()?;
        let ActiveReceive {
            id,
            size,
            sha256,
            part_path,
            final_path,
            file,
            ..
        } = active;
        let _ = file.sync_all();
        drop(file);
        let verified = match sha256_file(&part_path) {
            Ok((len, hash)) => len == size && hash == sha256,
            Err(_) => {
                return Some(self.remember_result(id, false, Some("io_error".to_string())));
            }
        };
        if !verified {
            let _ = fs::remove_file(&part_path);
            return Some(self.remember_result(id, false, Some("hash_mismatch".to_string())));
        }
        if fs::symlink_metadata(&final_path).is_ok() {
            let _ = fs::remove_file(&part_path);
            return Some(self.remember_result(id, false, Some("destination_exists".to_string())));
        }
        match fs::rename(&part_path, &final_path) {
            Ok(()) => Some(self.remember_result(id, true, None)),
            Err(_) => Some(self.remember_result(id, false, Some("io_error".to_string()))),
        }
    }

    fn remember_result(&mut self, id: String, ok: bool, reason: Option<String>) -> ControlMessage {
        let message = ControlMessage::FileResult {
            id: id.clone(),
            ok,
            reason,
        };
        if self.results.len() >= 16 {
            self.results.pop_front();
        }
        self.results.push_back((id, message.clone()));
        message
    }
}

struct PreparedPartial {
    offset: u64,
    finalized: bool,
}

fn safe_reply_id(id: &str) -> String {
    id.chars().take(MAX_FILE_ID_LEN).collect()
}

/// 将接收端拒绝原因转换为发送端可读错误信息（磁盘空间不足/用户拒绝给出中文说明）。
fn describe_file_reject(reason: &str) -> String {
    match reason {
        "insufficient_space" => "接收端磁盘空间不足（insufficient_space）".to_string(),
        "user_rejected" => "接收端用户拒绝接收文件（user_rejected）".to_string(),
        _ => format!("接收端拒绝文件传输: {reason}"),
    }
}

/// 文件发送结果摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSendReport {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// 从接收端断点（字节偏移）开始发送的起点；0 表示从头传输。
    pub resumed_from: u64,
    pub chunks_sent: u64,
}

/// 经 `control` + `file` DataChannel 发送一个文件（阻塞至接收端返回 `FileResult` 或超时）。
///
/// 发送前流式计算 SHA-256；等待 `FileAccept` 的 `offset` 实现断点续传（64KB 分块对齐）；
/// 整个流程受 `limit` 总超时约束。调用方应独占 `control` 通道的 `poll()` 直到完成。
pub async fn send_file(
    control: &Arc<dyn DataChannel>,
    file_channel: &Arc<dyn DataChannel>,
    path: &Path,
    file_id: &str,
    limit: Duration,
) -> Result<FileSendReport> {
    let transfer = FileTransferControl::new();
    send_file_controlled(
        control,
        file_channel,
        path,
        file_id,
        limit,
        &transfer,
        |_| {},
    )
    .await
}

/// 带进度回调与暂停/取消控制的文件发送（`on_progress` 在发送循环中同步调用）。
pub async fn send_file_controlled<F>(
    control: &Arc<dyn DataChannel>,
    file_channel: &Arc<dyn DataChannel>,
    path: &Path,
    file_id: &str,
    limit: Duration,
    transfer: &FileTransferControl,
    on_progress: F,
) -> Result<FileSendReport>
where
    F: FnMut(FileSendProgress),
{
    timeout(
        limit,
        send_file_inner(control, file_channel, path, file_id, transfer, on_progress),
    )
    .await
    .map_err(|_| anyhow!("文件传输超时"))?
}

async fn send_file_inner<F>(
    control: &Arc<dyn DataChannel>,
    file_channel: &Arc<dyn DataChannel>,
    path: &Path,
    file_id: &str,
    transfer: &FileTransferControl,
    mut on_progress: F,
) -> Result<FileSendReport>
where
    F: FnMut(FileSendProgress),
{
    validate_file_id(file_id).map_err(|err| anyhow!("无效的文件 ID: {err}"))?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("文件路径缺少有效 UTF-8 文件名"))?
        .to_string();
    let meta =
        fs::metadata(path).with_context(|| format!("读取待发送文件失败: {}", path.display()))?;
    if !meta.is_file() {
        bail!("仅支持发送普通文件");
    }
    let size = meta.len();
    let (actual_len, sha256) =
        sha256_file(path).with_context(|| format!("计算文件 SHA-256 失败: {}", path.display()))?;
    if actual_len != size {
        bail!("文件在计算摘要期间发生变化");
    }
    let validated = validate_file_offer(file_id, &name, size, &sha256)
        .map_err(|err| anyhow!("文件参数无效: {err}"))?;
    ensure_channel_open(control)
        .await
        .context("control DataChannel 未就绪")?;
    ensure_channel_open(file_channel)
        .await
        .context("file DataChannel 未就绪")?;
    let offer = ControlMessage::FileOffer {
        id: validated.id.clone(),
        name: validated.name.clone(),
        size,
        sha256: validated.sha256.clone(),
    };
    control
        .send_text(&offer.to_json()?)
        .await
        .context("发送 file_offer 失败")?;
    let offset = loop {
        if transfer.is_cancelled() {
            send_file_cancel(control, &validated.id).await;
            bail!("文件传输已取消");
        }
        tokio::select! {
            message = next_control_message(control) => match message? {
                ControlMessage::FileAccept { id, offset } if id == validated.id => break offset,
                ControlMessage::FileReject { id, reason } if id == validated.id => {
                    bail!("{}", describe_file_reject(&reason));
                }
                other => tracing::debug!(kind = other.kind(), "等待 file_accept 时忽略控制消息"),
            },
            _ = transfer.wait_cancelled() => {
                send_file_cancel(control, &validated.id).await;
                bail!("文件传输已取消");
            }
        }
    };
    if offset > size || ((offset % FILE_CHUNK_SIZE as u64) != 0 && offset != size) {
        bail!("接收端返回的断点偏移无效: {offset}/{size}");
    }
    let mut file = File::open(path).context("打开待发送文件失败")?;
    file.seek(SeekFrom::Start(offset))
        .context("定位文件断点失败")?;
    let mut buffer = vec![0u8; FILE_CHUNK_SIZE];
    let mut sent = offset;
    let mut chunks_sent = 0u64;
    let mut seq = (offset / FILE_CHUNK_SIZE as u64) as u32;
    on_progress(FileSendProgress {
        total_bytes: size,
        sent_bytes: offset,
        resumed_from: offset,
        chunks_sent: 0,
    });
    while sent < size {
        if transfer.is_cancelled() {
            send_file_cancel(control, &validated.id).await;
            bail!("文件传输已取消");
        }
        while transfer.is_paused() {
            if transfer.is_cancelled() {
                send_file_cancel(control, &validated.id).await;
                bail!("文件传输已取消");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let want = ((size - sent) as usize).min(FILE_CHUNK_SIZE);
        file.read_exact(&mut buffer[..want])
            .context("读取待发送文件失败")?;
        let encoded = encode_file_chunk(&validated.id, seq, &buffer[..want])
            .map_err(|err| anyhow!("编码文件分块失败: {err}"))?;
        file_channel
            .send(BytesMut::from(encoded.as_slice()))
            .await
            .context("发送文件分块失败")?;
        sent += want as u64;
        seq = seq.saturating_add(1);
        chunks_sent += 1;
        on_progress(FileSendProgress {
            total_bytes: size,
            sent_bytes: sent,
            resumed_from: offset,
            chunks_sent,
        });
    }
    if transfer.is_cancelled() {
        send_file_cancel(control, &validated.id).await;
        bail!("文件传输已取消");
    }
    control
        .send_text(
            &ControlMessage::FileComplete {
                id: validated.id.clone(),
            }
            .to_json()?,
        )
        .await
        .context("发送 file_complete 失败")?;
    loop {
        match next_control_message(control).await? {
            ControlMessage::FileResult { id, ok, reason } if id == validated.id => {
                if ok {
                    return Ok(FileSendReport {
                        id: validated.id,
                        name: validated.name,
                        size,
                        sha256: validated.sha256,
                        resumed_from: offset,
                        chunks_sent,
                    });
                }
                bail!(
                    "文件校验失败: {}",
                    reason.unwrap_or_else(|| "unknown".to_string())
                );
            }
            other => tracing::debug!(kind = other.kind(), "等待 file_result 时忽略控制消息"),
        }
    }
}

async fn send_file_cancel(control: &Arc<dyn DataChannel>, file_id: &str) {
    if let Ok(json) = (ControlMessage::FileCancel {
        id: file_id.to_string(),
    })
    .to_json()
    {
        let _ = timeout(Duration::from_secs(1), control.send_text(&json)).await;
    }
}

async fn ensure_channel_open(dc: &Arc<dyn DataChannel>) -> Result<()> {
    if matches!(dc.ready_state().await, Ok(RTCDataChannelState::Open)) {
        return Ok(());
    }
    loop {
        match dc.poll().await {
            Some(DataChannelEvent::OnOpen) => return Ok(()),
            Some(DataChannelEvent::OnClose) | None => bail!("DataChannel 已关闭"),
            _ => {}
        }
    }
}

async fn next_control_message(control: &Arc<dyn DataChannel>) -> Result<ControlMessage> {
    loop {
        match control.poll().await {
            Some(DataChannelEvent::OnMessage(message)) if message.is_string => {
                let text = String::from_utf8_lossy(&message.data);
                match ControlMessage::from_json(&text) {
                    Ok(parsed) => return Ok(parsed),
                    Err(err) => tracing::debug!(%err, "忽略无法解析的控制消息"),
                }
            }
            Some(DataChannelEvent::OnClose) | None => {
                bail!("DataChannel 在等待文件响应时关闭");
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mz_core::file::{sha256_hex, FILE_CHUNK_SIZE};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mz-file-transfer-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn offer(id: &str, name: &str, data: &[u8]) -> ControlMessage {
        ControlMessage::FileOffer {
            id: id.to_string(),
            name: name.to_string(),
            size: data.len() as u64,
            sha256: sha256_hex(data),
        }
    }

    fn feed_chunks(
        receiver: &mut FileReceiver,
        id: &str,
        data: &[u8],
        start_seq: usize,
    ) -> Option<ControlMessage> {
        let chunks: Vec<&[u8]> = data.chunks(FILE_CHUNK_SIZE).collect();
        let mut reply = None;
        for (index, chunk) in chunks.iter().enumerate().skip(start_seq) {
            let encoded = encode_file_chunk(id, index as u32, chunk).unwrap();
            reply = receiver.on_chunk(&encoded);
        }
        reply
    }

    #[test]
    fn receiver_assembles_chunks_and_verifies_hash() {
        let dir = temp_dir("ok");
        let mut receiver = FileReceiver::new(FileReceiveConfig::new(&dir)).unwrap();
        let data: Vec<u8> = (0..(FILE_CHUNK_SIZE * 2 + 1234))
            .map(|i| (i % 251) as u8)
            .collect();
        let accept = receiver
            .on_control(offer("f1", "report.bin", &data))
            .unwrap();
        assert_eq!(
            accept,
            ControlMessage::FileAccept {
                id: "f1".to_string(),
                offset: 0
            }
        );
        assert!(receiver.is_active());
        assert_eq!(
            receiver.progress().unwrap(),
            FileProgress {
                id: "f1".to_string(),
                received: 0,
                size: data.len() as u64
            }
        );
        let result = feed_chunks(&mut receiver, "f1", &data, 0).expect("最后分块应返回结果");
        assert_eq!(
            result,
            ControlMessage::FileResult {
                id: "f1".to_string(),
                ok: true,
                reason: None
            }
        );
        assert!(!receiver.is_active());
        let final_path = dir.join("report.bin");
        assert_eq!(fs::read(&final_path).unwrap(), data);
        assert!(!dir.join(".mz-").exists());
        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["report.bin".to_string()]);
        // 重复 FileComplete 应重发成功结果。
        assert_eq!(
            receiver.on_control(ControlMessage::FileComplete {
                id: "f1".to_string()
            }),
            Some(ControlMessage::FileResult {
                id: "f1".to_string(),
                ok: true,
                reason: None
            })
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn receiver_resumes_partial_and_truncates_incomplete_tail() {
        let dir = temp_dir("resume");
        let mut receiver = FileReceiver::new(FileReceiveConfig::new(&dir)).unwrap();
        let data: Vec<u8> = (0..(FILE_CHUNK_SIZE * 3 + 77))
            .map(|i| (i % 199) as u8)
            .collect();
        let hash = sha256_hex(&data);
        let part_name = partial_file_name(&hash).unwrap();
        let part_path = dir.join(&part_name);
        // 模拟上次会话写入 2 个完整分块 + 77 字节不完整尾块。
        let mut partial = Vec::new();
        partial.extend_from_slice(&data[..FILE_CHUNK_SIZE * 2]);
        partial.extend_from_slice(&data[FILE_CHUNK_SIZE * 2..FILE_CHUNK_SIZE * 2 + 77]);
        fs::write(&part_path, &partial).unwrap();

        let accept = receiver
            .on_control(offer("f2", "video.dat", &data))
            .unwrap();
        assert_eq!(
            accept,
            ControlMessage::FileAccept {
                id: "f2".to_string(),
                offset: (FILE_CHUNK_SIZE * 2) as u64
            }
        );
        assert_eq!(
            fs::metadata(&part_path).unwrap().len(),
            (FILE_CHUNK_SIZE * 2) as u64
        );
        // 从第 2 块开始发送（seq=2）。
        let result = feed_chunks(&mut receiver, "f2", &data, 2).expect("续传完成");
        assert_eq!(
            result,
            ControlMessage::FileResult {
                id: "f2".to_string(),
                ok: true,
                reason: None
            }
        );
        assert_eq!(fs::read(dir.join("video.dat")).unwrap(), data);
        assert!(!part_path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn receiver_cancel_keeps_partial_for_resume() {
        let dir = temp_dir("cancel");
        let mut receiver = FileReceiver::new(FileReceiveConfig::new(&dir)).unwrap();
        let data: Vec<u8> = (0..(FILE_CHUNK_SIZE * 3 + 77))
            .map(|i| ((i * 7) % 251) as u8)
            .collect();
        let hash = sha256_hex(&data);
        let part_path = dir.join(partial_file_name(&hash).unwrap());
        let accept = receiver
            .on_control(offer("f-cancel", "big.bin", &data))
            .unwrap();
        assert_eq!(
            accept,
            ControlMessage::FileAccept {
                id: "f-cancel".to_string(),
                offset: 0
            }
        );
        for seq in 0..2usize {
            let chunk = &data[seq * FILE_CHUNK_SIZE..(seq + 1) * FILE_CHUNK_SIZE];
            let encoded = encode_file_chunk("f-cancel", seq as u32, chunk).unwrap();
            assert!(receiver.on_chunk(&encoded).is_none());
        }
        assert!(receiver.is_active());
        assert_eq!(
            receiver.on_control(ControlMessage::FileCancel {
                id: "f-cancel".to_string()
            }),
            None
        );
        assert!(!receiver.is_active(), "取消后应清除活动传输");
        assert_eq!(
            fs::metadata(&part_path).unwrap().len(),
            (FILE_CHUNK_SIZE * 2) as u64,
            "取消后应保留已写入分片用于断点续传"
        );
        assert!(!dir.join("big.bin").exists());

        // 重新发起同一文件的传输：从已保留的 2 个分块之后续传并完成。
        let accept = receiver
            .on_control(offer("f-cancel-resume", "big.bin", &data))
            .unwrap();
        assert_eq!(
            accept,
            ControlMessage::FileAccept {
                id: "f-cancel-resume".to_string(),
                offset: (FILE_CHUNK_SIZE * 2) as u64
            }
        );
        let chunks: Vec<&[u8]> = data.chunks(FILE_CHUNK_SIZE).collect();
        let mut result = None;
        for (index, chunk) in chunks.iter().enumerate().skip(2) {
            let encoded = encode_file_chunk("f-cancel-resume", index as u32, chunk).unwrap();
            result = receiver.on_chunk(&encoded).or(result);
        }
        assert_eq!(
            result,
            Some(ControlMessage::FileResult {
                id: "f-cancel-resume".to_string(),
                ok: true,
                reason: None,
            })
        );
        assert_eq!(fs::read(dir.join("big.bin")).unwrap(), data);
        assert!(!part_path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn transfer_control_flags_pause_resume_and_cancel() {
        let control = FileTransferControl::new();
        assert!(!control.is_paused());
        assert!(!control.is_cancelled());
        control.pause();
        assert!(control.is_paused());
        control.resume();
        assert!(!control.is_paused());
        control.cancel();
        assert!(control.is_cancelled());
    }

    #[test]
    fn receiver_rejects_when_free_space_below_required() {
        let dir = temp_dir("space");
        // min_free_bytes=u64::MAX 使任何非零大小的 offer 必然触发空间不足（确定性测试拒绝路径）。
        let mut receiver =
            FileReceiver::new(FileReceiveConfig::new(&dir).with_min_free_bytes(u64::MAX)).unwrap();
        let data = vec![9u8; 16];
        let reply = receiver
            .on_control(offer("f-space", "space.bin", &data))
            .unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileReject {
                id: "f-space".to_string(),
                reason: "insufficient_space".to_string()
            }
        );
        assert!(!receiver.is_active(), "空间不足拒绝后不应进入活动接收状态");
        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert!(
            entries.is_empty(),
            "空间不足拒绝时不应创建分片或目标文件: {entries:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn describes_insufficient_space_reject_reason() {
        assert_eq!(
            describe_file_reject("insufficient_space"),
            "接收端磁盘空间不足（insufficient_space）"
        );
        assert_eq!(
            describe_file_reject("file_transfer_disabled"),
            "接收端拒绝文件传输: file_transfer_disabled"
        );
        assert_eq!(
            describe_file_reject("user_rejected"),
            "接收端用户拒绝接收文件（user_rejected）"
        );
    }

    #[test]
    fn receiver_finalizes_complete_partial_and_zero_byte_files() {
        let dir = temp_dir("zero");
        let mut receiver = FileReceiver::new(FileReceiveConfig::new(&dir)).unwrap();
        // 完整但尚未重命名的分片：应校验后直接完成并回复 offset=size。
        let data = b"already complete partial".to_vec();
        let hash = sha256_hex(&data);
        let part_path = dir.join(partial_file_name(&hash).unwrap());
        fs::write(&part_path, &data).unwrap();
        let accept = receiver.on_control(offer("f3", "done.txt", &data)).unwrap();
        assert_eq!(
            accept,
            ControlMessage::FileAccept {
                id: "f3".to_string(),
                offset: data.len() as u64
            }
        );
        assert!(dir.join("done.txt").exists());
        assert!(!part_path.exists());

        // 零字节文件：accept offset=0，complete 时校验空哈希并落盘。
        let empty: Vec<u8> = Vec::new();
        let accept = receiver
            .on_control(offer("f4", "empty.txt", &empty))
            .unwrap();
        assert_eq!(
            accept,
            ControlMessage::FileAccept {
                id: "f4".to_string(),
                offset: 0
            }
        );
        assert!(receiver.is_active());
        let result = receiver
            .on_control(ControlMessage::FileComplete {
                id: "f4".to_string(),
            })
            .expect("零字节文件 complete 应完成");
        assert_eq!(
            result,
            ControlMessage::FileResult {
                id: "f4".to_string(),
                ok: true,
                reason: None
            }
        );
        assert_eq!(fs::read(dir.join("empty.txt")).unwrap(), empty);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn receiver_rejects_unsafe_names_conflicts_and_limits() {
        let dir = temp_dir("reject");
        let mut receiver =
            FileReceiver::new(FileReceiveConfig::new(&dir).with_max_file_size(1024)).unwrap();
        let data = vec![7u8; 16];

        let reply = receiver
            .on_control(offer("bad1", "../evil.txt", &data))
            .unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileReject {
                id: "bad1".to_string(),
                reason: "invalid_name".to_string()
            }
        );
        assert!(!dir.parent().unwrap().join("evil.txt").exists());

        let reply = receiver
            .on_control(offer("bad2", "CON.txt", &data))
            .unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileReject {
                id: "bad2".to_string(),
                reason: "invalid_name".to_string()
            }
        );

        let big = vec![1u8; 2048];
        let reply = receiver.on_control(offer("big", "big.bin", &big)).unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileReject {
                id: "big".to_string(),
                reason: "too_large".to_string()
            }
        );

        // 同名不同内容：拒绝覆盖。
        fs::write(dir.join("exists.txt"), b"old content").unwrap();
        let reply = receiver
            .on_control(offer("exists", "exists.txt", &data))
            .unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileReject {
                id: "exists".to_string(),
                reason: "destination_exists".to_string()
            }
        );
        assert_eq!(fs::read(dir.join("exists.txt")).unwrap(), b"old content");

        // 同名同内容：视为已完成，从末尾续传。
        let existing = b"same content".to_vec();
        fs::write(dir.join("same.txt"), &existing).unwrap();
        let reply = receiver
            .on_control(offer("same", "same.txt", &existing))
            .unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileAccept {
                id: "same".to_string(),
                offset: existing.len() as u64
            }
        );

        // 非法 ID。
        let reply = receiver
            .on_control(offer("bad id", "ok.txt", &data))
            .unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileReject {
                id: "bad id".to_string(),
                reason: "invalid_id".to_string()
            }
        );
        // 进行中再发 offer 返回 busy。
        let accept = receiver
            .on_control(offer("active", "active.txt", &data))
            .unwrap();
        assert_eq!(
            accept,
            ControlMessage::FileAccept {
                id: "active".to_string(),
                offset: 0
            }
        );
        let reply = receiver
            .on_control(offer("second", "second.txt", &data))
            .unwrap();
        assert_eq!(
            reply,
            ControlMessage::FileReject {
                id: "second".to_string(),
                reason: "busy".to_string()
            }
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn receiver_reports_sequence_size_and_hash_errors() {
        let dir = temp_dir("errors");
        let mut receiver = FileReceiver::new(FileReceiveConfig::new(&dir)).unwrap();
        let data: Vec<u8> = vec![3u8; 100];
        let accept = receiver.on_control(offer("f1", "a.bin", &data)).unwrap();
        assert!(matches!(
            accept,
            ControlMessage::FileAccept { offset: 0, .. }
        ));

        // 序号跳跃（先收 seq=1）→ sequence_error，保留空分片供下次从 0 续传。
        let skipped = encode_file_chunk("f1", 1, &data).unwrap();
        assert_eq!(
            receiver.on_chunk(&skipped),
            Some(ControlMessage::FileResult {
                id: "f1".to_string(),
                ok: false,
                reason: Some("sequence_error".to_string())
            })
        );
        assert!(!receiver.is_active());

        // 错误哈希：完整分块但内容与 offer 不符 → hash_mismatch，删除分片且不生成目标文件。
        let bad_offer = ControlMessage::FileOffer {
            id: "f2".to_string(),
            name: "badhash.bin".to_string(),
            size: data.len() as u64,
            sha256: sha256_hex(b"different"),
        };
        let accept = receiver.on_control(bad_offer).unwrap();
        assert!(matches!(
            accept,
            ControlMessage::FileAccept { offset: 0, .. }
        ));
        let chunk = encode_file_chunk("f2", 0, &data).unwrap();
        assert_eq!(
            receiver.on_chunk(&chunk),
            Some(ControlMessage::FileResult {
                id: "f2".to_string(),
                ok: false,
                reason: Some("hash_mismatch".to_string())
            })
        );
        assert!(!dir.join("badhash.bin").exists());
        assert!(!dir
            .join(partial_file_name(&sha256_hex(b"different")).unwrap())
            .exists());

        // 分块长度不匹配：非末尾分块小于 64KB → size_mismatch。
        let long = vec![5u8; 100];
        let accept = receiver
            .on_control(offer("f3", "short.bin", &long))
            .unwrap();
        assert!(matches!(
            accept,
            ControlMessage::FileAccept { offset: 0, .. }
        ));
        let short_chunk = encode_file_chunk("f3", 0, &long[..50]).unwrap();
        assert_eq!(
            receiver.on_chunk(&short_chunk),
            Some(ControlMessage::FileResult {
                id: "f3".to_string(),
                ok: false,
                reason: Some("size_mismatch".to_string())
            })
        );

        // 非法二进制分块 → invalid_chunk。
        let accept = receiver.on_control(offer("f4", "junk.bin", &long)).unwrap();
        assert!(matches!(
            accept,
            ControlMessage::FileAccept { offset: 0, .. }
        ));
        assert_eq!(
            receiver.on_chunk(b"bad"),
            Some(ControlMessage::FileResult {
                id: "f4".to_string(),
                ok: false,
                reason: Some("invalid_chunk".to_string())
            })
        );
        // 未知文件 complete → unknown_file。
        assert_eq!(
            receiver.on_control(ControlMessage::FileComplete {
                id: "nope".to_string()
            }),
            Some(ControlMessage::FileResult {
                id: "nope".to_string(),
                ok: false,
                reason: Some("unknown_file".to_string())
            })
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
