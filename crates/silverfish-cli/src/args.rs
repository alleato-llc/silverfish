//! The command-line grammar.
//!
//! Parsing only. Nothing here reads a file or decides what is valid; a
//! parsed command goes to `commands` for that.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "silverfish",
    version,
    about = "Show and edit the metadata in JPEG, PNG, WebP and TIFF images.",
    after_help = "Examples:\n  silverfish show photo.jpg            # what the file is made of\n  silverfish show photo.jpg --json     # the same, as JSON"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Show what an image file holds.
    Show(ShowArgs),
}

#[derive(Args)]
pub struct ShowArgs {
    /// The image: JPEG, PNG, WebP or TIFF.
    pub file: PathBuf,
    /// Print the result as JSON.
    #[arg(long)]
    pub json: bool,
}
