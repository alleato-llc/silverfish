//! From an EXIF block to the document's sections: each IFD read by the
//! TIFF layer becomes a section of named, typed entries that remember where
//! they came from.

use crate::container::ExifBlock;
use crate::doc::{Entry, Section};
use crate::format::Format;
use crate::makernote;
use crate::tags;
use crate::tiff::{self, IfdKind};
use crate::value::{type_name, Value};

/// The sections of `block` in a file of `format`, and the problems met
/// reading it. A block that is not TIFF-structured at all gives no sections
/// and one problem; the rest of the file is still shown.
pub(crate) fn sections(format: Format, block: &ExifBlock) -> (Vec<Section>, Vec<String>) {
    let parsed = match tiff::parse(&block.bytes) {
        Ok(parsed) => parsed,
        Err(e) => return (Vec::new(), vec![format!("{}: {e}", block.source)]),
    };
    let mut sections: Vec<Section> = parsed
        .ifds
        .iter()
        .map(|ifd| Section {
            name: section_name(format, ifd.kind).to_string(),
            ifd: ifd.kind,
            source: block.source.clone(),
            problems: Vec::new(),
            entries: ifd
                .entries
                .iter()
                .map(|raw| {
                    let value = Value::decode(raw.type_code, &raw.bytes, parsed.little);
                    Entry {
                        tag: raw.tag,
                        name: tags::label(ifd.kind, raw.tag),
                        type_name: type_name(raw.type_code),
                        type_code: raw.type_code,
                        count: raw.count,
                        display: tags::display(ifd.kind, raw.tag, &value),
                        value,
                        offset: raw.value_offset,
                        raw: raw.bytes.clone(),
                    }
                })
                .collect(),
        })
        .collect();
    sections.extend(maker_sections(&sections, block, parsed.little));
    let mut problems: Vec<String> = parsed.problems.clone();
    if let Some((kind, at, n)) = parsed.data_past_end(block.bytes.len() as u64) {
        problems.push(format!(
            "{kind:?}'s image data ({n} bytes at offset {at}) runs past the end of the block"
        ));
    }
    let problems = problems
        .into_iter()
        .map(|p| format!("{}: {p}", block.source))
        .collect();
    (sections, problems)
}

/// The sections a maker's reader finds in the MakerNote, when the file's
/// `Make` names a maker silverfish reads.
fn maker_sections(sections: &[Section], block: &ExifBlock, little: bool) -> Vec<Section> {
    let find = |ifd: IfdKind, tag: u16| {
        sections
            .iter()
            .filter(|s| s.ifd == ifd)
            .flat_map(|s| &s.entries)
            .find(|e| e.tag == tag)
    };
    let (Some(make), Some(note)) = (find(IfdKind::Ifd0, 0x010F), find(IfdKind::Exif, 0x927C))
    else {
        return Vec::new();
    };
    match makernote::for_make(&make.display) {
        Some(maker) => maker.sections(
            &block.bytes,
            little,
            note.offset,
            note.raw.len() as u32,
            &block.source,
        ),
        None => Vec::new(),
    }
}

/// What a section is called. IFD1 is a thumbnail in an EXIF block, but the
/// second image in a TIFF file.
fn section_name(format: Format, kind: IfdKind) -> &'static str {
    match (kind, format) {
        (IfdKind::Ifd0, _) => "TIFF",
        (IfdKind::Ifd1, Format::Tiff) => "Second image",
        (IfdKind::Ifd1, _) => "Thumbnail",
        (IfdKind::Exif, _) => "Exif",
        (IfdKind::Gps, _) => "GPS",
        (IfdKind::Interop, _) => "Interoperability",
        (IfdKind::MakerNote, _) => "MakerNote",
        (IfdKind::Iptc, _) => "IPTC",
        (IfdKind::Xmp, _) => "XMP",
    }
}
