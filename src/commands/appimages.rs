use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufRead, ErrorKind, IsTerminal, Write};
#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{Local, Utc};
use tempfile::NamedTempFile;

use crate::catalog::{AppImageCatalog, AppImageRecord};
use crate::cli::{
    AliasClearArgs, AliasSetArgs, AppImageInfoArgs, AppImageInstallArgs, AppImagePruneArgs,
    AppImageRemoveArgs, AppImageUseArgs,
};
use crate::import::source::fetch_appimage_source;
use crate::paths::AppPaths;
use crate::util::{MAX_APPIMAGE_BYTES, appimage_id, copy_limited, sha256_file, short_hash};

pub(crate) fn appimage_install(paths: &AppPaths, args: AppImageInstallArgs) -> Result<()> {
    let AppImageInstallArgs {
        source,
        version: requested_version,
        alias: requested_alias,
        use_after_add,
    } = args;
    validate_install_request(requested_version.as_deref(), requested_alias.as_deref())?;

    let downloaded = fetch_appimage_source(&source)?;
    let version = requested_version.unwrap_or_else(|| downloaded.default_version());
    let alias = requested_alias.or_else(|| downloaded.default_alias(&version));
    let mut catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let prepared = copy_to_appimage_temp(paths, &downloaded.path)?;

    if let Some(index) = catalog
        .appimages
        .iter()
        .position(|appimage| appimage.sha256 == prepared.sha256)
    {
        update_existing_alias(paths, &mut catalog, index, alias)?;
        let appimage = &catalog.appimages[index];
        println!(
            "already cataloged: {} {} ({})",
            appimage.id,
            alias_label(appimage.alias.as_deref()),
            short_hash(&appimage.sha256)
        );
        use_or_prompt_after_install(paths, &appimage.id, use_after_add)?;
        return Ok(());
    }

    catalog.ensure_alias_available(alias.as_deref(), None)?;
    let record = store_appimage(
        paths,
        &mut catalog,
        prepared,
        AppImageMetadata {
            alias,
            version,
            source,
            original_filename: downloaded.original_filename,
        },
    )?;

    println!(
        "installed installer: {} {} ({})",
        record.id,
        alias_label(record.alias.as_deref()),
        short_hash(&record.sha256)
    );
    catalog.save(&paths.appimage_catalog_path)?;
    use_or_prompt_after_install(paths, &record.id, use_after_add)
}

pub(crate) fn appimage_list(paths: &AppPaths) -> Result<()> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    if catalog.appimages.is_empty() {
        println!("no installers cataloged");
        return Ok(());
    }

    println!(
        "{:<26} {:<18} {:<12} {:<19} {:<12} {:<8} source",
        "id", "alias", "version", "downloaded", "hash", "active"
    );
    for appimage in &catalog.appimages {
        let active = if catalog.active_id.as_deref() == Some(appimage.id.as_str()) {
            "yes"
        } else {
            ""
        };
        println!(
            "{:<26} {:<18} {:<12} {:<19} {:<12} {:<8} {}",
            appimage.id,
            appimage.alias.as_deref().unwrap_or("-"),
            appimage.version,
            appimage
                .timestamp
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S"),
            short_hash(&appimage.sha256),
            active,
            appimage.original_filename
        );
    }
    Ok(())
}

pub(crate) fn appimage_use(paths: &AppPaths, args: AppImageUseArgs) -> Result<()> {
    let mut catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let appimage = catalog.by_selector(&args.selector)?.clone();
    activate_appimage(paths, &appimage)?;
    catalog.active_id = Some(appimage.id.clone());
    catalog.save(&paths.appimage_catalog_path)?;
    println!(
        "active installer: {} ({})",
        appimage.id,
        paths.obsidian_command_path().display()
    );
    Ok(())
}

