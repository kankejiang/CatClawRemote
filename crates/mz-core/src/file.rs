//! 文件传输协议辅助（T3.9）：64KB 分块编解码、文件名安全校验、断点分片命名与流式 SHA-256。
//!
//! 二进制分块格式（经 `file` DataChannel 发送）：
//! `[4B file_id_len BE][file_id UTF-8][4B seq BE][payload ≤ 64KB]`
//!
//! 控制消息（JSON，经 `control` DataChannel 发送）见 [`crate::stream::ControlMessage`] 的
//! `FileOffer` / `FileAccept` / `FileReject` / `FileComplete` / `FileResult`。

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// 单个文件分块的最大载荷字节数（64 KiB）。
pub const FILE_CHUNK_SIZE: usize = 64 * 1024;
/// 文件传输 ID 最大字节数。
pub const MAX_FILE_ID_LEN: usize = 64;
/// 接收文件名最大字节数（兼容常见文件系统 255 字节上限）。
pub const MAX_FILE_NAME_BYTES: usize = 255;
/// 默认允许接收的单文件最大字节数（4 GiB）；接收端可在 `mz_lan::FileReceiveConfig` 中调整。
pub const DEFAULT_MAX_FILE_SIZE: u64 = 4 * 1024 * 1024 * 1024;

/// 文件传输校验错误；[`Self::reason`] 为可安全回传给对端的机器可读原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileValidationError {
    InvalidId,
    InvalidName,
    InvalidHash,
    InvalidChunk,
}

impl FileValidationError {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::InvalidId => "invalid_id",
            Self::InvalidName => "invalid_name",
            Self::InvalidHash => "invalid_hash",
            Self::InvalidChunk => "invalid_chunk",
        }
    }
}

impl std::fmt::Display for FileValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

impl std::error::Error for FileValidationError {}

/// 通过校验并规范化后的文件 offer。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedFileOffer {
    pub id: String,
    /// 已去除危险路径成分的文件名（仅单层文件名，不含目录分隔符）。
    pub name: String,
    pub size: u64,
    /// 小写 64 位十六进制 SHA-256。
    pub sha256: String,
}

/// 校验文件传输 ID：1–64 个 ASCII 字母/数字/`-`/`_`/`.`。
pub fn validate_file_id(id: &str) -> Result<(), FileValidationError> {
    if id.is_empty() || id.len() > MAX_FILE_ID_LEN {
        return Err(FileValidationError::InvalidId);
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(FileValidationError::InvalidId);
    }
    Ok(())
}

/// 校验并规范化 SHA-256：必须为 64 位十六进制，返回小写形式。
pub fn validate_sha256(sha256: &str) -> Result<String, FileValidationError> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(FileValidationError::InvalidHash);
    }
    Ok(sha256.to_ascii_lowercase())
}

/// 校验单个文件名（防止路径穿越、Windows 非法字符与保留设备名）。
///
/// 仅接受纯文件名（不含目录分隔符、控制字符、通配符/保留字符），拒绝 `.`/`..`、
/// 首尾空白或点号以及 Windows 保留设备名（`CON`/`PRN`/`AUX`/`NUL`/`COM1`–`COM9`/`LPT1`–`LPT9`）。
pub fn sanitize_file_name(name: &str) -> Result<String, FileValidationError> {
    if name.is_empty() || name.len() > MAX_FILE_NAME_BYTES {
        return Err(FileValidationError::InvalidName);
    }
    if name.trim() != name || name.starts_with('.') || name.ends_with('.') {
        return Err(FileValidationError::InvalidName);
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
    }) {
        return Err(FileValidationError::InvalidName);
    }
    let base = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit()
            && base.as_bytes()[3] != b'0');
    if reserved {
        return Err(FileValidationError::InvalidName);
    }
    if name == "." || name == ".." {
        return Err(FileValidationError::InvalidName);
    }
    Ok(name.to_string())
}

/// 校验完整 offer（id、文件名、SHA-256）；大小上限由接收端配置单独检查。
pub fn validate_file_offer(
    id: &str,
    name: &str,
    size: u64,
    sha256: &str,
) -> Result<ValidatedFileOffer, FileValidationError> {
    validate_file_id(id)?;
    let name = sanitize_file_name(name)?;
    let sha256 = validate_sha256(sha256)?;
    Ok(ValidatedFileOffer {
        id: id.to_string(),
        name,
        size,
        sha256,
    })
}

/// 断点续传使用的临时分片文件名：`<dir>/.mz-<sha256 前 32 位>.part`。
///
/// 以内容哈希命名，跨会话/重启可找到同一文件的未完成分片，且不受用户文件名长度影响。
pub fn partial_file_name(sha256: &str) -> Result<String, FileValidationError> {
    let hash = validate_sha256(sha256)?;
    Ok(format!(".mz-{}.part", &hash[..32]))
}

