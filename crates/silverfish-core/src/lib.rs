//! silverfish: read, and as the build order goes on edit, the metadata in
//! JPEG, PNG, WebP and TIFF files.
//!
//! The engine is [`read`]: bytes in, a [`MetadataDoc`] out, listing the
//! file's container and the EXIF it carries, IFD by IFD, each value typed
//! and remembering where it came from. [`write_unchanged`] is the first half
//! of saving: the file rebuilt from what was parsed, which must be the file.
//!
//! Above the engine, [`files`] is the layer every frontend calls, reading
//! through [`storage::Source`] so it runs against [`storage::Memory`] in
//! tests, and [`report`] holds the sentences every frontend shows.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod compare;
pub mod container;
pub mod doc;
pub mod edit;
pub mod error;
mod exif;
pub mod files;
pub mod format;
pub mod makernote;
pub mod report;
pub mod settings;
pub mod storage;
pub mod tags;
pub mod tiff;
pub mod value;
mod writer;

pub use compare::{diff, Change};
pub use container::ContainerItem;
pub use doc::{Entry, MetadataDoc, Section};
pub use edit::{Op, Preset, TagRef};
pub use error::{Error, Result};
pub use format::Format;
pub use tiff::IfdKind;
pub use value::Value;

/// Read the metadata document of a file's bytes.
///
/// The bytes are untrusted: anything they claim is checked against what is
/// actually there. A container that does not hold together is an error; an
/// EXIF block that is partly broken is read as far as it can be, with the
/// rest listed in [`MetadataDoc::problems`]. Nothing here panics.
pub fn read(bytes: &[u8]) -> Result<MetadataDoc> {
    let format = Format::sniff(bytes)
        .ok_or_else(|| Error::Unsupported("not a JPEG, PNG, WebP or TIFF file".to_string()))?;
    let parsed = container::parse(format, bytes)?;
    let (sections, mut problems) = match &parsed.exif {
        Some(block) => exif::sections(format, block),
        None => (Vec::new(), Vec::new()),
    };
    let unaccounted = container::unaccounted(format, bytes.len() as u64, &parsed.items);
    if unaccounted > 0 {
        problems.push(format!(
            "{unaccounted} bytes lie outside every segment or chunk; silverfish will not rewrite this file, since they would be lost"
        ));
    }
    Ok(MetadataDoc {
        format,
        file_bytes: bytes.len() as u64,
        container: parsed.items,
        sections,
        problems,
    })
}

/// The file rebuilt from its parsed container with no edits: how saving
/// starts, and what the no-op round trip checks.
///
/// The result is compared with the input, and returned only if it is the
/// same, byte for byte. The container parser skips bytes it cannot place
/// (in a damaged JPEG that can be a whole scan of image data); rebuilding
/// from what it kept would drop them silently, so such a file is refused.
pub fn write_unchanged(bytes: &[u8]) -> Result<Vec<u8>> {
    let format = Format::sniff(bytes)
        .ok_or_else(|| Error::Unsupported("not a JPEG, PNG, WebP or TIFF file".to_string()))?;
    let rebuilt = container::reassemble(format, bytes)?;
    if rebuilt != bytes {
        return Err(Error::Malformed(format!(
            "{format}: rebuilding the file would change it ({} bytes in, {} out), so it is not rewritten",
            bytes.len(),
            rebuilt.len()
        )));
    }
    Ok(rebuilt)
}

/// The result of [`edit`]: the edited file, and what changed in it.
#[derive(Clone, Debug)]
pub struct Edited {
    /// The edited file. The same bytes as the input when nothing changed.
    pub bytes: Vec<u8>,
    /// What changed, tag by tag; empty when nothing did.
    pub changes: Vec<Change>,
    /// Things worth knowing about the edit that are not changes, in words.
    pub notes: Vec<String>,
}

