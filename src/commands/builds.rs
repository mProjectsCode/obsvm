use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;

use anyhow::{Result, bail};
use chrono::Local;

use crate::catalog::Catalog;
use crate::cli::{InfoArgs, PruneArgs, RemoveArgs};
use crate::config::Config;
use crate::paths::AppPaths;
use crate::util::{sha256_file, short_hash, unreferenced_files};

pub(crate) fn list(paths: &AppPaths) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let active_targets = active_targets_by_hash(&config);

    if catalog.builds.is_empty() {
        println!("no builds cataloged");
        return Ok(());
    }

    println!(
        "{:<24} {:<18} {:<12} {:<19} {:<12} {:<18} source",
        "id", "alias", "version", "downloaded", "hash", "active"
    );
    for build in &catalog.builds {
        let active = active_targets
            .get(&build.sha256)
            .map(|targets| targets.join(","))
            .unwrap_or_default();
        println!(
            "{:<24} {:<18} {:<12} {:<19} {:<12} {:<18} {}",
            build.id,
            build.alias.as_deref().unwrap_or("-"),
            build.version,
            build
                .timestamp
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S"),
            short_hash(&build.sha256),
            active,
            build.original_filename
        );
    }
    Ok(())
}

pub(crate) fn check(paths: &AppPaths) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let referenced_files = referenced_files(&catalog);
    let mut issue_count = 0;

    for build in &catalog.builds {
        let stored_path = paths.builds_dir.join(&build.stored_file);
        if !stored_path.is_file() {
            println!(
                "missing stored file for {}: {}",
                build.id,
                stored_path.display()
            );
            issue_count += 1;
        }
    }

    for unreferenced in unreferenced_files(&paths.builds_dir, &referenced_files)? {
        println!("unreferenced stored file: {}", unreferenced.display());
        issue_count += 1;
    }

    for target in &config.targets {
        let active_path = match target.active_asar_path() {
            Ok(path) => path,
            Err(error) => {
                println!("invalid target {}: {}", target.name, error);
                issue_count += 1;
                continue;
            }
        };

        if !active_path.exists() {
            println!("missing target {}: {}", target.name, active_path.display());
            issue_count += 1;
            continue;
        }

        let sha256 = sha256_file(&active_path)?;
        if catalog.by_hash(&sha256).is_none() {
            println!(
                "unknown active build at {}: {}",
                target.name,
                short_hash(&sha256)
            );
            issue_count += 1;
        }
    }

    issue_count += super::appimage_check(paths)?;

    if issue_count == 0 {
        println!("catalog ok");
    } else {
        bail!("found {issue_count} catalog issue(s)");
    }

    Ok(())
}

pub(crate) fn prune(paths: &AppPaths, args: PruneArgs) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let referenced_files = referenced_files(&catalog);

    if !paths.builds_dir.is_dir() {
        println!("no stored build files");
        return Ok(());
    }

    let unreferenced = unreferenced_files(&paths.builds_dir, &referenced_files)?;
    for path in &unreferenced {
        if args.dry_run {
            println!("would delete {}", path.display());
        } else {
            fs::remove_file(path)?;
            println!("deleted {}", path.display());
        }
    }

    if unreferenced.is_empty() {
        println!("no unreferenced stored build files");
    }

    Ok(())
}

pub(crate) fn remove(paths: &AppPaths, args: RemoveArgs) -> Result<()> {
    let mut catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let index = catalog.index_by_selector(&args.selector)?;
    let build = catalog.builds[index].clone();
    let active_targets = active_target_names(&config, &build.sha256);

    if !active_targets.is_empty() && !args.force {
        bail!(
            "build {} is active at {}; pass --force to delete it anyway",
            build.id,
            active_targets.join(", ")
        );
    }

    catalog.builds.remove(index);
    catalog.save(&paths.catalog_path)?;

    if args.keep_file {
        println!("deleted catalog entry for {}; kept stored file", build.id);
        return Ok(());
    }

    let stored_path = paths.builds_dir.join(&build.stored_file);
    match fs::remove_file(&stored_path) {
        Ok(()) => println!("deleted {} and {}", build.id, stored_path.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            println!(
                "deleted {}; stored file was already missing ({})",
                build.id,
                stored_path.display()
            );
        }
        Err(error) => return Err(error.into()),
    }

    Ok(())
}