/// 解析后的文件分块视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileChunk<'a> {
    pub file_id: &'a str,
    /// 分块序号：从 0 开始，每块对应 `seq * FILE_CHUNK_SIZE` 字节偏移。
    pub seq: u32,
    pub payload: &'a [u8],
}

/// 编码一个文件分块；载荷不得超过 [`FILE_CHUNK_SIZE`]。
pub fn encode_file_chunk(
    file_id: &str,
    seq: u32,
    payload: &[u8],
) -> Result<Vec<u8>, FileValidationError> {
    validate_file_id(file_id)?;
    if payload.len() > FILE_CHUNK_SIZE {
        return Err(FileValidationError::InvalidChunk);
    }
    let mut out = Vec::with_capacity(4 + file_id.len() + 4 + payload.len());
    out.extend_from_slice(&(file_id.len() as u32).to_be_bytes());
    out.extend_from_slice(file_id.as_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// 解析文件分块；长度、ID、UTF-8 或载荷超限时返回 `None`。
pub fn decode_file_chunk(data: &[u8]) -> Option<FileChunk<'_>> {
    if data.len() < 8 {
        return None;
    }
    let id_len = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if id_len == 0 || id_len > MAX_FILE_ID_LEN {
        return None;
    }
    let payload_start = 4usize.checked_add(id_len)?.checked_add(4)?;
    if data.len() < payload_start {
        return None;
    }
    let file_id = std::str::from_utf8(&data[4..4 + id_len]).ok()?;
    validate_file_id(file_id).ok()?;
    let seq = u32::from_be_bytes([
        data[4 + id_len],
        data[5 + id_len],
        data[6 + id_len],
        data[7 + id_len],
    ]);
    let payload = &data[payload_start..];
    if payload.len() > FILE_CHUNK_SIZE {
        return None;
    }
    Some(FileChunk {
        file_id,
        seq,
        payload,
    })
}

/// 计算内存数据的 SHA-256 小写十六进制。
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex(&hasher.finalize())
}

/// 流式计算文件大小与 SHA-256 小写十六进制（用于发送前计算与接收后校验）。
pub fn sha256_file(path: &Path) -> io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hasher.update(&buf[..n]);
    }
    Ok((total, hex(&hasher.finalize())))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// 查询指定目录所在文件系统对当前用户可用的空闲字节数（用于接收端磁盘空间预检）。