pub(crate) fn appimage_current(paths: &AppPaths) -> Result<()> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let Some(appimage) = catalog.active() else {
        bail!("no active installer");
    };
    println!(
        "{} {} ({})",
        appimage.id,
        appimage
            .alias
            .as_deref()
            .map(|alias| format!("alias {alias}"))
            .unwrap_or_else(|| "no alias".to_string()),
        short_hash(&appimage.sha256)
    );
    println!("command: {}", paths.obsidian_command_path().display());
    Ok(())
}

pub(crate) fn appimage_info(paths: &AppPaths, args: AppImageInfoArgs) -> Result<()> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let appimage = catalog.by_selector(&args.selector)?;
    println!("id: {}", appimage.id);
    println!("alias: {}", appimage.alias.as_deref().unwrap_or("-"));
    println!("version: {}", appimage.version);
    println!("sequence: {}", appimage.sequence);
    println!(
        "downloaded: {}",
        appimage
            .timestamp
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
    );
    println!("sha256: {}", appimage.sha256);
    println!("size: {}", appimage.size);
    println!("source: {}", appimage.source);
    println!("original filename: {}", appimage.original_filename);
    println!(
        "stored file: {}",
        paths.appimages_dir.join(&appimage.stored_file).display()
    );
    Ok(())
}

pub(crate) fn appimage_remove(paths: &AppPaths, args: AppImageRemoveArgs) -> Result<()> {
    let mut catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let index = catalog.index_by_selector(&args.selector)?;
    let appimage = catalog.appimages[index].clone();
    if catalog.active_id.as_deref() == Some(appimage.id.as_str()) && !args.force {
        bail!(
            "installer {} is active; pass --force to delete it anyway",
            appimage.id
        );
    }

    if catalog.active_id.as_deref() == Some(appimage.id.as_str()) {
        catalog.active_id = None;
        remove_managed_command(paths)?;
        remove_file_if_exists(paths.active_appimage_path())?;
    }

    catalog.appimages.remove(index);
    catalog.save(&paths.appimage_catalog_path)?;

    if args.keep_file {
        println!(
            "deleted catalog entry for {}; kept stored file",
            appimage.id
        );
        return Ok(());
    }

    let stored_path = paths.appimages_dir.join(&appimage.stored_file);
    match fs::remove_file(&stored_path) {
        Ok(()) => println!("deleted {} and {}", appimage.id, stored_path.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            println!(
                "deleted {}; stored file was already missing ({})",
                appimage.id,
                stored_path.display()
            );
        }
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

pub(crate) fn appimage_prune(paths: &AppPaths, args: AppImagePruneArgs) -> Result<()> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let referenced: HashSet<_> = catalog
        .appimages
        .iter()
        .map(|appimage| appimage.stored_file.clone())
        .collect();

    if !paths.appimages_dir.is_dir() {
        println!("no stored installer files");
        return Ok(());
    }

    let mut unreferenced = Vec::new();
    for entry in fs::read_dir(&paths.appimages_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !referenced.contains(name) {
            unreferenced.push(path);
        }
    }

    for path in &unreferenced {
        if args.dry_run {
            println!("would delete {}", path.display());
        } else {
            fs::remove_file(path)?;
            println!("deleted {}", path.display());
        }
    }

    if unreferenced.is_empty() {
        println!("no unreferenced stored installer files");
    }
    Ok(())
}

pub(crate) fn appimage_check(paths: &AppPaths) -> Result<usize> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let referenced: HashSet<_> = catalog
        .appimages
        .iter()
        .map(|appimage| appimage.stored_file.clone())
        .collect();
    let mut issue_count = 0;

    for appimage in &catalog.appimages {
        let stored_path = paths.appimages_dir.join(&appimage.stored_file);
        if !stored_path.is_file() {
            println!(
                "missing stored installer file for {}: {}",
                appimage.id,
                stored_path.display()
            );
            issue_count += 1;
        }
    }

    for unreferenced in unreferenced_appimage_files(paths, &referenced)? {
        println!(
            "unreferenced stored installer file: {}",
            unreferenced.display()
        );
        issue_count += 1;
    }

    if let Some(active_id) = catalog.active_id.as_deref() {
        let Some(active) = catalog.active() else {
            println!("active installer id is not cataloged: {active_id}");
            return Ok(issue_count + 1);
        };

        let active_path = paths.active_appimage_path();
        if !active_path.exists() {
            println!("missing active installer link: {}", active_path.display());
            issue_count += 1;
        } else {
            let active_sha256 = sha256_file(&active_path)?;
            if active_sha256 != active.sha256 {
                println!(
                    "active installer link points at unexpected file: {} ({})",
                    active_path.display(),
                    short_hash(&active_sha256)
                );
                issue_count += 1;
            }
        }

        let command_path = paths.obsidian_command_path();
        if command_path.exists() || fs::symlink_metadata(&command_path).is_ok() {
            if let Err(error) = ensure_managed_command(&command_path, &active_path) {
                println!("invalid obsidian command: {error}");
                issue_count += 1;
            }
        } else {
            println!(
                "missing managed obsidian command: {}",
                command_path.display()
            );
            issue_count += 1;
        }
    }

    Ok(issue_count)
}

