//! 平台纹理 C ABI（T4.3）：供 Flutter Desktop 原生 runner 的纹理回调直接拉取最新 RGBA 帧。
//!
//! 与 `flutter_rust_bridge` 生成的 Dart 绑定并存：Dart 侧仍负责会话/输入/事件，
//! 原生纹理回调通过本模块导出的 C 符号从 Rust 最新帧缓冲区拷贝像素，避免逐帧经 Dart 堆拷贝。

use crate::api::{copy_latest_rgba_into, FrameCopyOutcome};

/// 平台纹理帧元数据（与 Flutter 原生 runner 中的 `MzFfiFrameInfo` 布局一致）。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MzFfiFrameInfo {
    pub width: u32,
    pub height: u32,
    pub seq: u32,
    /// 帧字节数（RGBA 为 `width * height * 4`）。
    pub bytes: usize,
}

/// 将指定会话最新 RGBA 帧拷贝到调用方缓冲区（C ABI，供原生平台纹理回调调用）。
///
/// 返回码：`0` 成功；`1` 暂无可用 RGBA 帧（会话不存在、尚无帧或最新帧为 JPEG 回退）；
/// `-1` 参数非法（空/非 UTF-8 会话 ID、空目标指针）；`-2` 目标缓冲区不足
/// （`info.bytes` 返回所需字节数，`width`/`height`/`seq` 返回当前帧元数据）。
///
/// # Safety
/// `session_id_ptr` 必须指向 `session_id_len` 个有效字节；`dst_ptr` 在 `dst_len > 0` 时必须指向
/// 至少 `dst_len` 字节的可写缓冲区；`info` 可为空指针，否则必须指向可写的 `MzFfiFrameInfo`。
#[no_mangle]
pub unsafe extern "C" fn mz_ffi_copy_latest_rgba(
    session_id_ptr: *const u8,
    session_id_len: usize,
    dst_ptr: *mut u8,
    dst_len: usize,
    info: *mut MzFfiFrameInfo,
) -> i32 {
    if session_id_ptr.is_null() || session_id_len == 0 {
        return -1;
    }
    let session_bytes = std::slice::from_raw_parts(session_id_ptr, session_id_len);
    let Ok(session_id) = std::str::from_utf8(session_bytes) else {
        return -1;
    };
    if dst_len > 0 && dst_ptr.is_null() {
        return -1;
    }
    let dst: &mut [u8] = if dst_len == 0 {
        &mut []
    } else {
        std::slice::from_raw_parts_mut(dst_ptr, dst_len)
    };
    match copy_latest_rgba_into(session_id, dst) {
        FrameCopyOutcome::Copied {
            width,
            height,
            seq,
            bytes,
        } => {
            if !info.is_null() {
                *info = MzFfiFrameInfo {
                    width,
                    height,
                    seq,
                    bytes,
                };
            }
            0
        }
        FrameCopyOutcome::NoFrame => {
            if !info.is_null() {
                *info = MzFfiFrameInfo::default();
            }
            1
        }
        FrameCopyOutcome::BufferTooSmall {
            width,
            height,
            seq,
            required,
        } => {
            if !info.is_null() {
                *info = MzFfiFrameInfo {
                    width,
                    height,
                    seq,
                    bytes: required,
                };
            }
            -2
        }
    }
}