pub(crate) fn info(paths: &AppPaths, args: InfoArgs) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let build = catalog.by_selector(&args.selector)?;
    println!("id: {}", build.id);
    println!("alias: {}", build.alias.as_deref().unwrap_or("-"));
    println!("version: {}", build.version);
    println!("sequence: {}", build.sequence);
    println!(
        "downloaded: {}",
        build
            .timestamp
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
    );
    println!("sha256: {}", build.sha256);
    println!("size: {}", build.size);
    println!("source: {}", build.source);
    println!("original filename: {}", build.original_filename);
    println!(
        "stored file: {}",
        paths.builds_dir.join(&build.stored_file).display()
    );
    Ok(())
}

fn active_targets_by_hash(config: &Config) -> HashMap<String, Vec<String>> {
    let mut active_targets = HashMap::new();
    for target in &config.targets {
        let Some(sha256) = target
            .active_asar_path()
            .ok()
            .and_then(|active_path| sha256_file(&active_path).ok())
        else {
            continue;
        };
        active_targets
            .entry(sha256)
            .or_insert_with(Vec::new)
            .push(target.name.clone());
    }
    active_targets
}

fn active_target_names(config: &Config, sha256: &str) -> Vec<String> {
    config
        .targets
        .iter()
        .filter_map(|target| {
            let active_path = target.active_asar_path().ok()?;
            let active_sha256 = sha256_file(&active_path).ok()?;
            (active_sha256 == sha256).then(|| target.name.clone())
        })
        .collect()
}

fn referenced_files(catalog: &Catalog) -> HashSet<String> {
    catalog
        .builds
        .iter()
        .map(|build| build.stored_file.clone())
        .collect()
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

    fn install_build(paths: &AppPaths, source: &Path, alias: Option<&str>) -> Result<()> {
        install(
            paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: alias.map(str::to_string),
                use_after_add: false,
                target: None,
                all_targets: false,
            },
        )?;
        Ok(())
    }

    #[test]
    fn remove_deletes_catalog_entry_and_stored_file() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha")?;
        install_build(&paths, &source, Some("old"))?;
        let stored_file = Catalog::load(&paths.catalog_path)?.builds[0]
            .stored_file
            .clone();
        let stored_path = paths.builds_dir.join(stored_file);

        remove(
            &paths,
            RemoveArgs {
                selector: "old".to_string(),
                force: false,
                keep_file: false,
            },
        )?;

        assert!(Catalog::load(&paths.catalog_path)?.builds.is_empty());
        assert!(!stored_path.exists());
        Ok(())
    }

    #[test]
    fn remove_refuses_active_build_without_force() -> Result<()> {
        let (temp, paths) = paths()?;
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target_dir = temp.path().join("target");
        let target = target_dir.join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha")?;
        write_file(&target, b"alpha")?;
        install_build(&paths, &source, Some("active"))?;
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                path: target_dir,
            },
        )?;

        let error = remove(
            &paths,
            RemoveArgs {
                selector: "active".to_string(),
                force: false,
                keep_file: false,
            },
        )
        .unwrap_err();

        assert!(error.to_string().contains("pass --force"));
        assert_eq!(Catalog::load(&paths.catalog_path)?.builds.len(), 1);
        Ok(())
    }

    #[test]
    fn prune_deletes_unreferenced_stored_files() -> Result<()> {
        let (_temp, paths) = paths()?;
        fs::create_dir_all(&paths.builds_dir)?;
        let orphan = paths.builds_dir.join("orphan.asar");
        fs::write(&orphan, b"orphan")?;

        prune(&paths, PruneArgs { dry_run: false })?;

        assert!(!orphan.exists());
        Ok(())
    }
}
