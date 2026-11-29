//! The metadata document: what a file holds, as every frontend sees it.

use serde::Serialize;

use crate::container::ContainerItem;
use crate::format::Format;
use crate::tiff::IfdKind;
use crate::value::Value;

/// Everything silverfish knows about one file. Frontends show this and
/// nothing else, so what a person sees is what the engine read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MetadataDoc {
    /// The file's format.
    pub format: Format,
    /// The file's size in bytes.
    pub file_bytes: u64,
    /// The segments or chunks the file is made of, in file order.
    pub container: Vec<ContainerItem>,
    /// The metadata: one section per IFD read, a maker's sections, the
    /// IPTC, and one section per XMP namespace.
    pub sections: Vec<Section>,
    /// What could not be read, in words. A file with problems is still
    /// shown; these say what is missing from it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

impl MetadataDoc {
    /// The first entry named `name` in the section named `section`.
    pub fn entry(&self, section: &str, name: &str) -> Option<&Entry> {
        self.sections
            .iter()
            .filter(|s| s.name == section)
            .flat_map(|s| &s.entries)
            .find(|e| e.name == name)
    }
}

/// One IFD's entries, or the IPTC's, or one XMP namespace's.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Section {
    /// What it is called: `TIFF`, `Exif`, `GPS`, `Interoperability`,
    /// `Thumbnail` (or `Second image` in a TIFF file), a maker's (`Canon`),
    /// `IPTC`, or an XMP group (`XMP-dc`).
    pub name: String,
    /// Which IFD it was read from.
    pub ifd: IfdKind,
    /// The container item that held it (`APP1`, `eXIf`, `EXIF`), or `file`
    /// for a TIFF file.
    pub source: String,
    /// Its entries, in stored order.
    pub entries: Vec<Entry>,
    /// What could not be read in this section alone: a MakerNote, IPTC or
    /// XMP packet silverfish cannot read is reported here, and does not stop
    /// the rest of the file from being read or edited.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
}

impl Entry {
    /// The stored TIFF type code.
    pub fn type_code(&self) -> u16 {
        self.type_code
    }
}

/// One tag and its value, with where it came from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    /// The tag number.
    pub tag: u16,
    /// Its name, or `Tag 0xNNNN` when it is not a known tag.
    pub name: String,
    /// The stored TIFF type (`ASCII`, `RATIONAL`, ...).
    #[serde(rename = "type")]
    pub type_name: &'static str,
    /// The stored TIFF type code.
    #[serde(skip)]
    pub type_code: u16,
    /// The number of items stored.
    pub count: u32,
    /// The value, typed.
    pub value: Value,
    /// How the value reads to a person.
    pub display: String,
    /// Where the value's bytes start, counted from the start of the TIFF
    /// block in its source.
    pub offset: u32,
    /// The value's bytes exactly as stored, for writing back untouched.
    #[serde(skip)]
    pub raw: Vec<u8>,
}
