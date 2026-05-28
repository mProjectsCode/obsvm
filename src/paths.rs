use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::BaseDirs;

#[derive(Debug, Clone)]
pub(crate) struct AppPaths {
    pub(crate) builds_dir: PathBuf,
    pub(crate) appimages_dir: PathBuf,
    pub(crate) active_dir: PathBuf,
    pub(crate) bin_dir: PathBuf,
    pub(crate) catalog_path: PathBuf,
    pub(crate) appimage_catalog_path: PathBuf,
    pub(crate) config_path: PathBuf,
}

impl AppPaths {
    pub(crate) fn discover() -> Result<Self> {
        if let Some(home) = std::env::var_os("OBSVM_HOME") {
            return Ok(Self::from_root(PathBuf::from(home)));
        }

        let base_dirs = BaseDirs::new().context("could not find home/config directories")?;
        let data_dir = base_dirs.data_local_dir().join("obsvm");
        let config_dir = base_dirs.config_dir().join("obsvm");
        Ok(Self {
            builds_dir: data_dir.join("builds"),
            appimages_dir: data_dir.join("appimages"),
            active_dir: data_dir.join("current"),
            bin_dir: base_dirs.home_dir().join(".local").join("bin"),
            catalog_path: data_dir.join("catalog.toml"),
            appimage_catalog_path: data_dir.join("appimages.toml"),
            config_path: config_dir.join("config.toml"),
        })
    }

    pub(crate) fn from_root(root: PathBuf) -> Self {
        Self {
            builds_dir: root.join("builds"),
            appimages_dir: root.join("appimages"),
            active_dir: root.join("current"),
            bin_dir: root.join("bin"),
            catalog_path: root.join("catalog.toml"),
            appimage_catalog_path: root.join("appimages.toml"),
            config_path: root.join("config.toml"),
        }
    }

    pub(crate) fn active_appimage_path(&self) -> PathBuf {
        self.active_dir.join("obsidian.AppImage")
    }

    pub(crate) fn obsidian_command_path(&self) -> PathBuf {
        self.bin_dir.join("obsidian")
    }
}
