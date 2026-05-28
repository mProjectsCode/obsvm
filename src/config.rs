use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::util::sanitize_file_component;

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Config {
    #[serde(default)]
    pub(crate) targets: Vec<Target>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Target {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

impl Target {
    pub(crate) fn active_asar_path(&self) -> Result<PathBuf> {
        if is_asar_path(&self.path) {
            return Ok(self.path.clone());
        }

        ensure_target_folder(&self.path)?;
        active_asar_in_folder(&self.path)
    }

    pub(crate) fn versioned_asar_path(&self, version: &str) -> Result<PathBuf> {
        let filename = versioned_asar_filename(version)?;
        if is_asar_path(&self.path) {
            let configured_filename = self
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if configured_filename == filename {
                return Ok(self.path.clone());
            }

            bail!(
                "target {} points at {}; build version {} must be installed as {}; re-add the target as a folder",
                self.name,
                self.path.display(),
                version,
                filename
            );
        }

        ensure_target_folder(&self.path)?;
        Ok(self.path.join(filename))
    }
}

fn ensure_target_folder(path: &Path) -> Result<()> {
    if !path.exists() {
        bail!("target folder does not exist: {}", path.display());
    }
    if !path.is_dir() {
        bail!(
            "target path must be a folder or .asar file: {}",
            path.display()
        );
    }
    Ok(())
}

fn active_asar_in_folder(folder: &Path) -> Result<PathBuf> {
    let mut matches = Vec::new();
    for entry in fs::read_dir(folder)
        .with_context(|| format!("failed to read target folder {}", folder.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(filename) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if filename.starts_with("obsidian-") && filename.ends_with(".asar") {
            matches.push(path);
        }
    }

    match matches.as_slice() {
        [path] => Ok(path.clone()),
        [] => bail!(
            "target folder {} contains no obsidian-*.asar file",
            folder.display()
        ),
        _ => bail!(
            "target folder {} contains multiple obsidian-*.asar files",
            folder.display()
        ),
    }
}

fn is_asar_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|filename| filename.ends_with(".asar"))
}

fn versioned_asar_filename(version: &str) -> Result<String> {
    let sanitized = sanitize_file_component(version);
    if sanitized.is_empty() || sanitized == "unknown" {
        bail!("build version is unknown; cannot name target .asar honestly");
    }
    if sanitized != version {
        bail!(
            "build version {version} contains unsupported filename characters; cannot name target .asar honestly"
        );
    }
    Ok(format!("obsidian-{version}.asar"))
}

impl Config {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }

        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read config {}", path.display()))?;
        toml::from_str(&raw).with_context(|| format!("failed to parse config {}", path.display()))
    }

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let raw = toml::to_string_pretty(self).context("failed to serialize config")?;
        fs::write(path, raw).with_context(|| format!("failed to write {}", path.display()))
    }

    pub(crate) fn target(&self, name: &str) -> Result<&Target> {
        self.targets
            .iter()
            .find(|target| target.name == name)
            .ok_or_else(|| anyhow!("unknown target '{name}'"))
    }

    pub(crate) fn selected_targets(
        &self,
        target: Option<&str>,
        all_targets: bool,
    ) -> Result<Vec<Target>> {
        if all_targets && target.is_some() {
            bail!("use either --target or --all, not both");
        }

        if all_targets {
            if self.targets.is_empty() {
                bail!("no targets configured");
            }
            return Ok(self.targets.clone());
        }

        if let Some(name) = target {
            return Ok(vec![self.target(name)?.clone()]);
        }

        match self.targets.as_slice() {
            [target] => Ok(vec![target.clone()]),
            [] => bail!("no targets configured; add one with 'obsvm target add <name> <path>'"),
            _ => bail!("multiple targets configured; pass --target <name> or --all"),
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use anyhow::Result;

    #[test]
    fn resolves_folder_targets_to_the_active_obsidian_asar() -> Result<()> {
        let temp = TempDir::new()?;
        let active = temp.path().join("obsidian-1.2.3.asar");
        fs::write(&active, b"asar")?;

        let target = Target {
            name: "linux".to_string(),
            path: temp.path().to_path_buf(),
        };

        assert_eq!(target.active_asar_path()?, active);
        Ok(())
    }

    #[test]
    fn rejects_folder_targets_with_multiple_active_asars() -> Result<()> {
        let temp = TempDir::new()?;
        fs::write(temp.path().join("obsidian-1.2.3.asar"), b"one")?;
        fs::write(temp.path().join("obsidian-1.2.4.asar"), b"two")?;

        let target = Target {
            name: "linux".to_string(),
            path: temp.path().to_path_buf(),
        };

        assert!(
            target
                .active_asar_path()
                .unwrap_err()
                .to_string()
                .contains("multiple obsidian-*.asar files")
        );
        Ok(())
    }

    #[test]
    fn preserves_legacy_file_targets() -> Result<()> {
        let path = PathBuf::from("/tmp/obsidian-1.2.3.asar");
        let target = Target {
            name: "linux".to_string(),
            path: path.clone(),
        };

        assert_eq!(target.active_asar_path()?, path);
        Ok(())
    }

    #[test]
    fn resolves_versioned_destination_inside_folder_targets() -> Result<()> {
        let temp = TempDir::new()?;
        fs::write(temp.path().join("obsidian-1.2.3.asar"), b"asar")?;

        let target = Target {
            name: "linux".to_string(),
            path: temp.path().to_path_buf(),
        };

        assert_eq!(
            target.versioned_asar_path("1.2.4")?,
            temp.path().join("obsidian-1.2.4.asar")
        );
        Ok(())
    }

    #[test]
    fn rejects_legacy_file_targets_that_do_not_match_build_version() -> Result<()> {
        let target = Target {
            name: "linux".to_string(),
            path: PathBuf::from("/tmp/obsidian-1.2.3.asar"),
        };

        assert!(
            target
                .versioned_asar_path("1.2.4")
                .unwrap_err()
                .to_string()
                .contains("must be installed as obsidian-1.2.4.asar")
        );
        Ok(())
    }

    #[test]
    fn rejects_unknown_versions_for_target_filenames() -> Result<()> {
        let temp = TempDir::new()?;
        fs::write(temp.path().join("obsidian-1.2.3.asar"), b"asar")?;

        let target = Target {
            name: "linux".to_string(),
            path: temp.path().to_path_buf(),
        };

        assert!(
            target
                .versioned_asar_path("unknown")
                .unwrap_err()
                .to_string()
                .contains("version is unknown")
        );
        Ok(())
    }

    #[test]
    fn rejects_sanitized_versions_for_target_filenames() -> Result<()> {
        let temp = TempDir::new()?;
        fs::write(temp.path().join("obsidian-1.2.3.asar"), b"asar")?;

        let target = Target {
            name: "linux".to_string(),
            path: temp.path().to_path_buf(),
        };

        assert!(
            target
                .versioned_asar_path("1.2.3+local")
                .unwrap_err()
                .to_string()
                .contains("unsupported filename characters")
        );
        Ok(())
    }
}
