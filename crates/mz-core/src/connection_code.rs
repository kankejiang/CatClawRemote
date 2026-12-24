//! 连接码工具：永久连接码的本机持久化与临时连接码生成。
//!
//! 连接码固定为 6 位数字。永久连接码在未显式指定时保存到本机配置目录，
//! 重启被控端后保持不变；临时连接码每次启动随机生成且只保存在内存中。

use anyhow::{bail, Context, Result};
use ring::rand::{SecureRandom, SystemRandom};
use std::fs;
use std::path::{Path, PathBuf};

/// 生成 6 位数字连接码（使用系统安全随机数，失败时回退到时间熵）。
pub fn generate_connection_code() -> String {
    let mut bytes = [0u8; 4];
    if SystemRandom::new().fill(&mut bytes).is_ok() {
        let value = u32::from_be_bytes(bytes) % 1_000_000;
        return format!("{value:06}");
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0) as u32;
    format!("{:06}", nanos % 1_000_000)
}

/// 连接码格式：6 位 ASCII 数字。
pub fn is_valid_connection_code(code: &str) -> bool {
    code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit())
}

/// 默认永久连接码保存路径（可用 `CATCLAW_PERMANENT_CODE_FILE` 覆盖）。
pub fn default_permanent_code_path() -> PathBuf {
    if let Ok(path) = std::env::var("CATCLAW_PERMANENT_CODE_FILE") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(windows)]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local)
                .join("CatClawRemote")
                .join("permanent_code.txt");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg)
                .join("catclaw-remote")
                .join("permanent_code.txt");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("catclaw-remote")
                .join("permanent_code.txt");
        }
    }
    PathBuf::from(".catclaw-permanent-code")
}

/// 从本机保存路径读取永久连接码；不存在时生成并写入。
pub fn load_or_create_permanent_code(path: &Path) -> Result<String> {
    if path.exists() {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("读取永久连接码失败：{}", path.display()))?;
        let code = raw.trim();
        if !is_valid_connection_code(code) {
            bail!(
                "永久连接码文件格式无效（需要 6 位数字）：{}；请修复或删除该文件",
                path.display()
            );
        }
        return Ok(code.to_string());
    }
    let code = generate_connection_code();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建永久连接码目录失败：{}", parent.display()))?;
        }
    }
    fs::write(path, format!("{code}\n"))
        .with_context(|| format!("保存永久连接码失败：{}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_codes_are_six_digits() {
        for _ in 0..20 {
            let code = generate_connection_code();
            assert!(is_valid_connection_code(&code), "invalid code: {code}");
        }
        assert!(!is_valid_connection_code("12345"));
        assert!(!is_valid_connection_code("12345a"));
    }

    #[test]
    fn permanent_code_is_persisted_and_reloaded() {
        let dir = std::env::temp_dir().join(format!(
            "catclaw-code-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("permanent_code.txt");
        let first = load_or_create_permanent_code(&path).unwrap();
        assert!(is_valid_connection_code(&first));
        let second = load_or_create_permanent_code(&path).unwrap();
        assert_eq!(first, second);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_permanent_code_file_is_rejected() {
        let dir = std::env::temp_dir().join(format!(
            "catclaw-code-invalid-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("permanent_code.txt");
        fs::write(&path, "abc").unwrap();
        assert!(load_or_create_permanent_code(&path).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}