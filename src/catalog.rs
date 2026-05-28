use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Catalog {
    #[serde(default)]
    pub(crate) builds: Vec<BuildRecord>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct AppImageCatalog {
    #[serde(default)]
    pub(crate) appimages: Vec<AppImageRecord>,
    pub(crate) active_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BuildRecord {
    pub(crate) id: String,
    pub(crate) alias: Option<String>,
    pub(crate) version: String,
    pub(crate) sequence: u32,
    pub(crate) timestamp: DateTime<Utc>,
    pub(crate) source: String,
    pub(crate) original_filename: String,
    pub(crate) sha256: String,
    pub(crate) size: u64,
    pub(crate) stored_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AppImageRecord {
    pub(crate) id: String,
    pub(crate) alias: Option<String>,
    pub(crate) version: String,
    pub(crate) sequence: u32,
    pub(crate) timestamp: DateTime<Utc>,
    pub(crate) source: String,
    pub(crate) original_filename: String,
    pub(crate) sha256: String,
    pub(crate) size: u64,
    pub(crate) stored_file: String,
}

impl Catalog {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }

        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read catalog {}", path.display()))?;
        toml::from_str(&raw).with_context(|| format!("failed to parse catalog {}", path.display()))
    }

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let raw = toml::to_string_pretty(self).context("failed to serialize catalog")?;
        fs::write(path, raw).with_context(|| format!("failed to write {}", path.display()))
    }

    pub(crate) fn by_selector(&self, selector: &str) -> Result<&BuildRecord> {
        let index = self.index_by_selector(selector)?;
        Ok(&self.builds[index])
    }

    pub(crate) fn index_by_selector(&self, selector: &str) -> Result<usize> {
        let matches: Vec<_> = self
            .builds
            .iter()
            .enumerate()
            .filter(|(_, build)| build.id == selector || build.alias.as_deref() == Some(selector))
            .map(|(index, _)| index)
            .collect();

        match matches.as_slice() {
            [index] => Ok(*index),
            [] => bail!("no cataloged build matches '{selector}'"),
            _ => bail!("selector '{selector}' matched more than one build"),
        }
    }

    pub(crate) fn by_hash(&self, sha256: &str) -> Option<&BuildRecord> {
        self.builds.iter().find(|build| build.sha256 == sha256)
    }

    pub(crate) fn ensure_alias_available(
        &self,
        alias: Option<&str>,
        existing_hash: Option<&str>,
    ) -> Result<()> {
        let Some(alias) = alias else {
            return Ok(());
        };

        if alias.trim().is_empty() {
            bail!("alias must not be empty");
        }

        if self.builds.iter().any(|build| {
            Some(build.sha256.as_str()) != existing_hash
                && (build.id == alias || build.alias.as_deref() == Some(alias))
        }) {
            bail!("alias '{alias}' conflicts with an existing build id or alias");
        }

        Ok(())
    }

    pub(crate) fn ensure_id_available(&self, id: &str) -> Result<()> {
        if self
            .builds
            .iter()
            .any(|build| build.id == id || build.alias.as_deref() == Some(id))
        {
            bail!("generated id '{id}' conflicts with an existing build id or alias");
        }
        Ok(())
    }

    pub(crate) fn next_sequence(&self, version: &str) -> u32 {
        self.builds
            .iter()
            .filter(|build| build.version == version)
            .map(|build| build.sequence)
            .max()
            .unwrap_or(0)
            + 1
    }
}

