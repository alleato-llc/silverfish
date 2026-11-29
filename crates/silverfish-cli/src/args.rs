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
    after_help = "Examples:\n  silverfish show photo.jpg                          # everything the file holds\n  silverfish get photo.jpg Exif:DateTimeOriginal     # one value\n  silverfish set photo.jpg Artist=\"Ana Ruiz\"          # keeps photo.jpg.bak the first time\n  silverfish strip photo.jpg gps --dry-run           # what would go, without writing\n  silverfish restore photo.jpg                       # undo every change since the first save\n  silverfish config backup off                       # stop keeping .bak files"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Show what an image file holds.
    Show(ShowArgs),
    /// Print one tag's value.
    Get(GetArgs),
    /// Set tags: TAG=VALUE, as in Exif:DateTimeOriginal="2026:11:29 10:15:00".
    Set(SetArgs),
    /// Remove tags.
    Rm(RmArgs),
    /// Remove a group of metadata: gps, serials, or all.
    Strip(StripArgs),
    /// Show how two files' metadata differ.
    Diff(DiffArgs),
    /// Put a file's .bak back, undoing every change since the first save.
    Restore(RestoreArgs),
    /// Show or change the settings: `config backup on|off`.
    Config(ConfigArgs),
    /// Browse and edit files in the terminal.
    Tui(TuiArgs),
}

#[derive(Args)]
pub struct TuiArgs {
    /// Images, or folders of them; the current folder when none is given.
    pub paths: Vec<PathBuf>,
}

#[derive(Args)]
pub struct GetArgs {
    /// The image.
    pub file: PathBuf,
    /// The tag: Exif:DateTimeOriginal, GPS:GPSLatitude, IPTC:Keywords,
    /// XMP-dc:title, Canon:LensModel, or a bare name such as Artist when
    /// only one section has it.
    pub tag: String,
    /// Print the tag as JSON, value typed.
    #[arg(long)]
    pub json: bool,
}

/// What every editing command takes.
#[derive(Args)]
pub struct SaveArgs {
    /// Show what would change, and write nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Write the result here instead of over the file.
    #[arg(short, long, value_name = "PATH")]
    pub out: Option<PathBuf>,
    /// With --out: replace a file already there.
    #[arg(long)]
    pub force: bool,
    /// Keep a .bak of the original this time, whatever the setting says.
    #[arg(long, conflicts_with = "no_backup")]
    pub backup: bool,
    /// Keep no .bak this time, whatever the setting says.
    #[arg(long)]
    pub no_backup: bool,
}

#[derive(Args)]
pub struct SetArgs {
    /// The image: JPEG, PNG, WebP or TIFF.
    pub file: PathBuf,
    /// TAG=VALUE, one or more: EXIF tags, IPTC datasets in a JPEG or TIFF
    /// (IPTC:Keywords="one, two" for a list, IPTC:DateCreated=2026:11:29),
    /// or XMP properties by group and path (XMP-dc:title=Evening,
    /// XMP-dc:subject="lake, boats", XMP-iptcCore:CreatorContactInfo/CiAdrCity=Basel).
    #[arg(required = true, value_name = "TAG=VALUE")]
    pub assignments: Vec<String>,
    #[command(flatten)]
    pub save: SaveArgs,
}

#[derive(Args)]
pub struct RmArgs {
    /// The image: JPEG, PNG, WebP or TIFF.
    pub file: PathBuf,
    /// Tags to remove, one or more.
    #[arg(required = true, value_name = "TAG")]
    pub tags: Vec<String>,
    #[command(flatten)]
    pub save: SaveArgs,
}

#[derive(Args)]
pub struct StripArgs {
    /// The image: JPEG, PNG, WebP or TIFF.
    pub file: PathBuf,
    /// gps: where the photo was taken. serials: CameraOwnerName,
    /// BodySerialNumber, LensSerialNumber (MakerNotes can hold serials too).
    /// all: every metadata segment, MakerNotes, XMP, IPTC, comments and
    /// unknown segments (a katydid note among them) included; the image may
    /// then show unrotated.
    #[arg(value_parser = parse_preset, value_name = "gps|serials|all")]
    pub preset: silverfish_core::Preset,
    #[command(flatten)]
    pub save: SaveArgs,
}

#[derive(Args)]
pub struct DiffArgs {
    /// The first image.
    pub a: PathBuf,
    /// The second image.
    pub b: PathBuf,
    /// Print the differences as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct RestoreArgs {
    /// The image whose .bak to put back.
    pub file: PathBuf,
}

#[derive(Args)]
pub struct ConfigArgs {
    /// The setting to change (`backup`); with nothing, show them all.
    pub name: Option<String>,
    /// Its new value: on or off.
    #[arg(requires = "name")]
    pub value: Option<String>,
}

fn parse_preset(s: &str) -> Result<silverfish_core::Preset, String> {
    silverfish_core::Preset::parse(s).ok_or_else(|| "expected gps, serials or all".to_string())
}

#[derive(Args)]
pub struct ShowArgs {
    /// The image: JPEG, PNG, WebP or TIFF.
    pub file: PathBuf,
    /// Print the result as JSON.
    #[arg(long)]
    pub json: bool,
}