pub(crate) fn appimage_alias_list(paths: &AppPaths) -> Result<()> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let aliased: Vec<_> = catalog
        .appimages
        .iter()
        .filter(|appimage| appimage.alias.is_some())
        .collect();

    if aliased.is_empty() {
        println!("no installer aliases configured");
        return Ok(());
    }

    println!("{:<18} installer", "alias");
    for appimage in aliased {
        println!(
            "{:<18} {}",
            appimage.alias.as_deref().unwrap_or("-"),
            appimage.id
        );
    }
    Ok(())
}

pub(crate) fn appimage_alias_set(paths: &AppPaths, args: AliasSetArgs) -> Result<()> {
    let mut catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let index = catalog.index_by_selector(&args.selector)?;
    let sha256 = catalog.appimages[index].sha256.clone();
    catalog.ensure_alias_available(Some(&args.alias), Some(&sha256))?;
    catalog.appimages[index].alias = Some(args.alias.clone());
    catalog.save(&paths.appimage_catalog_path)?;
    println!(
        "installer alias saved: {} -> {}",
        args.alias, catalog.appimages[index].id
    );
    Ok(())
}

pub(crate) fn appimage_alias_clear(paths: &AppPaths, args: AliasClearArgs) -> Result<()> {
    let mut catalog = AppImageCatalog::load(&paths.appimage_catalog_path)?;
    let index = catalog.index_by_selector(&args.selector)?;
    let appimage_id = catalog.appimages[index].id.clone();
    if catalog.appimages[index].alias.is_none() {
        bail!("installer {appimage_id} has no alias");
    }
    catalog.appimages[index].alias = None;
    catalog.save(&paths.appimage_catalog_path)?;
    println!("installer alias cleared for {appimage_id}");
    Ok(())
}

pub(crate) fn active_appimage_version(paths: &AppPaths) -> Option<String> {
    let catalog = AppImageCatalog::load(&paths.appimage_catalog_path).ok()?;
    catalog.active().map(|appimage| appimage.version.clone())
}

struct PreparedAppImage {
    temp: NamedTempFile,
    sha256: String,
    size: u64,
}

