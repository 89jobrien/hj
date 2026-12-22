//! CLI composition root for `hj`.

mod cli;
mod handoff;
mod handup;
mod install;

use std::process;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Commands};
use hjlib::ReconcileMode;

/// Runs the CLI, prints a contextual error, and exits nonzero on failure.
pub fn main_entry() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        process::exit(1);
    }
}

/// Parses arguments and dispatches the selected command.
pub fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Detect(args) => handoff::detect(args),
        Commands::Handoff(args) => handoff::close(args),
        Commands::Handon(args) => handoff::handon(args),
        Commands::Handover(args) => handoff::handover(args),
        Commands::HandoffDb(args) => handoff::handoff_db(args),
        Commands::Handup(args) => handup::handup(args),
        Commands::Install(args) => install::install(args),
        Commands::Update(args) | Commands::UpdateAll(args) => install::update(args),
        Commands::Refresh(args) => handoff::refresh(args),
        Commands::Reconcile(args) => handoff::reconcile(args, ReconcileMode::Sync),
        Commands::Audit(args) => handoff::reconcile(args, ReconcileMode::Audit),
        Commands::Close(args) => handoff::close(args),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use clap::Parser;

    use crate::cli::{Cli, Commands, InstallArgs, TargetArgs, UpdateArgs};

    #[test]
    fn s6_2_install_command_uses_default_root() {
        let cli = Cli::parse_from([OsStr::new("hj"), OsStr::new("install")]);
        match cli.command {
            Commands::Install(InstallArgs { root }) => assert_eq!(root, "~/.local"),
            other => panic!("expected install command, got {other:?}"),
        }
    }

    #[test]
    fn s6_2_update_command_uses_default_root() {
        let cli = Cli::parse_from([OsStr::new("hj"), OsStr::new("update")]);
        match cli.command {
            Commands::Update(UpdateArgs { root }) => assert_eq!(root, "~/.local"),
            other => panic!("expected update command, got {other:?}"),
        }
    }

    #[test]
    fn s6_2_update_all_command_parses_separately() {
        let cli = Cli::parse_from([OsStr::new("hj"), OsStr::new("update-all")]);
        match cli.command {
            Commands::UpdateAll(UpdateArgs { root }) => assert_eq!(root, "~/.local"),
            other => panic!("expected update-all command, got {other:?}"),
        }
    }

    #[test]
    fn s6_2_handon_command_parses_target_args() {
        let cli = Cli::parse_from([
            OsStr::new("hj"),
            OsStr::new("handon"),
            OsStr::new("--project"),
            OsStr::new("hj"),
        ]);
        match cli.command {
            Commands::Handon(TargetArgs { project, .. }) => {
                assert_eq!(project.as_deref(), Some("hj"))
            }
            other => panic!("expected handon command, got {other:?}"),
        }
    }
}
