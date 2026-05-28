use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

pub(crate) const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
pub(crate) const MAX_ASAR_BYTES: u64 = 1024 * 1024 * 1024;

pub(crate) fn copy_limited<R, W>(
    mut reader: R,
    mut writer: W,
    max_bytes: u64,
    label: &str,
) -> Result<u64>
where
    R: Read,
    W: Write,
{
    let mut buffer = [0_u8; 64 * 1024];
    let mut total = 0_u64;

    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }

        total = total
            .checked_add(read as u64)
            .context("byte count overflow")?;
        if total > max_bytes {
            bail!("{label} exceeds the {} limit", format_bytes(max_bytes));
        }

        writer.write_all(&buffer[..read])?;
    }

    Ok(total)
}

pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];

    loop {
        let read = reader
            .read(&mut buffer)
            .with_context(|| format!("failed to read {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(format!("{:x}", hasher.finalize()))
}

pub(crate) fn infer_version_from_path(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(infer_version)
}

pub(crate) fn infer_version(filename: &str) -> Option<String> {
    let mut name = filename.to_string();
    for suffix in [".gz", ".asar"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
        }
    }

    let normalized = name.strip_prefix("obsidian-").unwrap_or(&name);
    if normalized.is_empty() {
        None
    } else if normalized
        .chars()
        .any(|character| character.is_ascii_digit())
    {
        Some(normalized.to_string())
    } else {
        None
    }
}

pub(crate) fn build_id(version: &str, sequence: u32) -> String {
    let version = sanitize_file_component(version);
    let version = if version.is_empty() {
        "unknown"
    } else {
        &version
    };
    format!("{version}-alpha.{sequence}")
}

pub(crate) fn short_hash(sha256: &str) -> String {
    sha256.chars().take(12).collect()
}

pub(crate) fn sanitize_file_component(input: &str) -> String {
    let sanitized: String = input
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect();
    sanitized.trim_matches('-').to_string()
}

pub(crate) fn is_url(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

pub(crate) fn ensure_file_exists(path: &Path) -> Result<()> {
    if !path.is_file() {
        bail!("file does not exist: {}", path.display());
    }
    Ok(())
}

pub(crate) fn ensure_asar_path(path: &Path) -> Result<()> {
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if !filename.ends_with(".asar") {
        bail!("target path must end with .asar: {}", path.display());
    }
    Ok(())
}

pub(crate) fn expand_tilde(path: PathBuf) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path;
    };
    let Some(home) = std::env::var_os("HOME") else {
        return path;
    };
    if raw == "~" {
        return PathBuf::from(home);
    }
    if let Some(suffix) = raw.strip_prefix("~/") {
        return PathBuf::from(home).join(suffix);
    }
    path
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn infers_versions_from_obsidian_filenames() {
        assert_eq!(
            infer_version("obsidian-1.8.10.asar.gz").as_deref(),
            Some("1.8.10")
        );
        assert_eq!(
            infer_version("obsidian-1.8.10-alpha.asar").as_deref(),
            Some("1.8.10-alpha")
        );
        assert_eq!(infer_version("notes.asar"), None);
    }

    #[test]
    fn hashes_files() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("file.asar");
        fs::write(&path, b"abc").unwrap();

        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn copy_limited_rejects_over_limit_inputs() {
        let mut output = Vec::new();
        let error = copy_limited(&b"abcd"[..], &mut output, 3, "test input").unwrap_err();

        assert!(error.to_string().contains("test input exceeds"));
    }

    #[test]
    fn generated_ids_fall_back_when_version_sanitizes_empty() {
        assert_eq!(build_id("!!!", 1), "unknown-alpha.1");
    }
}
