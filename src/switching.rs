use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use tempfile::NamedTempFile;

use crate::catalog::{BuildRecord, Catalog};
use crate::cli::SwitchArgs;
use crate::config::{Config, Target};
use crate::import::{copy_to_catalog_temp, persist_catalog_file};
use crate::paths::AppPaths;
use crate::util::{
    MAX_ASAR_BYTES, build_id, copy_limited, ensure_file_exists, infer_version_from_path,
    sha256_file, short_hash,
};

pub(crate) fn switch(paths: &AppPaths, args: SwitchArgs) -> Result<()> {
    let mut catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let targets = config.selected_targets(args.target.as_deref(), args.all_targets)?;
    let build = catalog.by_selector(&args.selector)?.clone();
    let source = paths.builds_dir.join(&build.stored_file);
    ensure_file_exists(&source)?;

    for target in targets {
        if catalog_unknown_active(paths, &mut catalog, &target)? {
            catalog.save(&paths.catalog_path)?;
        }
        switch_target(&source, &build.sha256, &target)?;
        println!("switched {} to {}", target.name, build.id);
    }

    catalog.save(&paths.catalog_path)
}

fn catalog_unknown_active(
    paths: &AppPaths,
    catalog: &mut Catalog,
    target: &Target,
) -> Result<bool> {
    if !target.path.exists() {
        return Ok(false);
    }

    let prepared = copy_to_catalog_temp(paths, &target.path)?;
    if catalog.by_hash(&prepared.sha256).is_some() {
        return Ok(false);
    }

    let version = infer_version_from_path(&target.path).unwrap_or_else(|| "unknown".to_string());
    let sequence = catalog.next_sequence(&version);
    let id = build_id(&version, sequence);
    catalog.ensure_id_available(&id)?;

    let stored_file = format!("{id}-{}.asar", short_hash(&prepared.sha256));
    let stored_path = paths.builds_dir.join(&stored_file);
    let sha256 = prepared.sha256.clone();
    let size = prepared.size;
    persist_catalog_file(prepared, &stored_path)?;

    let original_filename = target
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("active.asar")
        .to_string();

    catalog.builds.push(BuildRecord {
        id: id.clone(),
        alias: None,
        version,
        sequence,
        timestamp: Utc::now(),
        source: format!("recovered from target '{}'", target.name),
        original_filename,
        sha256,
        size,
        stored_file,
    });
    println!(
        "preserved unknown active build from {} as {}",
        target.name, id
    );
    Ok(true)
}

fn switch_target(source: &Path, expected_sha256: &str, target: &Target) -> Result<()> {
    let parent = target.path.parent().unwrap_or_else(|| Path::new("."));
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

    temp.persist(&target.path).map(|_| ()).map_err(|error| {
        anyhow!(
            "failed to replace {}: {}",
            target.path.display(),
            error.error
        )
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;
    use crate::cli::{InstallArgs, TargetAddArgs};
    use crate::commands::targets_add;
    use crate::import::install;
    use crate::paths::AppPaths;

    fn paths() -> (TempDir, AppPaths) {
        let temp = TempDir::new().unwrap();
        let paths = AppPaths::from_root(temp.path().join("home"));
        (temp, paths)
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn switches_local_asar_to_configured_target() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target = temp.path().join("target").join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha");

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("latest".to_string()),
            },
        )
        .unwrap();
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                active_asar_path: target.clone(),
            },
        )
        .unwrap();
        switch(
            &paths,
            SwitchArgs {
                selector: "latest".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )
        .unwrap();

        assert_eq!(fs::read(target).unwrap(), b"alpha");
    }

    #[test]
    fn preserves_unknown_active_before_switching() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target = temp.path().join("target").join("obsidian-1.2.3.asar");
        write_file(&source, b"new");
        write_file(&target, b"existing");

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
            },
        )
        .unwrap();
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                active_asar_path: target,
            },
        )
        .unwrap();
        switch(
            &paths,
            SwitchArgs {
                selector: "new".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )
        .unwrap();

        let catalog = Catalog::load(&paths.catalog_path).unwrap();
        assert_eq!(catalog.builds.len(), 2);
        assert!(
            catalog
                .builds
                .iter()
                .any(|build| build.source == "recovered from target 'linux'")
        );
    }

    #[test]
    fn switch_does_not_reuse_stale_deterministic_temp_file() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target = temp.path().join("target").join("obsidian-1.2.3.asar");
        let stale_temp = target.with_extension("asar.tmp");
        write_file(&source, b"new");
        write_file(&target, b"old");
        write_file(&stale_temp, b"stale");

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
            },
        )
        .unwrap();
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                active_asar_path: target.clone(),
            },
        )
        .unwrap();
        switch(
            &paths,
            SwitchArgs {
                selector: "new".to_string(),
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )
        .unwrap();

        assert_eq!(fs::read(target).unwrap(), b"new");
        assert_eq!(fs::read(stale_temp).unwrap(), b"stale");
    }

    #[test]
    fn preserves_unknown_active_even_if_replacement_fails() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target = temp.path().join("target").join("obsidian-1.2.3.asar");
        write_file(&source, b"new");
        write_file(&target, b"existing");

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("new".to_string()),
            },
        )
        .unwrap();
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                active_asar_path: target,
            },
        )
        .unwrap();

        let catalog = Catalog::load(&paths.catalog_path).unwrap();
        let stored_file = paths.builds_dir.join(&catalog.builds[0].stored_file);
        fs::write(stored_file, b"tampered").unwrap();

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
        let catalog = Catalog::load(&paths.catalog_path).unwrap();
        assert!(
            catalog
                .builds
                .iter()
                .any(|build| build.source == "recovered from target 'linux'")
        );
    }
}