/// Apply `ops` to a file's bytes and return the edited file, verified.
///
/// So far only JPEG files are edited (PNG, WebP and TIFF follow, see
/// `PLAN.md`). The file must read without problems and rebuild byte for byte
/// first. The edit never moves data already in the EXIF block (see the
/// writer), and the result is checked before it is returned: it reads
/// without problems, every other segment is byte-identical, every entry the
/// ops do not name is byte-identical (a MakerNote at the same offset), the
/// thumbnail is unchanged, and every entry they name holds what was asked.
/// A result that fails is never returned.
pub fn edit(bytes: &[u8], ops: &[Op]) -> Result<Edited> {
    if ops.is_empty() {
        return Err(Error::InvalidEdit("nothing to change".into()));
    }
    let before = read(bytes)?;
    if before.format != Format::Jpeg {
        return Err(Error::InvalidEdit(format!(
            "silverfish cannot edit {} files yet, only JPEG; it reads them",
            before.format
        )));
    }
    if let Some(problem) = before.problems.first() {
        return Err(Error::InvalidEdit(format!(
            "this file has problems, so silverfish will not edit it: {problem}"
        )));
    }
    write_unchanged(bytes)?;
    check_ops(&before, ops)?;

    let strip_all = ops.contains(&Op::Strip(Preset::All));
    let exif_ops: Vec<Op> = ops
        .iter()
        .filter(|op| **op != Op::Strip(Preset::All))
        .cloned()
        .collect();
    let existing = container::parse(before.format, bytes)?
        .exif
        .map(|b| b.bytes.to_vec());
    let change = match (exif_ops.is_empty(), strip_all, existing) {
        (true, false, _) => container::ExifChange::Keep,
        (true, true, _) => container::ExifChange::Remove,
        (false, true, _) | (false, false, None) => {
            container::ExifChange::Replace(writer::apply(&writer::empty_block(), &exif_ops)?)
        }
        (false, false, Some(block)) => {
            container::ExifChange::Replace(writer::apply(&block, &exif_ops)?)
        }
    };
    let out = container::jpeg_rebuilt(bytes, change, strip_all)?;
    let after = read(&out)?;
    verify(bytes, &before, &out, &after, ops)?;
    let mut notes = Vec::new();
    let names_camera = ops.iter().any(|op| {
        matches!(
            op,
            Op::Set {
                ifd: IfdKind::Ifd0,
                tag: 0x010F | 0x0110,
                ..
            } | Op::Delete {
                ifd: IfdKind::Ifd0,
                tag: 0x010F | 0x0110
            }
        )
    });
    if names_camera && !strip_all && before.entry("Exif", "MakerNote").is_some() {
        notes.push(
            "The MakerNote is kept byte for byte, but tools decode it by Make and Model: with them changed, some of its values may no longer read.".into(),
        );
    }
    // What strip serials leaves: a maker's MakerNote can hold serials of
    // its own, kept byte for byte with the rest of it.
    if ops.contains(&Op::Strip(Preset::Serials)) {
        let held: Vec<String> = after
            .sections
            .iter()
            .filter(|s| s.ifd == IfdKind::MakerNote)
            .flat_map(|s| s.entries.iter().map(move |e| (s, e)))
            .filter(|(_, e)| {
                makernote::CANON_SERIAL_TAGS.contains(&e.name.as_str())
                    && !e.display.trim().is_empty()
            })
            .map(|(s, e)| format!("{}:{}", s.name, e.name))
            .collect();
        if !held.is_empty() {
            notes.push(format!(
                "The MakerNote still holds {}, which strip serials cannot reach without rewriting it; strip all removes the MakerNote whole.",
                held.join(", ")
            ));
        }
    }
    Ok(Edited {
        changes: diff(&before, &after),
        bytes: out,
        notes,
    })
}

/// Refuse ops that cannot mean what they say: removing a tag the file does
/// not have, touching an IFD pointer.
fn check_ops(doc: &MetadataDoc, ops: &[Op]) -> Result<()> {
    for op in ops {
        let (ifd, tag) = match op {
            Op::Set { ifd, tag, .. } | Op::Delete { ifd, tag } => (*ifd, *tag),
            Op::Strip(_) => continue,
        };
        let r = TagRef { ifd, tag };
        if r.is_pointer() {
            return Err(Error::InvalidEdit(format!(
                "{} is an IFD pointer, which silverfish keeps right itself",
                r.label()
            )));
        }
        if let Op::Delete { .. } = op {
            let has = doc
                .sections
                .iter()
                .any(|s| s.ifd == ifd && s.entries.iter().any(|e| e.tag == tag));
            if !has {
                return Err(Error::InvalidEdit(format!(
                    "{}: the file does not have it",
                    r.label()
                )));
            }
        }
    }
    Ok(())
}

