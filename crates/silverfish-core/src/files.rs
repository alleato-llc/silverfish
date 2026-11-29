//! The engine at file level: the services every frontend calls.
//!
//! A frontend turns its input into a call here and shows what comes back,
//! through [`report`](crate::report). Nothing above this layer decides what
//! is valid or how a file is read or written, and nothing below it knows a
//! filesystem exists.

use std::path::{Path, PathBuf};

use crate::compare::Change;
use crate::doc::{Entry, MetadataDoc};
use crate::edit::{parse_assignment, parse_removal, Op, Preset, TagRef};
use crate::error::{Error, Result};
use crate::storage::{Disk, Sink, Source};

/// Read `path` from the filesystem and return its metadata document.
pub fn show_file(path: &Path) -> Result<MetadataDoc> {
    show_with(&Disk, path)
}

/// Read `path` through `source` and return its metadata document.
pub fn show_with(source: &dyn Source, path: &Path) -> Result<MetadataDoc> {
    let bytes = source.read(path).map_err(|e| with_path(e, path))?;
    crate::read(&bytes).map_err(|e: Error| match e {
        // Say which file, since a command may be given several.
        Error::Unsupported(why) => Error::Unsupported(format!("{}: {why}", path.display())),
        Error::Malformed(why) => Error::Malformed(format!("{}: {why}", path.display())),
        other => other,
    })
}

fn with_path(e: std::io::Error, path: &Path) -> Error {
    Error::Io(std::io::Error::new(
        e.kind(),
        format!("{}: {e}", path.display()),
    ))
}

/// One change a person asks for, as they wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditSpec {
    /// `TAG=VALUE`.
    Set(String),
    /// A tag to remove.
    Remove(String),
    /// A group to strip.
    Strip(Preset),
}

/// An edit to run, as a frontend collected it.
#[derive(Clone, Debug)]
pub struct EditRequest {
    /// The file to edit.
    pub path: PathBuf,
    /// What to change, in order.
    pub specs: Vec<EditSpec>,
    /// Write the result here instead of over the file.
    pub out: Option<PathBuf>,
    /// Work out and report the changes, and write nothing.
    pub dry_run: bool,
    /// Keep the original as `<name>.bak` the first time the file is saved:
    /// the `backup` setting, or a flag that overrides it for one run.
    pub backup: bool,
    /// With `out`: replace a file already there.
    pub force: bool,
}

/// What an edit did.
#[derive(Clone, Debug)]
pub struct EditReport {
    /// What changed, tag by tag.
    pub changes: Vec<Change>,
    /// Things worth knowing that are not changes.
    pub notes: Vec<String>,
    /// Where the result went.
    pub saved: Saved,
}

/// Where an edit's result went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    /// Nowhere: a dry run.
    DryRun,
    /// Nowhere: the edit changed nothing, so the file was left alone.
    Unchanged,
    /// To a new file; the original is untouched.
    Copy(PathBuf),
    /// Over the original.
    InPlace(Backup),
}

/// What happened to the original when the file was saved over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Backup {
    /// It was kept as this `.bak` file: the first save.
    Made(PathBuf),
    /// This `.bak` already held the original from before the first save,
    /// and was left as it is.
    Kept(PathBuf),
    /// Backups are off: there is no copy of the original.
    Off,
}

/// Where `path`'s backup lives: the same name with `.bak` added.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

/// Run an edit on the filesystem.
pub fn edit_file(req: &EditRequest) -> Result<EditReport> {
    edit_with(&Disk, &Disk, req)
}

/// Run an edit, reading through `source` and writing through `sink`.
///
/// The edit is made and verified in memory ([`crate::edit`]); only then is
/// anything written. Saved over the file, the original is kept as
/// `<name>.bak` the first time, when `backup` is on; a `.bak` that is
/// already there holds the file from before the first save, and is never
/// replaced. A dry run, or an edit that changes nothing, writes nothing.
pub fn edit_with(source: &dyn Source, sink: &dyn Sink, req: &EditRequest) -> Result<EditReport> {
    if let Some(out) = &req.out {
        if sink.same(&req.path, out) {
            return Err(Error::InvalidEdit(
                "the output is the file itself; leave the output out to edit it in place".into(),
            ));
        }
        if sink.exists(out) && !req.force && !req.dry_run {
            return Err(Error::Exists(out.clone()));
        }
    }
    let edited = prepare(source, &req.path, &req.specs)?;

    let saved = if req.dry_run {
        Saved::DryRun
    } else if edited.changes.is_empty() {
        Saved::Unchanged
    } else if let Some(out) = &req.out {
        sink.write(out, &edited.bytes)
            .map_err(|e| with_path(e, out))?;
        Saved::Copy(out.clone())
    } else {
        let backup = if !req.backup {
            Backup::Off
        } else {
            let bak = backup_path(&req.path);
            if sink.exists(&bak) {
                Backup::Kept(bak)
            } else {
                sink.keep_backup(&req.path, &bak)
                    .map_err(|e| with_path(e, &bak))?;
                Backup::Made(bak)
            }
        };
        sink.write(&req.path, &edited.bytes)
            .map_err(|e| with_path(e, &req.path))?;
        Saved::InPlace(backup)
    };
    Ok(EditReport {
        changes: edited.changes,
        notes: edited.notes,
        saved,
    })
}

