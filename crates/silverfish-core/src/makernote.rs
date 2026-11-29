//! Reading camera makers' MakerNotes, one maker at a time.
//!
//! A MakerNote (Exif tag 0x927C) is a block whose layout only its maker
//! knows. silverfish keeps every MakerNote byte for byte where it is (the
//! writer never moves it), so reading one is all a maker implementation
//! does: it turns the bytes into sections a person can read. A maker is
//! chosen by the file's `Make`; a maker without an implementation keeps its
//! MakerNote as one opaque entry in the Exif section.
//!
//! Adding a maker is one more [`MakerNote`] in [`MAKERS`]. Nothing else
//! changes: not the writer, not the edit checks.

use crate::doc::{Entry, Section};
use crate::tiff::{self, IfdKind};
use crate::value::{type_name, Value};

/// One maker's MakerNote reader.
pub trait MakerNote: Sync {
    /// The maker, as sections are named after it: `Canon`.
    fn maker(&self) -> &'static str;
    /// Whether a file's `Make` says it is this maker's.
    fn matches(&self, make: &str) -> bool;
    /// The sections in the MakerNote whose bytes start at `at` in `block`
    /// (the TIFF block, which a maker's offsets usually count from) and run
    /// for `len` bytes. Whatever cannot be read goes in the sections'
    /// `problems`; nothing here fails the file.
    fn sections(&self, block: &[u8], little: bool, at: u32, len: u32, source: &str)
        -> Vec<Section>;
}

/// Every maker silverfish reads.
pub static MAKERS: [&dyn MakerNote; 1] = [&Canon];

/// The reader for a file whose `Make` is `make`, if there is one.
pub fn for_make(make: &str) -> Option<&'static dyn MakerNote> {
    MAKERS.iter().copied().find(|m| m.matches(make))
}

/// Canon: the MakerNote is an IFD with no header of its own, at the start
/// of the MakerNote, its offsets counted from the TIFF header like the rest
/// of the EXIF. Names are ExifTool's, the de facto reference: Canon
/// publishes none.
pub struct Canon;

/// The top-level Canon tags silverfish shows, read as stored.
const CANON_TAGS: [(u16, &str); 7] = [
    (0x0006, "CanonImageType"),
    (0x0007, "CanonFirmwareVersion"),
    (0x0009, "OwnerName"),
    (0x000C, "SerialNumber"),
    (0x0010, "CanonModelID"),
    (0x0095, "LensModel"),
    (0x0096, "InternalSerialNumber"),
];

/// The serial numbers and owner name a Canon MakerNote can hold, which
/// `strip serials` cannot reach.
pub const CANON_SERIAL_TAGS: [&str; 3] = ["OwnerName", "SerialNumber", "InternalSerialNumber"];

/// Canon's CameraSettings (tag 0x0001): 16-bit values by position, signed
/// except where `false` says otherwise (as ExifTool reads them: a lens code
/// such as an RF lens's 61182 is unsigned). Only positions whose stored code
/// ExifTool reports as is; shown as Canon's codes, not decoded into words.
const CAMERA_SETTINGS: [(u16, &str, bool); 18] = [
    (1, "MacroMode", true),
    (2, "SelfTimer", true),
    (3, "Quality", true),
    (4, "CanonFlashMode", true),
    (5, "ContinuousDrive", true),
    (7, "FocusMode", true),
    (9, "RecordMode", true),
    (10, "CanonImageSize", true),
    (11, "EasyMode", true),
    (12, "DigitalZoom", true),
    (13, "Contrast", true),
    (14, "Saturation", true),
    (17, "MeteringMode", true),
    (18, "FocusRange", true),
    (20, "CanonExposureMode", true),
    (22, "LensType", false),
    (23, "MaxFocalLength", false),
    (24, "MinFocalLength", false),
];

impl MakerNote for Canon {
    fn maker(&self) -> &'static str {
        "Canon"
    }

    fn matches(&self, make: &str) -> bool {
        make.trim().to_ascii_lowercase().starts_with("canon")
    }

    fn sections(
        &self,
        block: &[u8],
        little: bool,
        at: u32,
        len: u32,
        source: &str,
    ) -> Vec<Section> {
        let mut problems = Vec::new();
        let Some(ifd) = tiff::parse_ifd_at(block, little, at, &mut problems) else {
            return vec![section("Canon", source, Vec::new(), problems)];
        };
        // The IFD's entry table must lie inside the MakerNote, or this is
        // not a Canon MakerNote as Canon writes them.
        let table_end = u64::from(at) + 2 + 12 * ifd.entries.len() as u64;
        if table_end > u64::from(at) + u64::from(len) {
            return vec![section(
                "Canon",
                source,
                Vec::new(),
                vec!["the MakerNote is too short for its own entry table".into()],
            )];
        }
        let entry = |tag: u16,
                     name: &str,
                     type_code: u16,
                     count: u32,
                     value: Value,
                     offset: u32,
                     raw: Vec<u8>| {
            Entry {
                tag,
                name: name.to_string(),
                type_name: type_name(type_code),
                type_code,
                count,
                display: value.display(),
                value,
                offset,
                raw,
            }
        };
        let top = CANON_TAGS
            .iter()
            .filter_map(|&(tag, name)| {
                let raw = ifd.entries.iter().find(|e| e.tag == tag)?;
                let value = Value::decode(raw.type_code, &raw.bytes, little);
                Some(entry(
                    tag,
                    name,
                    raw.type_code,
                    raw.count,
                    value,
                    raw.value_offset,
                    raw.bytes.clone(),
                ))
            })
            .collect();
        let mut sections = vec![section("Canon", source, top, problems)];

        if let Some(settings) = ifd
            .entries
            .iter()
            .find(|e| e.tag == 0x0001 && e.type_code == 3)
        {
            let values: Vec<_> = CAMERA_SETTINGS
                .iter()
                .filter_map(|&(i, name, signed)| {
                    let start = usize::from(i) * 2;
                    let bytes = settings.bytes.get(start..start + 2)?.to_vec();
                    // Signed where -1 means "not set"; codes are unsigned.
                    let type_code = if signed { 8 } else { 3 };
                    let value = Value::decode(type_code, &bytes, little);
                    Some(entry(
                        i,
                        name,
                        type_code,
                        1,
                        value,
                        settings.value_offset + u32::from(i) * 2,
                        bytes,
                    ))
                })
                .collect();
            sections.push(section("Canon camera settings", source, values, Vec::new()));
        }
        sections
    }
}

fn section(name: &str, source: &str, entries: Vec<Entry>, problems: Vec<String>) -> Section {
    Section {
        name: name.to_string(),
        ifd: IfdKind::MakerNote,
        source: format!("{source}, MakerNote"),
        entries,
        problems,
    }
}