/// What a verified edit must look like; see [`edit`].
fn verify(
    before_bytes: &[u8],
    before: &MetadataDoc,
    after_bytes: &[u8],
    after: &MetadataDoc,
    ops: &[Op],
) -> Result<()> {
    let fail = |why: String| Err(Error::Verification(why));
    if let Some(problem) = after.problems.first() {
        return fail(format!("the result has a problem: {problem}"));
    }
    let strip_all = ops.contains(&Op::Strip(Preset::All));

    // Every segment but the EXIF one is as it was, less what strip removes.
    let is_exif = |(marker, bytes): &(u8, Vec<u8>)| {
        *marker == 0xE1 && bytes.get(4..).is_some_and(|c| c.starts_with(b"Exif\0\0"))
    };
    let others = |bytes: &[u8], strip: bool| -> Result<Vec<(u8, Vec<u8>)>> {
        Ok(container::jpeg_segments(bytes)?
            .into_iter()
            .filter(|s| !is_exif(s))
            .filter(|(marker, _)| !strip || container::kept_by_strip_all(*marker))
            .collect())
    };
    if others(before_bytes, strip_all)? != others(after_bytes, false)? {
        return fail("a segment other than the EXIF changed".into());
    }

    // Every entry is what the ops say: untouched ones byte for byte.
    enum Expect {
        Same,
        Value(Value),
    }
    let old = compare::entries(before);
    let mut expected: std::collections::BTreeMap<(IfdKind, u16), Expect> = if strip_all {
        Default::default()
    } else {
        old.values()
            .map(|(ifd, e)| ((*ifd, e.tag), Expect::Same))
            .collect()
    };
    for op in ops {
        match op {
            Op::Set { ifd, tag, value } => {
                expected.insert((*ifd, *tag), Expect::Value(value.clone()));
            }
            Op::Delete { ifd, tag } => {
                expected.remove(&(*ifd, *tag));
            }
            Op::Strip(Preset::Gps) => expected.retain(|(ifd, _), _| *ifd != IfdKind::Gps),
            Op::Strip(Preset::Serials) => expected.retain(|(ifd, tag), _| {
                !(*ifd == IfdKind::Exif && Preset::SERIAL_TAGS.contains(tag))
            }),
            Op::Strip(Preset::All) => {}
        }
    }
    let new = compare::entries(after);
    if new.len() != expected.len() {
        return fail(format!(
            "{} entries after the edit, {} expected",
            new.len(),
            expected.len()
        ));
    }
    let original = |ifd: IfdKind, tag: u16| {
        old.values()
            .find(|(i, e)| *i == ifd && e.tag == tag)
            .map(|(_, e)| *e)
    };
    for (ifd, entry) in new.values() {
        let label = TagRef {
            ifd: *ifd,
            tag: entry.tag,
        }
        .label();
        match expected.get(&(*ifd, entry.tag)) {
            None => return fail(format!("{label} appeared")),
            Some(Expect::Value(v)) if entry.value != *v => {
                return fail(format!("{label} holds {:?}, not {v:?}", entry.value))
            }
            Some(Expect::Same) => {
                let was = original(*ifd, entry.tag).expect("expected from the original");
                if was.raw != entry.raw
                    || was.type_code != entry.type_code
                    || was.count != entry.count
                {
                    return fail(format!("{label} changed"));
                }
                // A MakerNote's own offsets assume it has not moved.
                if *ifd == IfdKind::Exif && entry.tag == 0x927C && was.offset != entry.offset {
                    return fail("the MakerNote moved".into());
                }
            }
            Some(Expect::Value(_)) => {}
        }
    }

    // The thumbnail's bytes, unless strip removed it with the rest.
    if !strip_all {
        let thumbnail = |bytes: &[u8]| -> Result<Option<Vec<u8>>> {
            let Some(block) = container::parse(Format::Jpeg, bytes)?.exif else {
                return Ok(None);
            };
            Ok(writer::thumbnail(&block.bytes))
        };
        if thumbnail(before_bytes)? != thumbnail(after_bytes)? {
            return fail("the thumbnail changed".into());
        }
    }
    Ok(())
}
