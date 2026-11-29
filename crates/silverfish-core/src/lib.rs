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
pub mod iptc;
pub mod makernote;
mod photoshop;
pub mod preview;
pub mod report;
pub mod settings;
pub mod storage;
pub mod tags;
pub mod tiff;
pub mod value;
mod writer;
pub mod xmp;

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
    let mut sections = sections;
    if let Some(block) = iptc_block(format, bytes, &sections)? {
        let parsed = block.bytes.as_deref().map(iptc::parse);
        let mut section = match &parsed {
            Some(p) => iptc::section(p, &block.source),
            None => iptc::section(&iptc::parse(&[]), &block.source),
        };
        section.problems = block.problems;
        section
            .problems
            .extend(parsed.into_iter().flat_map(|p| p.problems));
        sections.push(section);
    }
    if let Some(packet) = xmp_location(format, bytes, &sections)? {
        let mut xmp = match &packet.bytes {
            Some(b) => xmp::sections(b, &packet.source),
            None => Vec::new(),
        };
        // The extension's properties join the sections of their namespaces.
        if let Some(rest) = &packet.extended {
            for section in xmp::sections(rest, "APP1, Extended XMP") {
                match xmp.iter_mut().find(|s| s.name == section.name) {
                    Some(s) => {
                        s.entries.extend(section.entries);
                        s.problems.extend(section.problems);
                    }
                    None => xmp.push(section),
                }
            }
        }
        if !packet.problems.is_empty() {
            match xmp.first_mut() {
                Some(first) => first.problems.extend(packet.problems),
                None => xmp.push(Section {
                    name: "XMP".into(),
                    ifd: IfdKind::Xmp,
                    source: packet.source.clone(),
                    entries: Vec::new(),
                    problems: packet.problems,
                }),
            }
        }
        sections.extend(xmp);
    }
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

/// Where a file keeps its IPTC: a JPEG's Photoshop APP13, a TIFF's IFD0
/// tag 0x83BB (IPTC-NAA), whose bytes are the block whatever type it is
/// stored as. PNG and WebP have no standard place for it.
fn iptc_block(
    format: Format,
    bytes: &[u8],
    sections: &[Section],
) -> Result<Option<container::IptcBlock>> {
    match format {
        Format::Jpeg => container::jpeg_iptc(bytes),
        Format::Tiff => Ok(sections
            .iter()
            .filter(|s| s.ifd == IfdKind::Ifd0)
            .flat_map(|s| &s.entries)
            .find(|e| e.tag == TIFF_IPTC)
            .map(|e| container::IptcBlock {
                source: "TIFF:0x83BB".into(),
                bytes: Some(e.raw.clone()),
                problems: Vec::new(),
            })),
        Format::Png | Format::WebP => Ok(None),
    }
}

/// Where a file keeps its XMP: a JPEG's APP1 (and Extended XMP), a PNG's
/// iTXt, a WebP's `XMP ` chunk, a TIFF's IFD0 tag 700.
fn xmp_location(
    format: Format,
    bytes: &[u8],
    sections: &[Section],
) -> Result<Option<container::XmpPacket>> {
    match format {
        Format::Tiff => Ok(sections
            .iter()
            .filter(|s| s.ifd == IfdKind::Ifd0)
            .flat_map(|s| &s.entries)
            .find(|e| e.tag == TIFF_XMP)
            .map(|e| container::XmpPacket {
                source: "TIFF:0x02BC".into(),
                bytes: Some(e.raw.clone()),
                extended: None,
                problems: Vec::new(),
            })),
        _ => container::xmp_packet(format, bytes),
    }
}

/// The XMP sections and properties a strip preset removes, by group and
/// top-level name, as `xmp` reads them.
fn xmp_stripped(preset: Preset, section: &str, name: &str) -> bool {
    let head = name.split(['/', '[', '-']).next().unwrap_or(name);
    match preset {
        Preset::Gps => section == "XMP-exif" && head.starts_with("GPS"),
        Preset::Serials => matches!(
            (section, head),
            ("XMP-aux", "SerialNumber" | "LensSerialNumber" | "OwnerName")
                | (
                    "XMP-exifEX",
                    "BodySerialNumber" | "LensSerialNumber" | "CameraOwnerName"
                )
        ),
        Preset::All => true,
    }
}