/// `specs` made on the file at `path`, in memory and verified, with
/// failures named after the file.
fn prepare(source: &dyn Source, path: &Path, specs: &[EditSpec]) -> Result<crate::Edited> {
    let bytes = source.read(path).map_err(|e| with_path(e, path))?;
    let named = |e: Error| match e {
        Error::Unsupported(why) => Error::Unsupported(format!("{}: {why}", path.display())),
        Error::Malformed(why) => Error::Malformed(format!("{}: {why}", path.display())),
        Error::InvalidEdit(why) => Error::InvalidEdit(format!("{}: {why}", path.display())),
        other => other,
    };
    let doc = crate::read(&bytes).map_err(named)?;
    let ops = specs
        .iter()
        .map(|spec| match spec {
            EditSpec::Set(text) => parse_assignment(&doc, text),
            EditSpec::Remove(text) => parse_removal(&doc, text),
            EditSpec::Strip(preset) => Ok(Op::Strip(*preset)),
        })
        .collect::<Result<Vec<Op>>>()
        .map_err(named)?;
    crate::edit(&bytes, &ops).map_err(named)
}

/// What a file would hold after `specs`: the edit made and verified in
/// memory, nothing written. A frontend shows this while edits are
/// pending, before the user saves.
#[derive(Clone, Debug)]
pub struct Preview {
    /// The document the edited file would read as.
    pub doc: MetadataDoc,
    /// What would change.
    pub changes: Vec<Change>,
    /// Things worth knowing about the edit.
    pub notes: Vec<String>,
}

/// [`Preview`] of `specs` on the file at `path`.
pub fn preview_with(source: &dyn Source, path: &Path, specs: &[EditSpec]) -> Result<Preview> {
    let edited = prepare(source, path, specs)?;
    Ok(Preview {
        doc: crate::read(&edited.bytes)?,
        changes: edited.changes,
        notes: edited.notes,
    })
}

/// A preview of the image at `path`, decoded with a deadline (see
/// [`crate::preview`]).
pub fn picture_with(source: &dyn Source, path: &Path) -> Result<crate::preview::Picture> {
    let bytes = source.read(path).map_err(|e| with_path(e, path))?;
    crate::preview::picture(&bytes, Some(crate::preview::DEADLINE))
}

/// Whether `path` has a backup that `restore` would put back.
pub fn has_backup_with(sink: &dyn Sink, path: &Path) -> bool {
    sink.exists(&backup_path(path))
}

/// Put `path`'s backup back over it, undoing every save since the first.
/// Returns the backup's path, which is gone afterwards.
pub fn restore_with(sink: &dyn Sink, path: &Path) -> Result<PathBuf> {
    let bak = backup_path(path);
    if !sink.exists(&bak) {
        return Err(Error::InvalidEdit(format!(
            "{} has no backup to restore ({} does not exist)",
            path.display(),
            bak.display()
        )));
    }
    sink.rename(&bak, path).map_err(|e| with_path(e, path))?;
    Ok(bak)
}

/// [`restore_with`] on the filesystem.
pub fn restore_file(path: &Path) -> Result<PathBuf> {
    restore_with(&Disk, path)
}

/// One tag of `path`, named as a person names it, and its label:
/// `Exif:DateTimeOriginal`, or a maker's value such as `Canon:LensModel`.
pub fn get_with(source: &dyn Source, path: &Path, tag: &str) -> Result<(String, Entry)> {
    let missing = |label: &str| Error::InvalidEdit(format!("{}: has no {label}", path.display()));
    // A maker's values are found by name in that maker's sections.
    if let Some((maker, name)) = tag.split_once(':') {
        if let Some(reader) = crate::makernote::MAKERS
            .iter()
            .find(|m| m.maker().eq_ignore_ascii_case(maker.trim()))
        {
            let doc = show_with(source, path)?;
            let label = format!("{}:{}", reader.maker(), name.trim());
            return doc
                .sections
                .iter()
                .filter(|s| {
                    s.ifd == crate::tiff::IfdKind::MakerNote && s.name.starts_with(reader.maker())
                })
                .flat_map(|s| &s.entries)
                .find(|e| e.name.eq_ignore_ascii_case(name.trim()))
                .cloned()
                .map(|e| (format!("{}:{}", reader.maker(), e.name), e))
                .ok_or_else(|| missing(&label));
        }
    }
    // XMP is found by section and path: `XMP-dc:title`.
    if let Some((section, name)) = tag
        .split_once(':')
        .filter(|(s, _)| s.trim().to_ascii_lowercase().starts_with("xmp"))
    {
        let doc = show_with(source, path)?;
        let (section, name) = (section.trim(), name.trim());
        return doc
            .sections
            .iter()
            .filter(|s| s.ifd == crate::tiff::IfdKind::Xmp && s.name.eq_ignore_ascii_case(section))
            .flat_map(|s| s.entries.iter().map(move |e| (s, e)))
            .find(|(_, e)| e.name.eq_ignore_ascii_case(name))
            .map(|(s, e)| (format!("{}:{}", s.name, e.name), e.clone()))
            .ok_or_else(|| missing(&format!("{section}:{name}")));
    }
    let r = TagRef::parse(tag)?;
    let doc = show_with(source, path)?;
    doc.sections
        .iter()
        .filter(|s| s.ifd == r.ifd)
        .flat_map(|s| &s.entries)
        .find(|e| e.tag == r.tag)
        .cloned()
        .map(|e| (r.label(), e))
        .ok_or_else(|| missing(&r.label()))
}

/// [`get_with`] on the filesystem.
pub fn get_file(path: &Path, tag: &str) -> Result<(String, Entry)> {
    get_with(&Disk, path, tag)
}

/// What differs between the metadata of `a` and `b`.
pub fn diff_with(source: &dyn Source, a: &Path, b: &Path) -> Result<Vec<Change>> {
    Ok(crate::diff(&show_with(source, a)?, &show_with(source, b)?))
}

/// [`diff_with`] on the filesystem.
pub fn diff_files(a: &Path, b: &Path) -> Result<Vec<Change>> {
    diff_with(&Disk, a, b)
}
