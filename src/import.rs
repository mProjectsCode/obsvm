pub(crate) mod source;
mod storage;

use std::io::{self, BufRead, IsTerminal, Write};

use anyhow::{Context, Result, bail};

use crate::catalog::Catalog;
use crate::cli::{InstallArgs, SwitchArgs};
use crate::config::Config;
use crate::import::source::{FetchedSource, fetch_source, normalize_asar};
pub(crate) use crate::import::storage::{
    CatalogBuildMetadata, copy_to_catalog_temp, store_catalog_build,
};
use crate::paths::AppPaths;
use crate::util::short_hash;

pub(crate) fn install(paths: &AppPaths, args: InstallArgs) -> Result<()> {
    let InstallArgs {
        source,
        version: requested_version,
        alias: requested_alias,
        use_after_add,
        target,
        all_targets,
    } = args;

    validate_install_request(requested_version.as_deref(), requested_alias.as_deref())?;
    validate_use_request(use_after_add, target.as_deref(), all_targets)?;

    let downloaded = fetch_source(&source)?;
    let version = resolve_install_version(requested_version.as_deref(), &downloaded)?;
    let alias = requested_alias.or_else(|| downloaded.default_alias(&version));

    let mut catalog = Catalog::load(&paths.catalog_path)?;
    let normalized = normalize_asar(&downloaded)?;
    let prepared = copy_to_catalog_temp(paths, &normalized.path)?;

    if let Some(index) = catalog
        .builds
        .iter()
        .position(|build| build.sha256 == prepared.sha256)
    {
        update_existing_build_alias(paths, &mut catalog, index, alias)?;
        let build = &catalog.builds[index];
        println!(
            "already cataloged: {} {} ({})",
            build.id,
            alias_label(build.alias.as_deref()),
            short_hash(&build.sha256)
        );
        switch_or_prompt_after_install(paths, &build.id, use_after_add, target, all_targets)?;
        return Ok(());
    }

    catalog.ensure_alias_available(alias.as_deref(), None)?;
    let record = store_catalog_build(
        paths,
        &mut catalog,
        prepared,
        CatalogBuildMetadata {
            alias,
            version,
            source,
            original_filename: downloaded.original_filename,
        },
    )?;

    println!(
        "installed: {} {} ({})",
        record.id,
        alias_label(record.alias.as_deref()),
        short_hash(&record.sha256)
    );
    catalog.save(&paths.catalog_path)?;
    switch_or_prompt_after_install(paths, &record.id, use_after_add, target, all_targets)
}

fn validate_install_request(version: Option<&str>, alias: Option<&str>) -> Result<()> {
    if matches!(alias, Some(alias) if alias.trim().is_empty()) {
        bail!("alias must not be empty");
    }
    if matches!(version, Some(version) if version.trim().is_empty()) {
        bail!("version must not be empty");
    }
    Ok(())
}

fn validate_use_request(
    use_after_add: bool,
    target: Option<&str>,
    all_targets: bool,
) -> Result<()> {
    if !use_after_add && (target.is_some() || all_targets) {
        bail!("pass --use when selecting targets during build add");
    }
    if target.is_some() && all_targets {
        bail!("use either --target or --all, not both");
    }
    Ok(())
}

fn update_existing_build_alias(
    paths: &AppPaths,
    catalog: &mut Catalog,
    index: usize,
    alias: Option<String>,
) -> Result<()> {
    let Some(alias) = alias else {
        return Ok(());
    };

    catalog.ensure_alias_available(Some(&alias), Some(&catalog.builds[index].sha256))?;
    catalog.builds[index].alias = Some(alias);
    catalog.save(&paths.catalog_path)
}

fn alias_label(alias: Option<&str>) -> String {
    alias
        .map(|alias| format!("alias {alias}"))
        .unwrap_or_else(|| "no alias".to_string())
}

fn resolve_install_version(
    requested_version: Option<&str>,
    downloaded: &FetchedSource,
) -> Result<String> {
    if let Some(version) = requested_version {
        return Ok(version.to_string());
    }

    prompt_install_version(downloaded.default_version())
}

fn is_interactive() -> bool {
    if cfg!(test) {
        return false;
    }
    if std::env::var_os("OBSVM_NONINTERACTIVE").is_some() {
        return false;
    }
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

fn prompt_install_version(default: String) -> Result<String> {
    if !is_interactive() {
        return Ok(default);
    }

    let answer = prompt_line(&format!("Version [{default}]: "))?;
    let version = if answer.trim().is_empty() {
        default
    } else {
        answer.trim().to_string()
    };
    if version.trim().is_empty() {
        bail!("version must not be empty");
    }
    Ok(version)
}

fn switch_or_prompt_after_install(
    paths: &AppPaths,
    build_id: &str,
    use_after_add: bool,
    target: Option<String>,
    all_targets: bool,
) -> Result<()> {
    if use_after_add {
        return crate::switching::switch(
            paths,
            SwitchArgs {
                selector: build_id.to_string(),
                target,
                all_targets,
            },
        );
    }

    if !is_interactive() {
        return Ok(());
    }

    let config = Config::load(&paths.config_path)?;
    match config.targets.as_slice() {
        [] => Ok(()),
        [target] => {
            if prompt_yes_no(&format!(
                "Switch target '{}' to {} now? [y/N] ",
                target.name, build_id
            ))? {
                crate::switching::switch(
                    paths,
                    SwitchArgs {
                        selector: build_id.to_string(),
                        target: Some(target.name.clone()),
                        all_targets: false,
                    },
                )?;
            }
            Ok(())
        }
        targets => {
            if prompt_yes_no(&format!(
                "Switch all {} configured targets to {} now? [y/N] ",
                targets.len(),
                build_id
            ))? {
                crate::switching::switch(
                    paths,
                    SwitchArgs {
                        selector: build_id.to_string(),
                        target: None,
                        all_targets: true,
                    },
                )?;
            }
            Ok(())
        }
    }
}

fn prompt_yes_no(prompt: &str) -> Result<bool> {
    let answer = prompt_line(prompt)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn prompt_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush().context("failed to flush prompt")?;

    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .context("failed to read prompt answer")?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;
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
    fn installs_local_asar() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        write_file(&source, b"alpha");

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
        )
        .unwrap();

        let catalog = Catalog::load(&paths.catalog_path).unwrap();
        assert_eq!(catalog.builds.len(), 1);
        assert_eq!(catalog.builds[0].id, "1.2.3-build.1");
        assert_eq!(catalog.builds[0].alias.as_deref(), Some("latest"));
        assert_eq!(catalog.builds[0].size, 5);
    }

    #[test]
    fn add_can_switch_target_immediately() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        let target_dir = temp.path().join("target");
        let target = target_dir.join("obsidian-1.2.3.asar");
        write_file(&source, b"new");
        write_file(&target, b"old");
        Config {
            targets: vec![crate::config::Target {
                name: "linux".to_string(),
                path: target_dir,
            }],
        }
        .save(&paths.config_path)
        .unwrap();

        install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("latest".to_string()),
                use_after_add: true,
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )
        .unwrap();

        assert_eq!(fs::read(target).unwrap(), b"new");
    }

    #[test]
    fn add_rejects_target_without_use() {
        let (temp, paths) = paths();
        let source = temp.path().join("obsidian-1.2.3.asar");
        write_file(&source, b"new");

        let error = install(
            &paths,
            InstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: None,
                use_after_add: false,
                target: Some("linux".to_string()),
                all_targets: false,
            },
        )
        .unwrap_err();

        assert!(error.to_string().contains("pass --use"));
    }
}