struct AppImageMetadata {
    alias: Option<String>,
    version: String,
    source: String,
    original_filename: String,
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

fn update_existing_alias(
    paths: &AppPaths,
    catalog: &mut AppImageCatalog,
    index: usize,
    alias: Option<String>,
) -> Result<()> {
    let Some(alias) = alias else {
        return Ok(());
    };

    catalog.ensure_alias_available(Some(&alias), Some(&catalog.appimages[index].sha256))?;
    catalog.appimages[index].alias = Some(alias);
    catalog.save(&paths.appimage_catalog_path)
}

fn copy_to_appimage_temp(paths: &AppPaths, source: &Path) -> Result<PreparedAppImage> {
    fs::create_dir_all(&paths.appimages_dir)
        .with_context(|| format!("failed to create {}", paths.appimages_dir.display()))?;

    let mut input =
        File::open(source).with_context(|| format!("failed to open {}", source.display()))?;
    let mut temp = NamedTempFile::new_in(&paths.appimages_dir).with_context(|| {
        format!(
            "failed to create temp file in {}",
            paths.appimages_dir.display()
        )
    })?;
    let size = copy_limited(&mut input, &mut temp, MAX_APPIMAGE_BYTES, ".AppImage file")
        .with_context(|| format!("failed to copy {}", source.display()))?;
    temp.as_file_mut()
        .flush()
        .context("failed to flush AppImage temp file")?;
    let sha256 = sha256_file(temp.path())?;

    Ok(PreparedAppImage { temp, sha256, size })
}

fn store_appimage(
    paths: &AppPaths,
    catalog: &mut AppImageCatalog,
    prepared: PreparedAppImage,
    metadata: AppImageMetadata,
) -> Result<AppImageRecord> {
    let sequence = catalog.next_sequence(&metadata.version);
    let id = appimage_id(&metadata.version, sequence);
    catalog.ensure_id_available(&id)?;

    let stored_file = format!("{id}-{}.AppImage", short_hash(&prepared.sha256));
    let stored_path = paths.appimages_dir.join(&stored_file);
    let sha256 = prepared.sha256.clone();
    let size = prepared.size;
    prepared
        .temp
        .persist_noclobber(&stored_path)
        .map(|_| ())
        .map_err(|error| {
            anyhow!(
                "failed to store AppImage at {}: {}",
                stored_path.display(),
                error.error
            )
        })?;
    make_executable(&stored_path)?;

    let record = AppImageRecord {
        id,
        alias: metadata.alias,
        version: metadata.version,
        sequence,
        timestamp: Utc::now(),
        source: metadata.source,
        original_filename: metadata.original_filename,
        sha256,
        size,
        stored_file,
    };
    catalog.appimages.push(record.clone());
    Ok(record)
}

fn activate_appimage(paths: &AppPaths, appimage: &AppImageRecord) -> Result<()> {
    let stored_path = paths.appimages_dir.join(&appimage.stored_file);
    crate::util::ensure_file_exists(&stored_path)?;
    make_executable(&stored_path)?;

    fs::create_dir_all(&paths.active_dir)
        .with_context(|| format!("failed to create {}", paths.active_dir.display()))?;
    replace_symlink(&stored_path, &paths.active_appimage_path())?;
    register_obsidian_command(paths)
}

fn register_obsidian_command(paths: &AppPaths) -> Result<()> {
    fs::create_dir_all(&paths.bin_dir)
        .with_context(|| format!("failed to create {}", paths.bin_dir.display()))?;
    let command_path = paths.obsidian_command_path();
    let active_path = paths.active_appimage_path();

    if command_path.exists() || fs::symlink_metadata(&command_path).is_ok() {
        ensure_managed_command(&command_path, &active_path)?;
        remove_file_if_exists(command_path.clone())?;
    }

    match symlink(&active_path, &command_path) {
        Ok(()) => Ok(()),
        Err(_) => write_command_wrapper(&command_path, &active_path),
    }
}

fn replace_symlink(target: &Path, link: &Path) -> Result<()> {
    if link.exists() || fs::symlink_metadata(link).is_ok() {
        remove_file_if_exists(link.to_path_buf())?;
    }
    symlink(target, link).with_context(|| {
        format!(
            "failed to create symlink {} -> {}",
            link.display(),
            target.display()
        )
    })
}

fn ensure_managed_command(command_path: &Path, active_path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(command_path)
        .with_context(|| format!("failed to inspect {}", command_path.display()))?;
    if metadata.file_type().is_symlink() {
        let target = fs::read_link(command_path)
            .with_context(|| format!("failed to read symlink {}", command_path.display()))?;
        if target == active_path {
            return Ok(());
        }
    } else if metadata.is_file()
        && let Ok(raw) = fs::read_to_string(command_path)
        && raw.contains("# managed by obsvm")
    {
        return Ok(());
    }

    bail!(
        "{} already exists and is not managed by obsvm",
        command_path.display()
    )
}

fn remove_managed_command(paths: &AppPaths) -> Result<()> {
    let command_path = paths.obsidian_command_path();
    if command_path.exists() || fs::symlink_metadata(&command_path).is_ok() {
        ensure_managed_command(&command_path, &paths.active_appimage_path())?;
    }
    remove_file_if_exists(command_path)
}

fn remove_file_if_exists(path: std::path::PathBuf) -> Result<()> {
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("failed to remove {}", path.display())),
    }
}

