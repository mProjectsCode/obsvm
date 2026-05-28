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

use crate::cli::{AliasCommand, AppImageCommand, Cli, Command, TargetCommand};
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
        Command::Install(args) => import::install(&paths, args),
        Command::List => commands::list(&paths),
        Command::Check => commands::check(&paths),
        Command::Prune(args) => commands::prune(&paths, args),
        Command::Remove(args) => commands::remove(&paths, args),
        Command::Switch(args) => switching::switch(&paths, args),
        Command::Current(args) => commands::current(&paths, args),
        Command::Targets { command } => match command {
            TargetCommand::List => commands::targets_list(&paths),
            TargetCommand::Add(args) => commands::targets_add(&paths, args),
            TargetCommand::Remove(args) => commands::targets_remove(&paths, args),
        },
        Command::Alias { command } => match command {
            AliasCommand::List => commands::alias_list(&paths),
            AliasCommand::Set(args) => commands::alias_set(&paths, args),
            AliasCommand::Clear(args) => commands::alias_clear(&paths, args),
        },
        Command::Appimage { command } => match command {
            AppImageCommand::Install(args) => commands::appimage_install(&paths, args),
            AppImageCommand::List => commands::appimage_list(&paths),
            AppImageCommand::Use(args) => commands::appimage_use(&paths, args),
            AppImageCommand::Current => commands::appimage_current(&paths),
            AppImageCommand::Info(args) => commands::appimage_info(&paths, args),
            AppImageCommand::Remove(args) => commands::appimage_remove(&paths, args),
            AppImageCommand::Prune(args) => commands::appimage_prune(&paths, args),
        },
        Command::Info(args) => commands::info(&paths, args),
    }
}
