use anyhow::{Result, bail};

use crate::catalog::Catalog;
use crate::cli::{AliasClearArgs, AliasSetArgs};
use crate::paths::AppPaths;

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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;
    use crate::cli::InstallArgs;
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

    fn install_build(paths: &AppPaths, source: &Path, alias: Option<&str>) {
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
                selector: "1.2.3-build.1".to_string(),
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
}