fn write_command_wrapper(command_path: &Path, active_path: &Path) -> Result<()> {
    let mut temp = NamedTempFile::new_in(
        command_path
            .parent()
            .ok_or_else(|| anyhow!("command path has no parent"))?,
    )?;
    writeln!(temp, "#!/bin/sh")?;
    writeln!(temp, "# managed by obsvm")?;
    writeln!(temp, "exec {:?} \"$@\"", active_path)?;
    temp.as_file_mut()
        .flush()
        .context("failed to flush obsidian command wrapper")?;
    temp.persist(command_path).map(|_| ()).map_err(|error| {
        anyhow!(
            "failed to write obsidian command {}: {}",
            command_path.display(),
            error.error
        )
    })?;
    make_executable(command_path)
}

fn make_executable(path: &Path) -> Result<()> {
    let mut permissions = fs::metadata(path)
        .with_context(|| format!("failed to inspect {}", path.display()))?
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)
        .with_context(|| format!("failed to make {} executable", path.display()))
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

fn use_or_prompt_after_install(
    paths: &AppPaths,
    appimage_id: &str,
    use_after_add: bool,
) -> Result<()> {
    if use_after_add {
        return appimage_use(
            paths,
            AppImageUseArgs {
                selector: appimage_id.to_string(),
            },
        );
    }

    if !is_interactive() {
        return Ok(());
    }

    if prompt_yes_no(&format!(
        "Make installer {appimage_id} the active obsidian command now? [y/N] "
    ))? {
        appimage_use(
            paths,
            AppImageUseArgs {
                selector: appimage_id.to_string(),
            },
        )?;
    }
    Ok(())
}

fn unreferenced_appimage_files(
    paths: &AppPaths,
    referenced_files: &HashSet<String>,
) -> Result<Vec<std::path::PathBuf>> {
    if !paths.appimages_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut unreferenced = Vec::new();
    for entry in fs::read_dir(&paths.appimages_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !referenced_files.contains(name) {
            unreferenced.push(path);
        }
    }
    Ok(unreferenced)
}

