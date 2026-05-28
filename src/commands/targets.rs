use anyhow::{Result, bail};

use crate::catalog::{AppImageCatalog, Catalog};
use crate::cli::{TargetAddArgs, TargetCurrentArgs, TargetRemoveArgs};
use crate::config::{Config, Target};
use crate::paths::AppPaths;
use crate::util::{expand_tilde, sha256_file, short_hash};

pub(crate) fn targets_list(paths: &AppPaths) -> Result<()> {
    let config = Config::load(&paths.config_path)?;
    if config.targets.is_empty() {
        println!("no targets configured");
        return Ok(());
    }

    let catalog = Catalog::load(&paths.catalog_path)?;
    let installer = active_installer_label(paths)?;
    print_targets(&config.targets, &catalog, &installer)?;
    Ok(())
}

pub(crate) fn targets_add(paths: &AppPaths, args: TargetAddArgs) -> Result<()> {
    let mut config = Config::load(&paths.config_path)?;
    let target_path = expand_tilde(args.path);
    Target {
        name: args.name.clone(),
        path: target_path.clone(),
    }
    .active_asar_path()?;

    if let Some(target) = config
        .targets
        .iter_mut()
        .find(|target| target.name == args.name)
    {
        target.path = target_path;
    } else {
        config.targets.push(crate::config::Target {
            name: args.name,
            path: target_path,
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

pub(crate) fn target_current(paths: &AppPaths, args: TargetCurrentArgs) -> Result<()> {
    let catalog = Catalog::load(&paths.catalog_path)?;
    let config = Config::load(&paths.config_path)?;
    let targets = if let Some(name) = args.name.as_deref() {
        vec![config.target(name)?.clone()]
    } else {
        config.targets.clone()
    };

    if targets.is_empty() {
        bail!("no targets configured");
    }

    for target in targets {
        let active_path = match target.active_asar_path() {
            Ok(path) => path,
            Err(error) => {
                println!("{}: invalid ({})", target.name, error);
                continue;
            }
        };

        if !active_path.exists() {
            println!("{}: missing ({})", target.name, active_path.display());
            continue;
        }

        let sha256 = sha256_file(&active_path)?;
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

pub(crate) fn status(paths: &AppPaths) -> Result<()> {
    let config = Config::load(&paths.config_path)?;
    let catalog = Catalog::load(&paths.catalog_path)?;
    let installer = active_installer_label(paths)?;

    println!("installer: {installer}");
    if config.targets.is_empty() {
        println!("targets: none");
        return Ok(());
    }

    print_targets(&config.targets, &catalog, &installer)
}

fn print_targets(targets: &[Target], catalog: &Catalog, installer: &str) -> Result<()> {
    println!("{:<18} {:<24} {:<26} path", "name", "build", "installer");
    for target in targets {
        println!(
            "{:<18} {:<24} {:<26} {}",
            target.name,
            target_build_label(target, catalog)?,
            installer,
            target.path.display()
        );
    }
    Ok(())
}

fn active_installer_label(paths: &AppPaths) -> Result<String> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    Ok(catalog
        .active()
        .map(|installer| installer.id.clone())
        .unwrap_or_else(|| "-".to_string()))
}

fn target_build_label(target: &Target, catalog: &Catalog) -> Result<String> {
    let active_path = match target.active_asar_path() {
        Ok(path) => path,
        Err(_) => return Ok("invalid".to_string()),
    };

    if !active_path.exists() {
        return Ok("missing".to_string());
    }

    let sha256 = sha256_file(&active_path)?;
    Ok(catalog
        .by_hash(&sha256)
        .map(|build| build.id.clone())
        .unwrap_or_else(|| format!("unknown:{}", short_hash(&sha256))))
}
