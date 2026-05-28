use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use semver::Version;
use sha2::{Digest, Sha256};

pub(crate) const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
pub(crate) const MAX_ASAR_BYTES: u64 = 1024 * 1024 * 1024;
pub(crate) const MAX_APPIMAGE_BYTES: u64 = 512 * 1024 * 1024;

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
    for suffix in [".gz", ".asar", ".AppImage"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
        }
    }

    let normalized = name
        .strip_prefix("obsidian-")
        .or_else(|| name.strip_prefix("Obsidian-"))
        .unwrap_or(&name);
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
    format!("{version}-build.{sequence}")
}

pub(crate) fn appimage_id(version: &str, sequence: u32) -> String {
    let version = sanitize_file_component(version);
    let version = if version.is_empty() {
        "unknown"
    } else {
        &version
    };
    format!("{version}-installer.{sequence}")
}

pub(crate) fn parse_version_for_compare(version: &str) -> Option<Version> {
    let normalized = version
        .trim()
        .strip_prefix('v')
        .or_else(|| version.trim().strip_prefix('V'))
        .unwrap_or_else(|| version.trim());
    if normalized.is_empty() || normalized == "unknown" {
        return None;
    }

    Version::parse(normalized).ok().or_else(|| {
        let core = normalized.split(['-', '+']).next().unwrap_or(normalized);
        let parts: Vec<_> = core.split('.').collect();
        match parts.as_slice() {
            [major] => Version::parse(&format!("{major}.0.0")).ok(),
            [major, minor] => Version::parse(&format!("{major}.{minor}.0")).ok(),
            _ => None,
        }
    })
}

pub(crate) fn version_is_older(left: &str, right: &str) -> bool {
    let Some(left) = parse_version_for_compare(left) else {
        return false;
    };
    let Some(right) = parse_version_for_compare(right) else {
        return false;
    };
    left < right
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

pub(crate) fn ensure_option_not_empty(label: &str, value: Option<&str>) -> Result<()> {
    if matches!(value, Some(value) if value.trim().is_empty()) {
        bail!("{label} must not be empty");
    }
    Ok(())
}

pub(crate) fn is_interactive() -> bool {
    if cfg!(test) {
        return false;
    }
    if std::env::var_os("OBSVM_NONINTERACTIVE").is_some() {
        return false;
    }
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

pub(crate) fn prompt_yes_no(prompt: &str) -> Result<bool> {
    let answer = prompt_line(prompt)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

pub(crate) fn prompt_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush().context("failed to flush prompt")?;

    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .context("failed to read prompt answer")?;
    Ok(answer)
}

pub(crate) fn alias_label(alias: Option<&str>) -> String {
    alias
        .map(|alias| format!("alias {alias}"))
        .unwrap_or_else(|| "no alias".to_string())
}

pub(crate) fn unreferenced_files(
    storage_dir: &Path,
    referenced_files: &HashSet<String>,
) -> Result<Vec<PathBuf>> {
    if !storage_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut unreferenced = Vec::new();
    for entry in fs::read_dir(storage_dir)
        .with_context(|| format!("failed to read storage directory {}", storage_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !referenced_files.contains(name) {
            unreferenced.push(path);
        }
    }
    Ok(unreferenced)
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
        assert_eq!(
            infer_version("Obsidian-1.8.10.AppImage").as_deref(),
            Some("1.8.10")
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
        assert_eq!(build_id("!!!", 1), "unknown-build.1");
        assert_eq!(appimage_id("!!!", 1), "unknown-installer.1");
    }

    #[test]
    fn validates_optional_values() {
        assert!(ensure_option_not_empty("alias", None).is_ok());
        assert!(ensure_option_not_empty("alias", Some("stable")).is_ok());
        assert!(ensure_option_not_empty("alias", Some(" ")).is_err());
    }

    #[test]
    fn finds_unreferenced_regular_files() {
        let temp = TempDir::new().unwrap();
        let kept = temp.path().join("kept.asar");
        let orphan = temp.path().join("orphan.asar");
        let nested = temp.path().join("nested");
        fs::write(&kept, b"kept").unwrap();
        fs::write(&orphan, b"orphan").unwrap();
        fs::create_dir(&nested).unwrap();

        let referenced = HashSet::from(["kept.asar".to_string()]);
        let mut unreferenced = unreferenced_files(temp.path(), &referenced).unwrap();
        unreferenced.sort();

        assert_eq!(unreferenced, vec![orphan]);
    }

    #[test]
    fn compares_tolerant_versions() {
        assert!(version_is_older("1.2.3", "1.2.4"));
        assert!(version_is_older("v1.2", "1.2.1"));
        assert!(!version_is_older("unknown", "1.2.4"));
        assert!(!version_is_older("1.2.4", "1.2.4"));
    }
}
