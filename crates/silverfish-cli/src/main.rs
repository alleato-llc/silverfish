//! `silverfish`: parse, route, and turn any failure into one line on stderr.
//!
//! Results go to stdout and everything else to stderr. Exit status: 0 on
//! success, 1 on any failure (the line starts `silverfish: `), 2 for a
//! command-line usage error (clap's own).

mod args;
mod commands;

use std::process::ExitCode;

use clap::Parser;

use args::{Cli, Command};

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Show(args) => commands::show::run(args),
        Command::Get(args) => commands::get::run(args),
        Command::Set(args) => commands::edit::set(args),
        Command::Rm(args) => commands::edit::rm(args),
        Command::Strip(args) => commands::edit::strip(args),
        Command::Diff(args) => commands::diff::run(args),
        Command::Restore(args) => commands::edit::restore(args),
        Command::Config(args) => commands::config::run(args),
        Command::Tui(args) => silverfish_tui::run(&args.paths).map_err(|e| e.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("silverfish: {message}");
            ExitCode::FAILURE
        }
    }
}