impl AppImageCatalog {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }

        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read AppImage catalog {}", path.display()))?;
        toml::from_str(&raw)
            .with_context(|| format!("failed to parse AppImage catalog {}", path.display()))
    }

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let raw = toml::to_string_pretty(self).context("failed to serialize AppImage catalog")?;
        fs::write(path, raw)
            .with_context(|| format!("failed to write AppImage catalog {}", path.display()))
    }

    pub(crate) fn by_selector(&self, selector: &str) -> Result<&AppImageRecord> {
        let index = self.index_by_selector(selector)?;
        Ok(&self.appimages[index])
    }

    pub(crate) fn active(&self) -> Option<&AppImageRecord> {
        let active_id = self.active_id.as_deref()?;
        self.appimages
            .iter()
            .find(|appimage| appimage.id == active_id)
    }

    pub(crate) fn index_by_selector(&self, selector: &str) -> Result<usize> {
        let matches: Vec<_> = self
            .appimages
            .iter()
            .enumerate()
            .filter(|(_, appimage)| {
                appimage.id == selector || appimage.alias.as_deref() == Some(selector)
            })
            .map(|(index, _)| index)
            .collect();

        match matches.as_slice() {
            [index] => Ok(*index),
            [] => bail!("no cataloged AppImage matches '{selector}'"),
            _ => bail!("selector '{selector}' matched more than one AppImage"),
        }
    }

    pub(crate) fn ensure_alias_available(
        &self,
        alias: Option<&str>,
        existing_hash: Option<&str>,
    ) -> Result<()> {
        let Some(alias) = alias else {
            return Ok(());
        };

        if alias.trim().is_empty() {
            bail!("alias must not be empty");
        }

        if self.appimages.iter().any(|appimage| {
            Some(appimage.sha256.as_str()) != existing_hash
                && (appimage.id == alias || appimage.alias.as_deref() == Some(alias))
        }) {
            bail!("alias '{alias}' conflicts with an existing AppImage id or alias");
        }

        Ok(())
    }

    pub(crate) fn ensure_id_available(&self, id: &str) -> Result<()> {
        if self
            .appimages
            .iter()
            .any(|appimage| appimage.id == id || appimage.alias.as_deref() == Some(id))
        {
            bail!("generated id '{id}' conflicts with an existing AppImage id or alias");
        }
        Ok(())
    }

    pub(crate) fn next_sequence(&self, version: &str) -> u32 {
        self.appimages
            .iter()
            .filter(|appimage| appimage.version == version)
            .map(|appimage| appimage.sequence)
            .max()
            .unwrap_or(0)
            + 1
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn record(
        id: &str,
        alias: Option<&str>,
        version: &str,
        sequence: u32,
        sha256: &str,
    ) -> BuildRecord {
        BuildRecord {
            id: id.to_string(),
            alias: alias.map(str::to_string),
            version: version.to_string(),
            sequence,
            timestamp: Utc::now(),
            source: "source".to_string(),
            original_filename: "obsidian.asar".to_string(),
            sha256: sha256.to_string(),
            size: 1,
            stored_file: "stored.asar".to_string(),
        }
    }

    #[test]
    fn allocates_duplicate_sequences_per_version() {
        let catalog = Catalog {
            builds: vec![
                record("1.0-build.1", None, "1.0", 1, "a"),
                record("1.0-build.2", None, "1.0", 2, "b"),
            ],
        };

        assert_eq!(catalog.next_sequence("1.0"), 3);
        assert_eq!(catalog.next_sequence("2.0"), 1);
    }

    #[test]
    fn rejects_aliases_that_collide_with_ids() {
        let catalog = Catalog {
            builds: vec![record("1.0-build.1", Some("latest"), "1.0", 1, "a")],
        };

        assert!(
            catalog
                .ensure_alias_available(Some("latest"), None)
                .is_err()
        );
        assert!(
            catalog
                .ensure_alias_available(Some("1.0-build.1"), None)
                .is_err()
        );
        assert!(
            catalog
                .ensure_alias_available(Some("latest"), Some("a"))
                .is_ok()
        );
        assert!(
            catalog
                .ensure_alias_available(Some(" "), Some("a"))
                .is_err()
        );
    }

    #[test]
    fn rejects_generated_ids_that_collide_with_aliases() {
        let catalog = Catalog {
            builds: vec![record("1.0-build.1", Some("2.0-build.1"), "1.0", 1, "a")],
        };

        assert!(catalog.ensure_id_available("2.0-build.1").is_err());
    }
}
