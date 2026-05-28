use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;

use anyhow::{Result, bail};
use chrono::Local;

use crate::catalog::Catalog;
use crate::cli::{
    AliasClearArgs, AliasSetArgs, CurrentArgs, InfoArgs, PruneArgs, RemoveArgs, TargetAddArgs,
    TargetRemoveArgs,
};
use crate::config::Config;
use crate::paths::AppPaths;
use crate::util::{ensure_asar_path, expand_tilde, sha256_file, short_hash};

pub(crate) fn list(paths: &AppPaths) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let active_hashes = active_hashes(&config);

    if catalog.builds.is_empty() {
        println!("no builds cataloged");
        return Ok(());
    }

    println!(
        "{:<24} {:<18} {:<12} {:<19} {:<12} {:<8} source",
        "id", "alias", "version", "downloaded", "hash", "active"
    );
    for build in &catalog.builds {
        let active = if active_hashes.contains(&build.sha256) {
            "yes"
        } else {
            ""
        };
        println!(
            "{:<24} {:<18} {:<12} {:<19} {:<12} {:<8} {}",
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

    if paths.builds_dir.is_dir() {
        for entry in fs::read_dir(&paths.builds_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !referenced_files.contains(name) {
                println!("unreferenced stored file: {}", path.display());
                issue_count += 1;
            }
        }
    }

    for target in &config.targets {
        if !target.path.exists() {
            println!("missing target {}: {}", target.name, target.path.display());
            issue_count += 1;
            continue;
        }

        let sha256 = sha256_file(&target.path)?;
        if catalog.by_hash(&sha256).is_none() {
            println!(
                "unknown active build at {}: {}",
                target.name,
                short_hash(&sha256)
            );
            issue_count += 1;
        }
    }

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
    let mut pruned = 0;

    if !paths.builds_dir.is_dir() {
        println!("no stored build files");
        return Ok(());
    }

    for entry in fs::read_dir(&paths.builds_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if referenced_files.contains(name) {
            continue;
        }

        if args.dry_run {
            println!("would delete {}", path.display());
        } else {
            fs::remove_file(&path)?;
            println!("deleted {}", path.display());
        }
        pruned += 1;
    }

    if pruned == 0 {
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
            "build {} is active at {}; pass --force to remove it anyway",
            build.id,
            active_targets.join(", ")
        );
    }

    catalog.builds.remove(index);
    catalog.save(&paths.catalog_path)?;

    if args.keep_file {
        println!("removed catalog entry for {}; kept stored file", build.id);
        return Ok(());
    }

    let stored_path = paths.builds_dir.join(&build.stored_file);
    match fs::remove_file(&stored_path) {
        Ok(()) => println!("removed {} and {}", build.id, stored_path.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            println!(
                "removed {}; stored file was already missing ({})",
                build.id,
                stored_path.display()
            );
        }
        Err(error) => return Err(error.into()),
    }

    Ok(())
}

pub(crate) fn current(paths: &AppPaths, args: CurrentArgs) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let targets = if let Some(name) = args.target.as_deref() {
        vec![config.target(name)?.clone()]
    } else {
        config.targets.clone()
    };

    if targets.is_empty() {
        bail!("no targets configured");
    }

    for target in targets {
        if !target.path.exists() {
            println!("{}: missing ({})", target.name, target.path.display());
            continue;
        }

        let sha256 = sha256_file(&target.path)?;
        match catalog.by_hash(&sha256) {
            Some(build) => println!(
                "{}: {} {} ({})",
                target.name,
                build.id,
                build
                    .alias
                    .as_deref()
                    .map(|alias| format!("alias {alias}"))
                    .unwrap_or_else(|| "no alias".to_string()),
                short_hash(&sha256)
            ),
            None => println!("{}: unknown ({})", target.name, short_hash(&sha256)),
        }
    }

    Ok(())
}

pub(crate) fn targets_list(paths: &AppPaths) -> Result<()> {
    let config = Config::load(&paths.config_path)?;
    if config.targets.is_empty() {
        println!("no targets configured");
        return Ok(());
    }

    println!("{:<18} path", "name");
    for target in config.targets {
        println!("{:<18} {}", target.name, target.path.display());
    }
    Ok(())
}

pub(crate) fn targets_add(paths: &AppPaths, args: TargetAddArgs) -> Result<()> {
    let mut config = Config::load(&paths.config_path)?;
    let active_asar_path = expand_tilde(args.active_asar_path);
    ensure_asar_path(&active_asar_path)?;

    if let Some(target) = config
        .targets
        .iter_mut()
        .find(|target| target.name == args.name)
    {
        target.path = active_asar_path;
    } else {
        config.targets.push(crate::config::Target {
            name: args.name,
            path: active_asar_path,
        });
    }
    config.targets.sort_by(|a, b| a.name.cmp(&b.name));
    config.save(&paths.config_path)?;
    println!("target saved");
    Ok(())
}

