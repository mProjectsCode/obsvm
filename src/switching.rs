use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use tempfile::NamedTempFile;

use crate::catalog::Catalog;
use crate::cli::SwitchArgs;
use crate::config::{Config, Target};
use crate::import::{CatalogBuildMetadata, copy_to_catalog_temp, store_catalog_build};
use crate::paths::AppPaths;
use crate::util::{
    MAX_ASAR_BYTES, copy_limited, ensure_file_exists, infer_version_from_path, sha256_file,
    version_is_older,
};

pub(crate) fn switch(paths: &AppPaths, args: SwitchArgs) -> Result<()> {
    let mut catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let targets = config.selected_targets(args.target.as_deref(), args.all_targets)?;
    let build = catalog.by_selector(&args.selector)?.clone();
    let source = paths.builds_dir.join(&build.stored_file);
    ensure_file_exists(&source)?;
    warn_if_older_than_active_appimage(paths, &build.version);

    for target in targets {
        if catalog_unknown_active(paths, &mut catalog, &target)? {
            catalog.save(&paths.catalog_path)?;
        }
        switch_target(&source, &build.sha256, &build.version, &target)?;
        println!("switched {} to {}", target.name, build.id);
    }

    catalog.save(&paths.catalog_path)
}

fn warn_if_older_than_active_appimage(paths: &AppPaths, asar_version: &str) {
    if let Some(message) = older_than_active_appimage_warning(paths, asar_version) {
        eprintln!("{message}");
    }
}

fn older_than_active_appimage_warning(paths: &AppPaths, asar_version: &str) -> Option<String> {
    let appimage_version = crate::commands::active_appimage_version(paths)?;
    if version_is_older(asar_version, &appimage_version) {
        Some(format!(
            "warning: selected .asar version {asar_version} is older than active installer version {appimage_version}"
        ))
    } else {
        None
    }
}

fn catalog_unknown_active(
    paths: &AppPaths,
    catalog: &mut Catalog,
    target: &Target,
) -> Result<bool> {
    let active_path = match target.active_asar_path() {
        Ok(path) => path,
        Err(_) if !target.path.exists() => return Ok(false),
        Err(error) => return Err(error),
    };

    if !active_path.exists() {
        return Ok(false);
    }

    let prepared = copy_to_catalog_temp(paths, &active_path)?;
    if catalog.by_hash(&prepared.sha256).is_some() {
        return Ok(false);
    }

    let version = infer_version_from_path(&active_path).unwrap_or_else(|| "unknown".to_string());
    let original_filename = active_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("active.asar")
        .to_string();
    let record = store_catalog_build(
        paths,
        catalog,
        prepared,
        CatalogBuildMetadata {
            alias: None,
            version,
            source: format!("recovered from target '{}'", target.name),
            original_filename,
        },
    )?;
    println!(
        "preserved unknown active build from {} as {}",
        target.name, record.id
    );
    Ok(true)
}