/// IFD0's IPTC-NAA tag, where a TIFF file keeps its IPTC.
const TIFF_IPTC: u16 = 0x83BB;
/// IFD0's XMP tag in a TIFF file.
const TIFF_XMP: u16 = 0x02BC;

/// The EXIF op that puts `block` in a TIFF's IPTC-NAA tag, or removes it.
/// The block keeps the tag's stored type; a new tag is LONG, as ExifTool
/// and Photoshop write it, which pads the block to whole LONGs (IPTC
/// readers take zeros after the last dataset as padding).
fn tiff_iptc_op(bytes: &[u8], doc: &MetadataDoc, block: Option<&[u8]>) -> Result<Option<Op>> {
    let stored = doc
        .sections
        .iter()
        .filter(|s| s.ifd == IfdKind::Ifd0)
        .flat_map(|s| &s.entries)
        .find(|e| e.tag == TIFF_IPTC);
    let Some(block) = block else {
        return Ok(stored.map(|_| Op::Delete {
            ifd: IfdKind::Ifd0,
            tag: TIFF_IPTC,
        }));
    };
    let value = match stored.map(|e| e.type_code) {
        Some(1) => Value::Byte(block.to_vec()),
        Some(7) => Value::Undefined(block.to_vec()),
        _ => {
            let little = tiff::parse(bytes)?.little;
            let mut padded = block.to_vec();
            padded.resize(block.len().div_ceil(4) * 4, 0);
            Value::Long(
                padded
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&b| {
                        if little {
                            u32::from_le_bytes(b)
                        } else {
                            u32::from_be_bytes(b)
                        }
                    })
                    .collect(),
            )
        }
    };
    Ok(Some(Op::Set {
        ifd: IfdKind::Ifd0,
        tag: TIFF_IPTC,
        value,
    }))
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
/// The file must read without problems and rebuild byte for byte first.
/// In a TIFF file, whose EXIF block is the file, the tags its image is
/// decoded by are not edited, and `strip all` keeps them. The edit never moves data already in the EXIF block (see the
/// writer), and the result is checked before it is returned: it reads
/// without problems, every other segment is byte-identical, every entry the
/// ops do not name is byte-identical (a MakerNote at the same offset), the
/// thumbnail is unchanged, and every entry they name holds what was asked.
/// A TIFF's image data must be where it was, byte for byte, and no byte the
/// IFDs do not account for may change. A result that fails is never
/// returned.
pub fn edit(bytes: &[u8], ops: &[Op]) -> Result<Edited> {
    if ops.is_empty() {
        return Err(Error::InvalidEdit("nothing to change".into()));
    }
    let before = read(bytes)?;
    if let Some(problem) = before.problems.first() {
        return Err(Error::InvalidEdit(format!(
            "this file has problems, so silverfish will not edit it: {problem}"
        )));
    }
    write_unchanged(bytes)?;
    check_ops(&before, ops)?;

    let strip_all = ops.contains(&Op::Strip(Preset::All));
    let is_iptc = |op: &Op| {
        matches!(
            op,
            Op::Set {
                ifd: IfdKind::Iptc,
                ..
            } | Op::Delete {
                ifd: IfdKind::Iptc,
                ..
            }
        )
    };
    let is_xmp = |op: &Op| matches!(op, Op::SetXmp { .. } | Op::DeleteXmp { .. });
    let mut exif_ops: Vec<Op> = ops
        .iter()
        .filter(|op| **op != Op::Strip(Preset::All) && !is_iptc(op) && !is_xmp(op))
        .cloned()
        .collect();
    // The IPTC block after the edit: `None` for no IPTC edit, `Some(None)`
    // for no IPTC left.
    let iptc_ops: Vec<&Op> = ops.iter().filter(|op| is_iptc(op)).collect();
    let new_iptc = if iptc_ops.is_empty() {
        None
    } else {
        let old = if strip_all {
            None
        } else {
            iptc_block(before.format, bytes, &before.sections)?.and_then(|b| b.bytes)
        };
        let changes: Vec<iptc::Change> = iptc_ops
            .iter()
            .map(|op| match op {
                Op::Set { tag, value, .. } => iptc::items(value)
                    .map(|items| iptc::Change::Set(*tag, items))
                    .ok_or_else(|| Error::InvalidEdit("an IPTC value is text".into())),
                Op::Delete { tag, .. } => Ok(iptc::Change::Delete(*tag)),
                _ => unreachable!("only IPTC ops"),
            })
            .collect::<Result<_>>()?;
        let block = iptc::rewrite(old.as_deref(), &changes)?;
        Some((!block.is_empty()).then_some(block))
    };
    let new_xmp = xmp_edit(bytes, &before, ops, strip_all)?;
    // A TIFF keeps its IPTC and XMP in IFD0 tags: their edits are EXIF
    // edits of those tags, and verified as such.
    let mut verified_ops = ops.to_vec();
    if before.format == Format::Tiff {
        if let Some(block) = &new_iptc {
            let op = tiff_iptc_op(bytes, &before, block.as_deref())?;
            if let Some(op) = op {
                exif_ops.push(op.clone());
                verified_ops.push(op);
            }
        }
        if let Some(packet) = &new_xmp {
            let stored = before
                .sections
                .iter()
                .filter(|s| s.ifd == IfdKind::Ifd0)
                .flat_map(|s| &s.entries)
                .find(|e| e.tag == TIFF_XMP);
            let value = match stored.map(|e| e.type_code) {
                Some(7) => Value::Undefined(packet.clone()),
                // BYTE, as the TIFF specification and ExifTool have it.
                _ => Value::Byte(packet.clone()),
            };
            let op = Op::Set {
                ifd: IfdKind::Ifd0,
                tag: TIFF_XMP,
                value,
            };
            exif_ops.push(op.clone());
            verified_ops.push(op);
        }
    }
    let existing = container::parse(before.format, bytes)?
        .exif
        .map(|b| b.bytes.to_vec());
    // A file without EXIF gains a block only for something to put in it:
    // removing from nothing (`strip gps` there) leaves it without one.
    if existing.is_none() && !exif_ops.iter().any(|op| matches!(op, Op::Set { .. })) {
        exif_ops.clear();
    }
    let change = if before.format == Format::Tiff {
        // Everything happens in the block, strip all first, as it comes
        // first in the other formats (their sets go into a new block).
        let mut ordered: Vec<Op> = strip_all
            .then_some(Op::Strip(Preset::All))
            .into_iter()
            .collect();
        ordered.extend(exif_ops);
        container::ExifChange::Replace(writer::apply(bytes, &ordered)?)
    } else {
        match (exif_ops.is_empty(), strip_all, existing) {
            (true, false, _) => container::ExifChange::Keep,
            (true, true, _) => container::ExifChange::Remove,
            (false, true, _) | (false, false, None) => {
                container::ExifChange::Replace(writer::apply(&writer::empty_block(), &exif_ops)?)
            }
            (false, false, Some(block)) => {
                container::ExifChange::Replace(writer::apply(&block, &exif_ops)?)
            }
        }
    };
    let mut out = container::rebuilt(before.format, bytes, change, strip_all)?;
    if before.format == Format::Jpeg {
        if let Some(block) = &new_iptc {
            out = container::jpeg_with_iptc(&out, block.as_deref())?;
        }
    }
    if before.format != Format::Tiff {
        if let Some(packet) = &new_xmp {
            out = container::with_xmp(before.format, &out, packet)?;
        }
    }
    let after = read(&out)?;
    verify(
        bytes,
        &before,
        &out,
        &after,
        &verified_ops,
        new_xmp.is_some(),
    )?;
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
/// not have, touching an IFD pointer or where image data is, or, in a TIFF
/// file, how its image is decoded.
fn check_ops(doc: &MetadataDoc, ops: &[Op]) -> Result<()> {
    for op in ops {
        let (ifd, tag) = match op {
            Op::Set { ifd, tag, .. } | Op::Delete { ifd, tag } => (*ifd, *tag),
            Op::SetXmp { section, path, .. } | Op::DeleteXmp { section, path } => {
                check_xmp_op(doc, op, section, path)?;
                continue;
            }
            Op::Strip(_) => continue,
        };
        let r = TagRef { ifd, tag };
        if r.is_pointer() {
            return Err(Error::InvalidEdit(format!(
                "{} is an IFD pointer, which silverfish keeps right itself",
                r.label()
            )));
        }
        if ifd == IfdKind::Iptc {
            check_iptc_op(doc, op, r)?;
            continue;
        }
        if ifd == IfdKind::Ifd0 && matches!(tag, TIFF_IPTC | TIFF_XMP) {
            return Err(Error::InvalidEdit(format!(
                "{} holds the {} block; {}",
                r.label(),
                if tag == TIFF_IPTC { "IPTC" } else { "XMP" },
                if tag == TIFF_IPTC {
                    "edit its datasets instead, as in IPTC:Keywords"
                } else {
                    "edit its properties instead, as in XMP-dc:title"
                }
            )));
        }
        let image_ifd = matches!(ifd, IfdKind::Ifd0 | IfdKind::Ifd1);
        if image_ifd && tiff::DATA_TAGS.contains(&tag) {
            return Err(Error::InvalidEdit(format!(
                "{} says where image data is, which silverfish never moves",
                r.label()
            )));
        }
        if image_ifd
            && doc.format == Format::Tiff
            && tiff::IMAGE_TAGS.contains(&tag)
            && !tiff::SETTABLE_IMAGE_TAGS.contains(&tag)
        {
            return Err(Error::InvalidEdit(format!(
                "{} is part of how this TIFF's image is decoded, which silverfish does not change",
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

/// The packet after the XMP ops (and the strips that reach into XMP), or
/// `None` when the edit leaves the XMP alone. Extended XMP is not written:
/// an edit that would have to change it is refused.
fn xmp_edit(
    bytes: &[u8],
    doc: &MetadataDoc,
    ops: &[Op],
    strip_all: bool,
) -> Result<Option<Vec<u8>>> {
    let packet = if strip_all {
        None
    } else {
        xmp_location(doc.format, bytes, &doc.sections)?
    };
    let main = packet.as_ref().and_then(|p| p.bytes.clone());
    let extended = packet.as_ref().and_then(|p| p.extended.clone());
    let in_extension = |section: &str, name: &str| -> bool {
        extended.as_deref().is_some_and(|x| {
            xmp::sections(x, "")
                .iter()
                .filter(|s| s.name == section)
                .flat_map(|s| &s.entries)
                .any(|e| e.name.split(['/', '[', '-']).next() == name.split(['/', '[', '-']).next())
        })
    };
    let mut changes = Vec::new();
    for op in ops {
        match op {
            Op::SetXmp {
                section,
                path,
                items,
            } => {
                if in_extension(section, path) {
                    return Err(Error::InvalidEdit(format!(
                        "{section}:{path} is in the Extended XMP, which silverfish does not write"
                    )));
                }
                changes.push(xmp::Change::Set {
                    section: section.clone(),
                    path: path.clone(),
                    items: items.clone(),
                });
            }
            Op::DeleteXmp { section, path } => {
                if in_extension(section, path) {
                    return Err(Error::InvalidEdit(format!(
                        "{section}:{path} is in the Extended XMP, which silverfish does not write"
                    )));
                }
                changes.push(xmp::Change::Delete {
                    section: section.clone(),
                    path: path.clone(),
                });
            }
            Op::Strip(preset @ (Preset::Gps | Preset::Serials)) => {
                let gps = *preset == Preset::Gps;
                if let Some(x) = &extended {
                    let held = xmp::stripped_by(x, gps);
                    if !held.is_empty() {
                        let names: Vec<String> =
                            held.iter().map(|(s, n)| format!("{s}:{n}")).collect();
                        return Err(Error::InvalidEdit(format!(
                            "the Extended XMP holds {}, which silverfish does not write; strip all removes it",
                            names.join(", ")
                        )));
                    }
                }
                if main
                    .as_deref()
                    .is_some_and(|m| !xmp::stripped_by(m, gps).is_empty())
                {
                    changes.push(if gps {
                        xmp::Change::StripGps
                    } else {
                        xmp::Change::StripSerials
                    });
                }
            }
            _ => {}
        }
    }
    if changes.is_empty() {
        return Ok(None);
    }
    xmp::rewrite(main.as_deref(), &changes)
        .map(Some)
        .map_err(|why| Error::InvalidEdit(format!("XMP: {why}")))
}

/// Refuse XMP ops that cannot be done: on XMP that does not read, or
/// removing what the file does not have.
fn check_xmp_op(doc: &MetadataDoc, op: &Op, section: &str, path: &str) -> Result<()> {
    if let Some(problem) = doc
        .sections
        .iter()
        .filter(|s| s.ifd == IfdKind::Xmp)
        .flat_map(|s| &s.problems)
        .next()
    {
        return Err(Error::InvalidEdit(format!(
            "the XMP has problems, so silverfish will not edit it: {problem}"
        )));
    }
    if let Op::DeleteXmp { .. } = op {
        let has = doc
            .sections
            .iter()
            .filter(|s| s.ifd == IfdKind::Xmp && s.name == section)
            .flat_map(|s| &s.entries)
            .any(|e| {
                e.name == path
                    || e.name
                        .strip_prefix(path)
                        .is_some_and(|rest| rest.starts_with(['/', '[', '-']))
            });
        if !has {
            return Err(Error::InvalidEdit(format!(
                "{section}:{path}: the file does not have it"
            )));
        }
    }
    Ok(())
}

/// Refuse IPTC ops that cannot be done: in a format with no place for
/// IPTC, on damaged IPTC, of a dataset silverfish does not write, or of
/// the datasets it keeps right itself.
fn check_iptc_op(doc: &MetadataDoc, op: &Op, r: TagRef) -> Result<()> {
    if !matches!(doc.format, Format::Jpeg | Format::Tiff) {
        return Err(Error::InvalidEdit(format!(
            "{}: a {} file has no standard place for IPTC; XMP carries the same fields",
            r.label(),
            doc.format
        )));
    }
    let section = doc.sections.iter().find(|s| s.ifd == IfdKind::Iptc);
    if let Some(problem) = section.and_then(|s| s.problems.first()) {
        return Err(Error::InvalidEdit(format!(
            "the IPTC has problems, so silverfish will not edit it: {problem}"
        )));
    }
    match op {
        Op::Set { tag, .. } if !iptc::writable(*tag) => Err(Error::InvalidEdit(format!(
            "{}: silverfish does not write this dataset",
            r.label()
        ))),
        Op::Delete { tag, .. } => {
            if matches!(*tag, iptc::CODED_CHARACTER_SET | iptc::RECORD_VERSION) {
                return Err(Error::InvalidEdit(format!(
                    "{} says how the rest of the IPTC reads; silverfish keeps it right itself",
                    r.label()
                )));
            }
            if !section.is_some_and(|s| s.entries.iter().any(|e| e.tag == *tag)) {
                return Err(Error::InvalidEdit(format!(
                    "{}: the file does not have it",
                    r.label()
                )));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// What a verified edit must look like; see [`edit`].
fn verify(
    before_bytes: &[u8],
    before: &MetadataDoc,
    after_bytes: &[u8],
    after: &MetadataDoc,
    ops: &[Op],
    xmp_edited: bool,
) -> Result<()> {
    let fail = |why: String| Err(Error::Verification(why));
    if let Some(problem) = after.problems.first() {
        return fail(format!("the result has a problem: {problem}"));
    }
    let strip_all = ops.contains(&Op::Strip(Preset::All));

    // Every segment or chunk but the EXIF one is as it was, less what
    // strip removes.
    let format = before.format;
    let iptc_edited = ops.iter().any(|op| {
        matches!(
            op,
            Op::Set {
                ifd: IfdKind::Iptc,
                ..
            } | Op::Delete {
                ifd: IfdKind::Iptc,
                ..
            }
        )
    });
    if container::untouched(format, before_bytes, strip_all, iptc_edited, xmp_edited)?
        != container::untouched(format, after_bytes, false, iptc_edited, xmp_edited)?
    {
        return fail("a segment or chunk other than the EXIF changed".into());
    }
    // An IPTC edit in a JPEG leaves Photoshop's other resources alone, and
    // never makes a true IPTC digest false.
    if format == Format::Jpeg && iptc_edited {
        let others = |bytes: &[u8]| container::jpeg_other_resources(bytes);
        let was = if strip_all {
            Vec::new()
        } else {
            others(before_bytes)?
        };
        if others(after_bytes)? != was {
            return fail("a Photoshop resource other than the IPTC changed".into());
        }
        if !strip_all
            && container::jpeg_iptc_digest(before_bytes)? == Some(true)
            && container::jpeg_iptc_digest(after_bytes)? == Some(false)
        {
            return fail("the IPTC digest no longer matches the IPTC".into());
        }
    }
    // A WebP's VP8X header: only its EXIF and XMP flags may change, and
    // only to match the chunks present; one added for new EXIF must give
    // the image's own size.
    if format == Format::WebP {
        let (old, new) = (
            container::webp_vp8x(before_bytes)?,
            container::webp_vp8x(after_bytes)?,
        );
        let exif = after.container.iter().any(|i| i.name == "EXIF");
        let xmp = after.container.iter().any(|i| i.name == "XMP ");
        match (old, new) {
            (_, None) if exif || xmp => return fail("EXIF or XMP without a VP8X header".into()),
            (Some(old), Some(new)) => {
                let flags =
                    (old[0] & !0x0C) | if exif { 0x08 } else { 0 } | if xmp { 0x04 } else { 0 };
                if new[0] != flags || new[1..] != old[1..] {
                    return fail("the VP8X header changed beyond its EXIF and XMP flags".into());
                }
            }
            (None, Some(new)) => {
                let canvas = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], 0]) + 1;
                let size = (canvas(&new[4..7]), canvas(&new[7..10]));
                let image = image_size(before_bytes);
                if Some(size) != image || new[0] & 0x08 == 0 {
                    return fail(format!(
                        "a new VP8X header says {size:?}, the image is {image:?}"
                    ));
                }
            }
            _ => {}
        }
    }

    // Every entry is what the ops say: untouched ones byte for byte.
    enum Expect {
        Same,
        Value(Value),
        /// What silverfish adds itself: IPTC's record version and
        /// character set, when an edit needs them.
        Any,
    }
    let old = compare::entries(before);
    // Strip all keeps nothing, but in a TIFF file what its image is
    // decoded by.
    let kept = |ifd: IfdKind, tag: u16| {
        !strip_all
            || (format == Format::Tiff
                && matches!(ifd, IfdKind::Ifd0 | IfdKind::Ifd1)
                && tiff::IMAGE_TAGS.contains(&tag))
    };
    let mut expected: std::collections::BTreeMap<(IfdKind, u16), Expect> = old
        .values()
        .filter(|(ifd, e)| kept(*ifd, e.tag))
        .map(|(ifd, e)| ((*ifd, e.tag), Expect::Same))
        .collect();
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
            Op::Strip(Preset::All) | Op::SetXmp { .. } | Op::DeleteXmp { .. } => {}
        }
    }
    if iptc_edited {
        let no_iptc_left = after.sections.iter().all(|s| s.ifd != IfdKind::Iptc);
        for tag in [iptc::RECORD_VERSION, iptc::CODED_CHARACTER_SET] {
            // Added when an edit needs them; gone with the last dataset.
            if no_iptc_left {
                expected.remove(&(IfdKind::Iptc, tag));
            } else {
                expected.entry((IfdKind::Iptc, tag)).or_insert(Expect::Any);
            }
        }
    }
    let new = compare::entries(after);
    let expected_len = expected
        .iter()
        .filter(|(key, e)| {
            !matches!(e, Expect::Any) || new.values().any(|(i, x)| (*i, x.tag) == **key)
        })
        .count();
    if new.len() != expected_len {
        return fail(format!(
            "{} entries after the edit, {expected_len} expected",
            new.len(),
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
            Some(Expect::Value(_) | Expect::Any) => {}
        }
    }

    // The thumbnail's bytes, unless strip removed it with the rest.
    if !strip_all || format == Format::Tiff {
        let thumbnail = |bytes: &[u8]| -> Result<Option<Vec<u8>>> {
            let Some(block) = container::parse(format, bytes)?.exif else {
                return Ok(None);
            };
            Ok(writer::thumbnail(&block.bytes))
        };
        if thumbnail(before_bytes)? != thumbnail(after_bytes)? {
            return fail("the thumbnail changed".into());
        }
    }

    if xmp_edited {
        verify_xmp(before_bytes, before, after_bytes, after, ops, strip_all)?;
    }

    // A TIFF file is its own EXIF block: its image data must be where it
    // was, byte for byte, and nothing the IFDs do not account for (image
    // data, IFDs silverfish does not follow) may change at all.
    if format == Format::Tiff {
        let len = before_bytes.len() as u64;
        if (after_bytes.len() as u64) < len {
            return fail("the file got shorter".into());
        }
        let (old, new) = (tiff::parse(before_bytes)?, tiff::parse(after_bytes)?);
        let ranges = old.data_ranges(len);
        if new.data_ranges(len) != ranges {
            return fail("the image data's offsets changed".into());
        }
        let mut known = vec![false; before_bytes.len()];
        for (at, n) in old.known_ranges() {
            let end = (at + n).min(len);
            known[at.min(end) as usize..end as usize].fill(true);
        }
        for (at, n) in ranges {
            known[at as usize..(at + n) as usize].fill(false);
        }
        if let Some(at) =
            (0..before_bytes.len()).find(|&i| !known[i] && before_bytes[i] != after_bytes[i])
        {
            return fail(format!("byte {at}, outside what silverfish edits, changed"));
        }
    }
    Ok(())
}

/// An XMP edit, verified: every XMP entry is what the ops say (untouched
/// ones as they read before, set ones holding what was asked, removed and
/// stripped ones gone, nothing else new), and every top-level property the
/// ops do not name is, in the packet, byte for byte what it was.
fn verify_xmp(
    before_bytes: &[u8],
    before: &MetadataDoc,
    after_bytes: &[u8],
    after: &MetadataDoc,
    ops: &[Op],
    strip_all: bool,
) -> Result<()> {
    let fail = |why: String| Err(Error::Verification(why));
    let entries = |doc: &MetadataDoc| -> Vec<(String, Entry)> {
        doc.sections
            .iter()
            .filter(|s| s.ifd == IfdKind::Xmp)
            .flat_map(|s| s.entries.iter().map(move |e| (s.name.clone(), e.clone())))
            .collect()
    };
    let under = |name: &str, path: &str| {
        name == path
            || name
                .strip_prefix(path)
                .is_some_and(|r| r.starts_with(['/', '[', '-']))
    };
    // (group, path, the entry as it was if untouched, the items if set).
    type Expect = (String, String, Option<Entry>, Option<Vec<String>>);
    let mut expected: Vec<Expect> = if strip_all {
        Vec::new()
    } else {
        entries(before)
            .into_iter()
            .map(|(s, e)| (s, e.name.clone(), Some(e), None))
            .collect()
    };
    // Top-level properties the ops name: their bytes may change.
    let mut named: Vec<(String, String)> = Vec::new();
    for op in ops {
        match op {
            Op::SetXmp {
                section,
                path,
                items,
            } => {
                expected.retain(|(s, n, _, _)| !(s == section && n == path));
                expected.push((section.clone(), path.clone(), None, Some(items.clone())));
                let head = path.split(['/', '[', '-']).next().unwrap_or(path);
                named.push((section.clone(), head.to_string()));
            }
            Op::DeleteXmp { section, path } => {
                expected.retain(|(s, n, _, _)| !(s == section && under(n, path)));
                named.push((section.clone(), path.clone()));
            }
            Op::Strip(preset @ (Preset::Gps | Preset::Serials)) => {
                expected.retain(|(s, n, _, _)| !xmp_stripped(*preset, s, n));
            }
            _ => {}
        }
    }
    // A new packet's `rdf:about` is empty and reads as nothing.
    let got = entries(after);
    if got.len() != expected.len() {
        let names = |v: &[(String, String)]| {
            v.iter()
                .map(|(s, n)| format!("{s}:{n}"))
                .collect::<Vec<_>>()
        };
        let was: Vec<(String, String)> = expected
            .iter()
            .map(|(s, n, _, _)| (s.clone(), n.clone()))
            .collect();
        let is: Vec<(String, String)> = got
            .iter()
            .map(|(s, e)| (s.clone(), e.name.clone()))
            .collect();
        return fail(format!(
            "{} XMP values after the edit, {} expected (expected {:?}, got {:?})",
            got.len(),
            expected.len(),
            names(&was),
            names(&is)
        ));
    }
    for (section, entry) in &got {
        let label = format!("{section}:{}", entry.name);
        match expected
            .iter()
            .find(|(s, n, _, _)| s == section && *n == entry.name)
        {
            None => return fail(format!("{label} appeared")),
            Some((_, _, Some(old), _)) => {
                if old.value != entry.value || old.type_name != entry.type_name {
                    return fail(format!("{label} changed"));
                }
            }
            Some((_, _, None, Some(items))) => {
                if entry.value != Value::Ascii(items.clone()) {
                    return fail(format!("{label} holds {:?}, not {items:?}", entry.value));
                }
            }
            Some(_) => unreachable!("an expectation is an old entry or new items"),
        }
    }
    // Byte for byte: every top-level property no op names, in the main
    // packet.
    let main = |bytes: &[u8], doc: &MetadataDoc| -> Result<Vec<u8>> {
        Ok(xmp_location(doc.format, bytes, &doc.sections)?
            .and_then(|p| p.bytes)
            .unwrap_or_default())
    };
    if !strip_all {
        let (old, new) = (
            xmp::property_sources(&main(before_bytes, before)?),
            xmp::property_sources(&main(after_bytes, after)?),
        );
        for (section, name, bytes) in &old {
            let touched = named.iter().any(|(s, n)| s == section && n == name)
                || ops.iter().any(|op| matches!(op, Op::Strip(p @ (Preset::Gps | Preset::Serials)) if xmp_stripped(*p, section, name)));
            if touched {
                continue;
            }
            if !new
                .iter()
                .any(|(s, n, b)| s == section && n == name && b == bytes)
            {
                return fail(format!("{section}:{name} is not byte for byte what it was"));
            }
        }
    }
    Ok(())
}

/// A WebP's image size from its bitstream, read by img-parts (independent of
/// silverfish's own VP8X handling).
fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let webp = img_parts::webp::WebP::from_bytes(img_parts::Bytes::copy_from_slice(bytes)).ok()?;
    let mut simple = webp.clone();
    simple.remove_chunks_by_id(*b"VP8X");
    simple.dimensions()
}

/// The agent skill's library reference
/// (`.claude/skills/silverfish/references/library.md`), compiled as
/// doc-tests: every Rust block in it must build against this crate, so the
/// skill cannot drift from the code.
#[cfg(doctest)]
#[doc = include_str!("../../../.claude/skills/silverfish/references/library.md")]
pub struct SkillLibrary;