fn prompt_yes_no(prompt: &str) -> Result<bool> {
    print!("{prompt}");
    io::stdout().flush().context("failed to flush prompt")?;

    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .context("failed to read prompt answer")?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn alias_label(alias: Option<&str>) -> String {
    alias
        .map(|alias| format!("alias {alias}"))
        .unwrap_or_else(|| "no alias".to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;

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
    fn installs_and_activates_appimage() {
        let (temp, paths) = paths();
        let source = temp.path().join("Obsidian-1.2.3.AppImage");
        write_file(&source, b"appimage");

        appimage_install(
            &paths,
            AppImageInstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("installer".to_string()),
                use_after_add: false,
            },
        )
        .unwrap();
        appimage_use(
            &paths,
            AppImageUseArgs {
                selector: "installer".to_string(),
            },
        )
        .unwrap();

        let catalog = AppImageCatalog::load(&paths.appimage_catalog_path).unwrap();
        assert_eq!(catalog.appimages.len(), 1);
        assert_eq!(catalog.active_id.as_deref(), Some("1.2.3-installer.1"));
        assert!(paths.active_appimage_path().exists());
        assert!(paths.obsidian_command_path().exists());
        let mode = fs::metadata(paths.appimages_dir.join(&catalog.appimages[0].stored_file))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[test]
    fn add_can_activate_appimage_immediately() {
        let (temp, paths) = paths();
        let source = temp.path().join("Obsidian-1.2.3.AppImage");
        write_file(&source, b"appimage");

        appimage_install(
            &paths,
            AppImageInstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("installer".to_string()),
                use_after_add: true,
            },
        )
        .unwrap();

        let catalog = AppImageCatalog::load(&paths.appimage_catalog_path).unwrap();
        assert_eq!(catalog.active_id.as_deref(), Some("1.2.3-installer.1"));
        assert!(paths.obsidian_command_path().exists());
    }

    #[test]
    fn installer_alias_set_and_clear_update_catalog() {
        let (temp, paths) = paths();
        let source = temp.path().join("Obsidian-1.2.3.AppImage");
        write_file(&source, b"appimage");
        appimage_install(
            &paths,
            AppImageInstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: None,
                use_after_add: false,
            },
        )
        .unwrap();

        appimage_alias_set(
            &paths,
            AliasSetArgs {
                selector: "1.2.3-installer.1".to_string(),
                alias: "stable".to_string(),
            },
        )
        .unwrap();
        let catalog = AppImageCatalog::load(&paths.appimage_catalog_path).unwrap();
        assert_eq!(catalog.appimages[0].alias.as_deref(), Some("stable"));

        appimage_alias_clear(
            &paths,
            AliasClearArgs {
                selector: "stable".to_string(),
            },
        )
        .unwrap();
        let catalog = AppImageCatalog::load(&paths.appimage_catalog_path).unwrap();
        assert_eq!(catalog.appimages[0].alias, None);
    }

    #[test]
    fn remove_refuses_active_appimage_without_force() {
        let (temp, paths) = paths();
        let source = temp.path().join("Obsidian-1.2.3.AppImage");
        write_file(&source, b"appimage");
        appimage_install(
            &paths,
            AppImageInstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("installer".to_string()),
                use_after_add: false,
            },
        )
        .unwrap();
        appimage_use(
            &paths,
            AppImageUseArgs {
                selector: "installer".to_string(),
            },
        )
        .unwrap();

        let error = appimage_remove(
            &paths,
            AppImageRemoveArgs {
                selector: "installer".to_string(),
                force: false,
                keep_file: false,
            },
        )
        .unwrap_err();

        assert!(error.to_string().contains("pass --force"));
    }

    #[test]
    fn remove_does_not_delete_unmanaged_obsidian_command() {
        let (temp, paths) = paths();
        let source = temp.path().join("Obsidian-1.2.3.AppImage");
        write_file(&source, b"appimage");
        appimage_install(
            &paths,
            AppImageInstallArgs {
                source: source.display().to_string(),
                version: None,
                alias: Some("installer".to_string()),
                use_after_add: false,
            },
        )
        .unwrap();
        appimage_use(
            &paths,
            AppImageUseArgs {
                selector: "installer".to_string(),
            },
        )
        .unwrap();

        fs::remove_file(paths.obsidian_command_path()).unwrap();
        fs::write(
            paths.obsidian_command_path(),
            b"#!/bin/sh\nexec obsidian \"$@\"\n",
        )
        .unwrap();

        let error = appimage_remove(
            &paths,
            AppImageRemoveArgs {
                selector: "installer".to_string(),
                force: true,
                keep_file: false,
            },
        )
        .unwrap_err();

        assert!(error.to_string().contains("not managed by obsvm"));
        assert!(paths.obsidian_command_path().exists());
    }
}
