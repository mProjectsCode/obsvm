use anyhow::{Result, bail};

use crate::cli::{TargetAddArgs, TargetRemoveArgs};
use crate::config::{Config, Target};
use crate::paths::AppPaths;
use crate::util::expand_tilde;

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
