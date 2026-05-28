mod catalog;
mod cli;
mod commands;
mod config;
mod import;
mod paths;
mod switching;
mod util;

use anyhow::Result;
use clap::Parser;

use crate::cli::{AliasCommand, BuildCommand, Cli, Command, InstallerCommand, TargetCommand};
use crate::paths::AppPaths;

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let paths = AppPaths::discover()?;

    match cli.command {
        Command::Build { command } => run_build_command(&paths, command),
        Command::Installer { command } => run_installer_command(&paths, command),
        Command::Target { command } => run_target_command(&paths, command),
        Command::Status => commands::status(&paths),
        Command::Doctor => commands::check(&paths),
    }
}

fn run_build_command(paths: &AppPaths, command: BuildCommand) -> Result<()> {
    match command {
        BuildCommand::Add(args) => import::install(paths, args),
        BuildCommand::List => commands::list(paths),
        BuildCommand::Use(args) => switching::switch(paths, args),
        BuildCommand::Info(args) => commands::info(paths, args),
        BuildCommand::Delete(args) => commands::remove(paths, args),
        BuildCommand::Prune(args) => commands::prune(paths, args),
        BuildCommand::Alias { command } => run_build_alias_command(paths, command),
    }
}

fn run_build_alias_command(paths: &AppPaths, command: AliasCommand) -> Result<()> {
    match command {
        AliasCommand::List => commands::alias_list(paths),
        AliasCommand::Set(args) => commands::alias_set(paths, args),
        AliasCommand::Remove(args) => commands::alias_clear(paths, args),
    }
}

fn run_installer_command(paths: &AppPaths, command: InstallerCommand) -> Result<()> {
    match command {
        InstallerCommand::Add(args) => commands::appimage_install(paths, args),
        InstallerCommand::List => commands::appimage_list(paths),
        InstallerCommand::Use(args) => commands::appimage_use(paths, args),
        InstallerCommand::Current => commands::appimage_current(paths),
        InstallerCommand::Info(args) => commands::appimage_info(paths, args),
        InstallerCommand::Delete(args) => commands::appimage_remove(paths, args),
        InstallerCommand::Prune(args) => commands::appimage_prune(paths, args),
        InstallerCommand::Alias { command } => run_installer_alias_command(paths, command),
    }
}

fn run_installer_alias_command(paths: &AppPaths, command: AliasCommand) -> Result<()> {
    match command {
        AliasCommand::List => commands::appimage_alias_list(paths),
        AliasCommand::Set(args) => commands::appimage_alias_set(paths, args),
        AliasCommand::Remove(args) => commands::appimage_alias_clear(paths, args),
    }
}

fn run_target_command(paths: &AppPaths, command: TargetCommand) -> Result<()> {
    match command {
        TargetCommand::List => commands::targets_list(paths),
        TargetCommand::Add(args) => commands::targets_add(paths, args),
        TargetCommand::Current(args) => commands::target_current(paths, args),
        TargetCommand::Remove(args) => commands::targets_remove(paths, args),
    }
}
