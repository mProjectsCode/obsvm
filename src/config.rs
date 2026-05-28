use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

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
            bail!("use either --target or --all-targets, not both");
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
            [] => bail!("no targets configured; add one with 'obsvm targets add <name> <path>'"),
            _ => bail!("multiple targets configured; pass --target <name> or --all-targets"),
        }
    }
}
