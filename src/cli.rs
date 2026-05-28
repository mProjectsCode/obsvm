use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(version, about = "Manage Obsidian builds and installers")]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Manage Obsidian app.asar builds.
    Build {
        #[command(subcommand)]
        command: BuildCommand,
    },
    /// Manage Obsidian installers.
    Installer {
        #[command(subcommand)]
        command: InstallerCommand,
    },
    /// Manage named Obsidian install locations.
    Target {
        #[command(subcommand)]
        command: TargetCommand,
    },
    /// Show active installer and target build state.
    Status,
    /// Check catalog and stored files for inconsistencies.
    Doctor,
}

#[derive(Debug, Subcommand)]
pub(crate) enum BuildCommand {
    /// Download or import a build into the catalog.
    Add(InstallArgs),
    /// Show all cataloged builds.
    List,
    /// Make a cataloged build active at one or more targets.
    Use(SwitchArgs),
    /// Show metadata for one build.
    Info(InfoArgs),
    /// Delete a cataloged build and its stored file.
    Delete(RemoveArgs),
    /// Delete stored build files that are not referenced by the catalog.
    Prune(PruneArgs),
    /// Manage build aliases.
    Alias {
        #[command(subcommand)]
        command: AliasCommand,
    },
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
    /// Make the build active after adding it.
    #[arg(long = "use")]
    pub(crate) use_after_add: bool,
    /// Named target to update with --use.
    #[arg(long)]
    pub(crate) target: Option<String>,
    /// Update every configured target with --use.
    #[arg(long = "all")]
    pub(crate) all_targets: bool,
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
    #[arg(long = "all")]
    pub(crate) all_targets: bool,
}

#[derive(Debug, Args)]
pub(crate) struct RemoveArgs {
    /// Build ID or alias.
    pub(crate) selector: String,
    /// Delete the catalog entry even if the build is active at a target.
    #[arg(long)]
    pub(crate) force: bool,
    /// Leave the stored catalog .asar file on disk.
    #[arg(long = "keep-store")]
    pub(crate) keep_file: bool,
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
    /// Show the cataloged build currently installed at one or all targets.
    Current(TargetCurrentArgs),
    /// Remove a named install location.
    Remove(TargetRemoveArgs),
}

#[derive(Debug, Subcommand)]
pub(crate) enum AliasCommand {
    /// Show configured aliases.
    List,
    /// Add or replace an alias.
    Set(AliasSetArgs),
    /// Remove an alias.
    Remove(AliasClearArgs),
}

#[derive(Debug, Args)]
pub(crate) struct AliasSetArgs {
    /// Catalog ID or current alias.
    pub(crate) selector: String,
    /// New alias.
    pub(crate) alias: String,
}

#[derive(Debug, Args)]
pub(crate) struct AliasClearArgs {
    /// Catalog ID or alias.
    pub(crate) selector: String,
}

#[derive(Debug, Args)]
pub(crate) struct TargetAddArgs {
    /// Name used by build use and target current commands.
    pub(crate) name: String,
    /// Folder containing Obsidian's active obsidian-*.asar file.
    pub(crate) path: PathBuf,
}

#[derive(Debug, Args)]
pub(crate) struct TargetRemoveArgs {
    /// Target name to remove.
    pub(crate) name: String,
}

#[derive(Debug, Args)]
pub(crate) struct TargetCurrentArgs {
    /// Target name to inspect. If omitted, every target is shown.
    pub(crate) name: Option<String>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum InstallerCommand {
    /// Download or import an installer into the catalog.
    Add(AppImageInstallArgs),
    /// Show all cataloged installers.
    List,
    /// Make a cataloged installer the active obsidian command.
    Use(AppImageUseArgs),
    /// Show the active installer.
    Current,
    /// Show metadata for one installer.
    Info(AppImageInfoArgs),
    /// Delete a cataloged installer and its stored file.
    Delete(AppImageRemoveArgs),
    /// Delete stored installer files that are not referenced by the catalog.
    Prune(AppImagePruneArgs),
    /// Manage installer aliases.
    Alias {
        #[command(subcommand)]
        command: AliasCommand,
    },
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
    /// Make the installer active after adding it.
    #[arg(long = "use")]
    pub(crate) use_after_add: bool,
}

#[derive(Debug, Args)]
pub(crate) struct AppImageUseArgs {
    /// Installer ID or alias.
    pub(crate) selector: String,
}

#[derive(Debug, Args)]
pub(crate) struct AppImageInfoArgs {
    /// Installer ID or alias.
    pub(crate) selector: String,
}

#[derive(Debug, Args)]
pub(crate) struct AppImageRemoveArgs {
    /// Installer ID or alias.
    pub(crate) selector: String,
    /// Delete the catalog entry even if the installer is active.
    #[arg(long)]
    pub(crate) force: bool,
    /// Leave the stored catalog installer file on disk.
    #[arg(long = "keep-store")]
    pub(crate) keep_file: bool,
}

#[derive(Debug, Args)]
pub(crate) struct AppImagePruneArgs {
    /// Show what would be deleted without deleting files.
    #[arg(long)]
    pub(crate) dry_run: bool,
}