///
/// Unix 使用 `statvfs` 的 `f_bavail * f_frsize`；Windows 使用 `GetDiskFreeSpaceExW` 的
/// `lpFreeBytesAvailableToCaller`。仅执行只读查询，不创建或修改任何文件。
pub fn available_space(path: &Path) -> io::Result<u64> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let raw = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::statvfs(raw.as_ptr(), &mut stats) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        let block_size = if stats.f_frsize > 0 {
            stats.f_frsize
        } else {
            stats.f_bsize
        };
        Ok((stats.f_bavail as u64).saturating_mul(block_size as u64))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            #[link_name = "GetDiskFreeSpaceExW"]
            fn get_disk_free_space_ex_w(
                directory_name: *const u16,
                free_bytes_available_to_caller: *mut u64,
                total_number_of_bytes: *mut u64,
                total_number_of_free_bytes: *mut u64,
            ) -> i32;
        }
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
        let ok = unsafe {
            get_disk_free_space_ex_w(wide.as_ptr(), &mut available, &mut total, &mut free)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(available)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "available_space is unsupported on this platform",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn validates_file_ids() {
        assert!(validate_file_id("f1").is_ok());
        assert!(validate_file_id("upload_2026-12-24.tar.gz").is_ok());
        assert!(validate_file_id(&"a".repeat(64)).is_ok());
        for bad in ["", "../x", "a/b", "a b", "中文", &"a".repeat(65)] {
            assert_eq!(
                validate_file_id(bad),
                Err(FileValidationError::InvalidId),
                "{bad}"
            );
        }
    }

    #[test]
    fn sanitizes_file_names_and_rejects_traversal() {
        for good in [
            "report.pdf",
            "报告 2026.docx",
            "a-b_c.tar.gz",
            "CONSOLE.txt",
            "COM10.txt",
        ] {
            assert_eq!(sanitize_file_name(good).unwrap(), good);
        }
        for bad in [
            "",
            ".",
            "..",
            "../evil.txt",
            "..\\evil.txt",
            "dir/file.txt",
            "dir\\file.txt",
            "/etc/passwd",
            "C:\\Windows\\win.ini",
            "CON",
            "con.txt",
            "PRN.log",
            "AUX",
            "NUL",
            "COM1.txt",
            "com9",
            "LPT1.log",
            "a<b.txt",
            "a:b.txt",
            "a|b.txt",
            "a?b.txt",
            "a*b.txt",
            "a\"b.txt",
            "bad\nname.txt",
            "trailing.",
            " leading.txt",
            "trailing ",
            "trailing. ",
            &"x".repeat(256),
        ] {
            assert_eq!(
                sanitize_file_name(bad),
                Err(FileValidationError::InvalidName),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn validates_sha256_and_normalizes_case() {
        let upper = "A".repeat(64);
        assert_eq!(validate_sha256(&upper).unwrap(), "a".repeat(64));
        assert_eq!(
            validate_sha256("abc"),
            Err(FileValidationError::InvalidHash)
        );
        assert_eq!(
            validate_sha256(&"g".repeat(64)),
            Err(FileValidationError::InvalidHash)
        );
        let offer = validate_file_offer("f1", "a.pdf", 12345, &upper).unwrap();
        assert_eq!(offer.name, "a.pdf");
        assert_eq!(offer.sha256, "a".repeat(64));
        assert_eq!(
            validate_file_offer("f1", "../a.pdf", 12345, &upper),
            Err(FileValidationError::InvalidName)
        );
    }

    #[test]
    fn encodes_and_decodes_file_chunks() {
        let payload: Vec<u8> = (0..FILE_CHUNK_SIZE).map(|i| (i % 251) as u8).collect();
        let encoded = encode_file_chunk("file-1", 7, &payload).unwrap();
        assert_eq!(encoded.len(), 4 + 6 + 4 + FILE_CHUNK_SIZE);
        let chunk = decode_file_chunk(&encoded).unwrap();
        assert_eq!(chunk.file_id, "file-1");
        assert_eq!(chunk.seq, 7);
        assert_eq!(chunk.payload, payload.as_slice());

        // 最后一块可小于 64KB。
        let tail = encode_file_chunk("file-1", 8, b"tail").unwrap();
        assert_eq!(decode_file_chunk(&tail).unwrap().payload, b"tail");

        // 超过 64KB、非法 ID 编码失败。
        assert_eq!(
            encode_file_chunk("file-1", 0, &vec![0u8; FILE_CHUNK_SIZE + 1]),
            Err(FileValidationError::InvalidChunk)
        );
        assert_eq!(
            encode_file_chunk("bad id", 0, b"x"),
            Err(FileValidationError::InvalidId)
        );
    }

    #[test]
    fn rejects_malformed_file_chunks() {
        assert!(decode_file_chunk(&[]).is_none());
        assert!(decode_file_chunk(&[0, 0, 0, 1, b'a', 0, 0]).is_none());
        // id_len 为 0 / 超长。
        assert!(decode_file_chunk(&[0, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert!(decode_file_chunk(&[0, 0, 1, 0, 0, 0, 0, 0]).is_none());
        // 非法 UTF-8。
        assert!(decode_file_chunk(&[0, 0, 0, 1, 0xff, 0, 0, 0, 1]).is_none());
        // 非法 ID 字符。
        let mut bad_id = encode_file_chunk("ok", 0, b"x").unwrap();
        bad_id[4] = b' ';
        assert!(decode_file_chunk(&bad_id).is_none());
        // 载荷超限。
        let oversized = [0u8; 4 + 2 + 4 + FILE_CHUNK_SIZE + 1];
        let mut buf = oversized.to_vec();
        buf[0..4].copy_from_slice(&2u32.to_be_bytes());
        buf[4] = b'o';
        buf[5] = b'k';
        assert!(decode_file_chunk(&buf).is_none());
    }

    #[test]
    fn sha256_matches_known_vector_and_file() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let path =
            std::env::temp_dir().join(format!("mz-file-sha-test-{}.bin", std::process::id()));
        let data: Vec<u8> = (0..100_000).map(|i| (i % 253) as u8).collect();
        {
            let mut file = File::create(&path).unwrap();
            file.write_all(&data).unwrap();
        }
        let (len, hash) = sha256_file(&path).unwrap();
        assert_eq!(len, data.len() as u64);
        assert_eq!(hash, sha256_hex(&data));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn partial_name_uses_content_hash() {
        let hash = sha256_hex(b"content");
        let name = partial_file_name(&hash).unwrap();
        assert_eq!(name, format!(".mz-{}.part", &hash[..32]));
        assert_eq!(
            partial_file_name("bad"),
            Err(FileValidationError::InvalidHash)
        );
    }

    #[test]
    fn available_space_reports_temp_dir_capacity_and_rejects_missing_path() {
        let dir = std::env::temp_dir();
        let free = available_space(&dir).expect("查询临时目录可用空间失败");
        assert!(free > 0, "临时目录可用空间应大于 0: {free}");
        let missing = dir.join(format!(
            "mz-file-space-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        assert!(available_space(&missing).is_err());
    }
}