pub(crate) fn targets_remove(paths: &AppPaths, args: TargetRemoveArgs) -> Result<()> {
    let mut config = Config::load(&paths.config_path)?;
    let before = config.targets.len();
    config.targets.retain(|target| target.name != args.name);
    if config.targets.len() == before {
        bail!("unknown target '{}'", args.name);
    }
    config.save(&paths.config_path)?;
    println!("target removed");
    Ok(())
}

pub(crate) fn alias_list(paths: &AppPaths) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let aliased: Vec<_> = catalog
        .builds
        .iter()
        .filter(|build| build.alias.is_some())
        .collect();

    if aliased.is_empty() {
        println!("no aliases configured");
        return Ok(());
    }

    println!("{:<18} build", "alias");
    for build in aliased {
        println!("{:<18} {}", build.alias.as_deref().unwrap_or("-"), build.id);
    }
    Ok(())
}

pub(crate) fn alias_set(paths: &AppPaths, args: AliasSetArgs) -> Result<()> {
    let mut catalog = Catalog::load(&paths.catalog_path)?;
    let index = catalog.index_by_selector(&args.selector)?;
    let sha256 = catalog.builds[index].sha256.clone();
    catalog.ensure_alias_available(Some(&args.alias), Some(&sha256))?;
    catalog.builds[index].alias = Some(args.alias.clone());
    catalog.save(&paths.catalog_path)?;
    println!(
        "alias saved: {} -> {}",
        args.alias, catalog.builds[index].id
    );
    Ok(())
}

pub(crate) fn alias_clear(paths: &AppPaths, args: AliasClearArgs) -> Result<()> {
    let mut catalog = Catalog::load(&paths.catalog_path)?;
    let index = catalog.index_by_selector(&args.selector)?;
    let build_id = catalog.builds[index].id.clone();
    if catalog.builds[index].alias.is_none() {
        bail!("build {build_id} has no alias");
    }
    catalog.builds[index].alias = None;
    catalog.save(&paths.catalog_path)?;
    println!("alias cleared for {build_id}");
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

fn active_hashes(config: &Config) -> HashSet<String> {
    config
        .targets
        .iter()
        .filter_map(|target| sha256_file(&target.path).ok())
        .collect()
}

fn active_target_names(config: &Config, sha256: &str) -> Vec<String> {
    config
        .targets
        .iter()
        .filter_map(|target| {
            let active_sha256 = sha256_file(&target.path).ok()?;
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
    use crate::import::install;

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

    fn install_build(paths: &AppPaths, source: &Path, alias: Option<&str>) {
        install(
            paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: alias.map(str::to_string),
            },
        )
        .unwrap();
    }

    #[test]
    fn alias_set_and_clear_update_catalog() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha");
        install_build(&paths, &source, None);

        alias_set(
            &paths,
            AliasSetArgs {
                selector: "1.2.3-alpha.1".to_string(),
                alias: "latest".to_string(),
            },
        )
        .unwrap();
        let catalog = Catalog::load(&paths.catalog_path).unwrap();
        assert_eq!(catalog.builds[0].alias.as_deref(), Some("latest"));

        alias_clear(
            &paths,
            AliasClearArgs {
                selector: "latest".to_string(),
            },
        )
        .unwrap();
        let catalog = Catalog::load(&paths.catalog_path).unwrap();
        assert_eq!(catalog.builds[0].alias, None);
    }

    #[test]
    fn remove_deletes_catalog_entry_and_stored_file() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha");
        install_build(&paths, &source, Some("old"));
        let stored_file = Catalog::load(&paths.catalog_path).unwrap().builds[0]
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
        )
        .unwrap();

        assert!(
            Catalog::load(&paths.catalog_path)
                .unwrap()
                .builds
                .is_empty()
        );
        assert!(!stored_path.exists());
    }

    #[test]
    fn remove_refuses_active_build_without_force() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target = temp.path().join("target").join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha");
        write_file(&target, b"alpha");
        install_build(&paths, &source, Some("active"));
        targets_add(
            &paths,
            TargetAddArgs {
                name: "linux".to_string(),
                active_asar_path: target,
            },
        )
        .unwrap();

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
        assert_eq!(Catalog::load(&paths.catalog_path).unwrap().builds.len(), 1);
    }

    #[test]
    fn prune_deletes_unreferenced_stored_files() {
        let (_temp, paths) = paths();
        fs::create_dir_all(&paths.builds_dir).unwrap();
        let orphan = paths.builds_dir.join("orphan.asar");
        fs::write(&orphan, b"orphan").unwrap();

        prune(&paths, PruneArgs { dry_run: false }).unwrap();

        assert!(!orphan.exists());
    }
}
