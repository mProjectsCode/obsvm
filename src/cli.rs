use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(version, about = "Manage downloaded Obsidian app.asar builds")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Download or import a build into the catalog.
    Install(InstallArgs),
    /// Show all cataloged builds.
    List,
    /// Check catalog and stored build files for inconsistencies.
    Check,
    /// Delete stored build files that are not referenced by the catalog.
    Prune(PruneArgs),
    /// Remove a cataloged build and its stored file.
    Remove(RemoveArgs),
    /// Copy a cataloged build into one or more Obsidian install locations.
    Switch(SwitchArgs),
    /// Show the catalog entry currently installed at a target path.
    Current(CurrentArgs),
    /// Manage named Obsidian install locations.
    Targets {
        #[command(subcommand)]
        command: TargetCommand,
    },
    /// Manage build aliases.
    Alias {
        #[command(subcommand)]
        command: AliasCommand,
    },
    /// Manage Obsidian AppImage installer versions.
    Appimage {
        #[command(subcommand)]
        command: AppImageCommand,
    },
    /// Show metadata for one build.
    Info(InfoArgs),
}

#[derive(Debug, Args)]
pub(crate) struct InstallArgs {
    /// Local .asar/.asar.gz path, direct URL, Obsidian release tag, or Obsidian release URL.
    pub(crate) source: String,
    /// Override the version inferred from the source filename.
    #[arg(long)]
    pub(crate) version: Option<String>,
    /// Optional human-readable lookup alias.
    #[arg(long)]
    pub(crate) alias: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct PruneArgs {
    /// Show what would be deleted without deleting files.
    #[arg(long)]
    pub(crate) dry_run: bool,
}

#[derive(Debug, Args)]
pub(crate) struct SwitchArgs {
    /// Build ID or alias.
    pub(crate) selector: String,
    /// Named target to update.
    #[arg(long)]
    pub(crate) target: Option<String>,
    /// Update every configured target.
    #[arg(long)]
    pub(crate) all_targets: bool,
}

#[derive(Debug, Args)]
pub(crate) struct RemoveArgs {
    /// Build ID or alias.
    pub(crate) selector: String,
    /// Remove the catalog entry even if the build is active at a target.
    #[arg(long)]
    pub(crate) force: bool,
    /// Leave the stored .asar file on disk.
    #[arg(long)]
    pub(crate) keep_file: bool,
}

#[derive(Debug, Args)]
pub(crate) struct CurrentArgs {
    /// Named target to inspect. If omitted, every target is shown.
    #[arg(long)]
    pub(crate) target: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct InfoArgs {
    /// Build ID or alias.
    pub(crate) selector: String,
}

#[derive(Debug, Subcommand)]
pub(crate) enum TargetCommand {
    /// Show configured install locations.
    List,
    /// Add or replace a named install location.
    Add(TargetAddArgs),
    /// Remove a named install location.
    Remove(TargetRemoveArgs),
}

#[derive(Debug, Subcommand)]
pub(crate) enum AliasCommand {
    /// Show cataloged build aliases.
    List,
    /// Add or replace a build alias.
    Set(AliasSetArgs),
    /// Remove a build alias.
    Clear(AliasClearArgs),
}

#[derive(Debug, Args)]
pub(crate) struct AliasSetArgs {
    /// Build ID or current alias.
    pub(crate) selector: String,
    /// New alias.
    pub(crate) alias: String,
}

#[derive(Debug, Args)]
pub(crate) struct AliasClearArgs {
    /// Build ID or alias.
    pub(crate) selector: String,
}

#[derive(Debug, Args)]
pub(crate) struct TargetAddArgs {
    /// Name used by switch/current commands.
    pub(crate) name: String,
    /// Folder containing Obsidian's active obsidian-*.asar file.
    pub(crate) path: PathBuf,
}

#[derive(Debug, Args)]
pub(crate) struct TargetRemoveArgs {
    /// Target name to remove.
    pub(crate) name: String,
}

#[derive(Debug, Subcommand)]
pub(crate) enum AppImageCommand {
    /// Download or import an AppImage into the installer catalog.
    Install(AppImageInstallArgs),
    /// Show all cataloged AppImages.
    List,
    /// Make a cataloged AppImage the active obsidian command.
    Use(AppImageUseArgs),
    /// Show the active AppImage.
    Current,
    /// Show metadata for one AppImage.
    Info(AppImageInfoArgs),
    /// Remove a cataloged AppImage and its stored file.
    Remove(AppImageRemoveArgs),
    /// Delete stored AppImage files that are not referenced by the catalog.
    Prune(AppImagePruneArgs),
}

#[derive(Debug, Args)]
pub(crate) struct AppImageInstallArgs {
    /// Local .AppImage path, direct URL, Obsidian release tag, or Obsidian release URL.
    pub(crate) source: String,
    /// Override the version inferred from the source filename.
    #[arg(long)]
    pub(crate) version: Option<String>,
    /// Optional human-readable lookup alias.
    #[arg(long)]
    pub(crate) alias: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct AppImageUseArgs {
    /// AppImage ID or alias.
    pub(crate) selector: String,
}

#[derive(Debug, Args)]
pub(crate) struct AppImageInfoArgs {
    /// AppImage ID or alias.
    pub(crate) selector: String,
}

#[derive(Debug, Args)]
pub(crate) struct AppImageRemoveArgs {
    /// AppImage ID or alias.
    pub(crate) selector: String,
    /// Remove the catalog entry even if the AppImage is active.
    #[arg(long)]
    pub(crate) force: bool,
    /// Leave the stored .AppImage file on disk.
    #[arg(long)]
    pub(crate) keep_file: bool,
}

#[derive(Debug, Args)]
pub(crate) struct AppImagePruneArgs {
    /// Show what would be deleted without deleting files.
    #[arg(long)]
    pub(crate) dry_run: bool,
}