fn switch_target(
    source: &Path,
    expected_sha256: &str,
    build_version: &str,
    target: &Target,
) -> Result<()> {
    let active_path = target.active_asar_path()?;
    let destination_path = target.versioned_asar_path(build_version)?;
    let parent = destination_path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;

    let mut input =
        File::open(source).with_context(|| format!("failed to open {}", source.display()))?;
    let mut temp = NamedTempFile::new_in(parent)
        .with_context(|| format!("failed to create temp file in {}", parent.display()))?;
    copy_limited(
        &mut input,
        &mut temp,
        MAX_ASAR_BYTES,
        "cataloged .asar file",
    )
    .with_context(|| format!("failed to copy {}", source.display()))?;
    temp.as_file_mut()
        .flush()
        .context("failed to flush target temp file")?;

    let copied_hash = sha256_file(temp.path())?;
    if copied_hash != expected_sha256 {
        bail!("copied file hash did not match expected build hash");
    }

    temp.persist(&destination_path)
        .map(|_| ())
        .map_err(|error| {
            anyhow!(
                "failed to replace {}: {}",
                destination_path.display(),
                error.error
            )
        })?;

    if active_path != destination_path {
        fs::remove_file(&active_path).with_context(|| {
            format!("failed to remove old active file {}", active_path.display())
        })?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use chrono::Utc;
    use tempfile::TempDir;

    use super::*;
    use crate::catalog::{AppImageCatalog, AppImageRecord};
    use crate::cli::{InstallArgs, TargetAddArgs};
    use crate::commands::targets_add;
    use crate::import::install;
    use crate::paths::AppPaths;
    use anyhow::Result;

    fn paths() -> Result<(TempDir, AppPaths)> {
        let temp = TempDir::new()?;
        let paths = AppPaths::from_root(temp.path().join("home"));
        Ok((temp, paths))
    }

    fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
        Ok(())
    }

    fn write_active_appimage(paths: &AppPaths, version: &str) -> Result<()> {
        let id = format!("{version}-installer.1");
        AppImageCatalog {
            appimages: vec![AppImageRecord {
                id: id.clone(),
                alias: None,
                version: version.to_string(),
                sequence: 1,
                timestamp: Utc::now(),
                source: "source".to_string(),
                original_filename: format!("Obsidian-{version}.AppImage"),
                sha256: "hash".to_string(),
                size: 1,
                stored_file: "stored.AppImage".to_string(),
            }],
            active_id: Some(id),
        }
        .save(&paths.appimage_catalog_path)?;
        Ok(())
    }

    #[test]
    fn switches_local_asar_to_configured_target() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target_dir = temp.path().join("target");
        let target = target_dir.join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha")?;
        write_file(&target, b"old")?;

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("latest".to_string()),
                use_after_add: false,
                target: None,
                all_targets: false,
            },
        )?;
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                path: target_dir,
            },
        )?;
        switch(
            &paths,
            SwitchArgs {
                selector: "latest".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )?;

        let got = fs::read(target)?;
        assert_eq!(got, b"alpha");
        Ok(())
    }

    #[test]
    fn switch_names_target_asar_after_build_version() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.4.asar");
        let target_dir = temp.path().join("target");
        let old_target = target_dir.join("obsidian-1.2.3.asar");
        let new_target = target_dir.join("obsidian-1.2.4.asar");
        write_file(&source, b"new")?;
        write_file(&old_target, b"old")?;

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
                use_after_add: false,
                target: None,
                all_targets: false,
            },
        )?;
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                path: target_dir,
            },
        )?;
        switch(
            &paths,
            SwitchArgs {
                selector: "new".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )?;

        assert!(!old_target.exists());
        let got = fs::read(new_target)?;
        assert_eq!(got, b"new");
        Ok(())
    }

    #[test]
    fn switch_rejects_legacy_file_target_with_wrong_version_name() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.4.asar");
        let target = temp.path().join("target").join("obsidian-1.2.3.asar");
        write_file(&source, b"new")?;
        write_file(&target, b"old")?;

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
                use_after_add: false,
                target: None,
                all_targets: false,
            },
        )?;
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                path: target,
            },
        )?;

        let error = switch(
            &paths,
            SwitchArgs {
                selector: "new".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("must be installed as obsidian-1.2.4.asar")
        );
        Ok(())
    }

    #[test]
    fn warns_when_asar_is_older_than_active_appimage() -> Result<()> {
        let (_temp, paths) = paths()?;
        write_active_appimage(&paths, "1.2.4")?;

        let warning = older_than_active_appimage_warning(&paths, "1.2.3").unwrap();

        assert!(warning.contains(".asar version 1.2.3 is older"));
        assert!(older_than_active_appimage_warning(&paths, "1.2.4").is_none());
        assert!(older_than_active_appimage_warning(&paths, "unknown").is_none());
        Ok(())
    }

    #[test]
    fn preserves_unknown_active_before_switching() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target_dir = temp.path().join("target");
        let target = target_dir.join("obsidian-1.2.3.asar");
        write_file(&source, b"new")?;
        write_file(&target, b"existing")?;

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
                use_after_add: false,
                target: None,
                all_targets: false,
            },
        )?;
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                path: target_dir,
            },
        )?;
        switch(
            &paths,
            SwitchArgs {
                selector: "new".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )?;

        let catalog = Catalog::load(&paths.catalog_path)?;
        assert_eq!(catalog.builds.len(), 2);
        assert!(
            catalog
                .builds
                .iter()
                .any(|build| build.source == "recovered from target 'linux'")
        );
        Ok(())
    }

    #[test]
    fn switch_does_not_reuse_stale_deterministic_temp_file() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target_dir = temp.path().join("target");
        let target = target_dir.join("obsidian-1.2.3.asar");
        let stale_temp = target.with_extension("asar.tmp");
        write_file(&source, b"new")?;
        write_file(&target, b"old")?;
        write_file(&stale_temp, b"stale")?;

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
                use_after_add: false,
                target: None,
                all_targets: false,
            },
        )?;
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                path: target_dir,
            },
        )?;
        switch(
            &paths,
            SwitchArgs {
                selector: "new".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )?;

        let got = fs::read(target)?;
        assert_eq!(got, b"new");
        let got_stale = fs::read(stale_temp)?;
        assert_eq!(got_stale, b"stale");
        Ok(())
    }

    #[test]
    fn preserves_unknown_active_even_if_replacement_fails() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target_dir = temp.path().join("target");
        let target = target_dir.join("obsidian-1.2.3.asar");
        write_file(&source, b"new")?;
        write_file(&target, b"existing")?;

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
                use_after_add: false,
                target: None,
                all_targets: false,
            },
        )?;
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                path: target_dir,
            },
        )?;

        let catalog = Catalog::load(&paths.catalog_path)?;
        let stored_file = paths.builds_dir.join(&catalog.builds[0].stored_file);
        fs::write(stored_file, b"tampered")?;

        let error = switch(
            &paths,
            SwitchArgs {
                selector: "new".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )
        .unwrap_err();

        assert!(
            error
                .to_string()
                .contains("copied file hash did not match expected build hash")
        );
        let catalog = Catalog::load(&paths.catalog_path)?;
        assert!(
            catalog
                .builds
                .iter()
                .any(|build| build.source == "recovered from target 'linux'")
        );
        Ok(())
    }
}
