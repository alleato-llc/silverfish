//! IPTC-IIM: the press's metadata, as Photoshop and most photo tools still
//! write it.
//!
//! An IPTC block is a run of datasets, each `0x1C`, a record number, a
//! dataset number, a length and the data. Record 1 is the envelope (its
//! dataset 90 says the character set), record 2 the application record that
//! holds the caption, keywords, credit and the rest. A JPEG keeps the block
//! in a Photoshop resource (`8BIM` 0x0404) inside APP13; a TIFF file in its
//! IFD0 tag 0x83BB. PNG and WebP have no standard place for it.
//!
//! A dataset is named `record << 8 | dataset` wherever silverfish needs a
//! tag number (2:25 Keywords is 0x0219), so IPTC edits are the same `Op`s as
//! EXIF ones. A dataset that repeats (Keywords) is one entry with a list of
//! values. Names are ExifTool's, the de facto reference.
//!
//! The block is untrusted: every length is checked against what is there,
//! and what cannot be read is a problem, never a panic. Unlike an EXIF
//! block an IPTC block holds no offsets, so an edit writes it out again:
//! untouched datasets byte for byte and in their order, changed ones where
//! they were, new ones in number order.

use crate::doc::{Entry, Section};
use crate::error::{Error, Result};
use crate::tiff::IfdKind;
use crate::value::Value;

/// The tag number silverfish uses for dataset `record:dataset`.
pub const fn tag(record: u8, dataset: u8) -> u16 {
    (record as u16) << 8 | dataset as u16
}

/// 1:90 CodedCharacterSet.
pub const CODED_CHARACTER_SET: u16 = tag(1, 90);
/// 2:00 ApplicationRecordVersion.
pub const RECORD_VERSION: u16 = tag(2, 0);
/// The escape sequence 1:90 holds for UTF-8.
const UTF8: &[u8] = b"\x1b%G";

/// How a dataset's data is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    /// A two-byte big-endian number.
    Short,
    Binary,
}

/// What silverfish knows about a dataset.
struct Known {
    tag: u16,
    name: &'static str,
    kind: Kind,
    /// Whether it may appear more than once.
    list: bool,
    /// The longest value the IIM specification allows, in bytes, for the
    /// datasets silverfish writes; 0 for one it does not write.
    max: usize,
}

const fn k(
    record: u8,
    dataset: u8,
    name: &'static str,
    kind: Kind,
    list: bool,
    max: usize,
) -> Known {
    Known {
        tag: tag(record, dataset),
        name,
        kind,
        list,
        max,
    }
}

use Kind::{Binary, Short, Text};

/// The datasets silverfish names (ExifTool's names and kinds), with the
/// IIM 4.2 maximum lengths of the ones it writes.
const KNOWN: &[Known] = &[
    k(1, 0, "EnvelopeRecordVersion", Short, false, 0),
    k(1, 5, "Destination", Text, true, 0),
    k(1, 20, "FileFormat", Short, false, 0),
    k(1, 22, "FileVersion", Short, false, 0),
    k(1, 30, "ServiceIdentifier", Text, false, 0),
    k(1, 40, "EnvelopeNumber", Text, false, 0),
    k(1, 50, "ProductID", Text, true, 0),
    k(1, 60, "EnvelopePriority", Text, false, 0),
    k(1, 70, "DateSent", Text, false, 0),
    k(1, 80, "TimeSent", Text, false, 0),
    k(1, 90, "CodedCharacterSet", Text, false, 0),
    k(1, 100, "UniqueObjectName", Text, false, 0),
    k(1, 120, "ARMIdentifier", Short, false, 0),
    k(1, 122, "ARMVersion", Short, false, 0),
    k(2, 0, "ApplicationRecordVersion", Short, false, 0),
    k(2, 3, "ObjectTypeReference", Text, false, 0),
    k(2, 4, "ObjectAttributeReference", Text, true, 0),
    k(2, 5, "ObjectName", Text, false, 64),
    k(2, 7, "EditStatus", Text, false, 64),
    k(2, 8, "EditorialUpdate", Text, false, 0),
    k(2, 10, "Urgency", Text, false, 1),
    k(2, 12, "SubjectReference", Text, true, 0),
    k(2, 15, "Category", Text, false, 3),
    k(2, 20, "SupplementalCategories", Text, true, 32),
    k(2, 22, "FixtureIdentifier", Text, false, 32),
    k(2, 25, "Keywords", Text, true, 64),
    k(2, 26, "ContentLocationCode", Text, true, 0),
    k(2, 27, "ContentLocationName", Text, true, 0),
    k(2, 30, "ReleaseDate", Text, false, 0),
    k(2, 35, "ReleaseTime", Text, false, 0),
    k(2, 37, "ExpirationDate", Text, false, 0),
    k(2, 38, "ExpirationTime", Text, false, 0),
    k(2, 40, "SpecialInstructions", Text, false, 256),
    k(2, 42, "ActionAdvised", Text, false, 0),
    k(2, 45, "ReferenceService", Text, true, 0),
    k(2, 47, "ReferenceDate", Text, true, 0),
    k(2, 50, "ReferenceNumber", Text, true, 0),
    k(2, 55, "DateCreated", Text, false, 8),
    k(2, 60, "TimeCreated", Text, false, 11),
    k(2, 62, "DigitalCreationDate", Text, false, 8),
    k(2, 63, "DigitalCreationTime", Text, false, 11),
    k(2, 65, "OriginatingProgram", Text, false, 32),
    k(2, 70, "ProgramVersion", Text, false, 10),
    k(2, 75, "ObjectCycle", Text, false, 0),
    k(2, 80, "By-line", Text, true, 32),
    k(2, 85, "By-lineTitle", Text, true, 32),
    k(2, 90, "City", Text, false, 32),
    k(2, 92, "Sub-location", Text, false, 32),
    k(2, 95, "Province-State", Text, false, 32),
    k(2, 100, "Country-PrimaryLocationCode", Text, false, 3),
    k(2, 101, "Country-PrimaryLocationName", Text, false, 64),
    k(2, 103, "OriginalTransmissionReference", Text, false, 32),
    k(2, 105, "Headline", Text, false, 256),
    k(2, 110, "Credit", Text, false, 32),
    k(2, 115, "Source", Text, false, 32),
    k(2, 116, "CopyrightNotice", Text, false, 128),
    k(2, 118, "Contact", Text, true, 128),
    k(2, 120, "Caption-Abstract", Text, false, 2000),
    k(2, 121, "LocalCaption", Text, false, 0),
    k(2, 122, "Writer-Editor", Text, true, 32),
    k(2, 125, "RasterizedCaption", Binary, false, 0),
    k(2, 130, "ImageType", Text, false, 0),
    k(2, 131, "ImageOrientation", Text, false, 0),
    k(2, 135, "LanguageIdentifier", Text, false, 0),
    k(2, 184, "JobID", Text, false, 0),
    k(2, 185, "MasterDocumentID", Text, false, 0),
    k(2, 186, "ShortDocumentID", Text, false, 0),
    k(2, 187, "UniqueDocumentID", Text, false, 0),
    k(2, 188, "OwnerID", Text, false, 0),
    k(2, 200, "ObjectPreviewFileFormat", Short, false, 0),
    k(2, 201, "ObjectPreviewFileVersion", Short, false, 0),
    k(2, 202, "ObjectPreviewData", Binary, false, 0),
    k(2, 221, "Prefs", Text, false, 0),
    k(2, 225, "ClassifyState", Text, false, 0),
    k(2, 228, "SimilarityIndex", Text, false, 0),
    k(2, 230, "DocumentNotes", Text, false, 0),
    k(2, 231, "DocumentHistory", Text, false, 0),
    k(2, 232, "ExifCameraInfo", Text, false, 0),
    k(2, 255, "CatalogSets", Text, true, 0),
];

fn known(tag: u16) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.tag == tag)
}

/// The name of dataset `tag`, if silverfish knows it.
pub fn name(tag: u16) -> Option<&'static str> {
    known(tag).map(|k| k.name)
}

/// The dataset a name refers to, without regard to case.
pub fn find(name: &str) -> Option<u16> {
    KNOWN
        .iter()
        .find(|k| k.name.eq_ignore_ascii_case(name))
        .map(|k| k.tag)
}

/// The name to show for dataset `tag`: its name, or `record:dataset`.
pub fn label(tag: u16) -> String {
    name(tag)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}:{:03}", tag >> 8, tag & 0xFF))
}

/// One dataset as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dataset {
    /// `record << 8 | dataset`.
    pub tag: u16,
    /// Where its `0x1C` is in the block.
    pub offset: u32,
    /// The whole dataset as stored, marker and length included.
    pub stored: Vec<u8>,
    /// Its data.
    pub data: Vec<u8>,
}

/// A parsed IPTC block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Iptc {
    /// The datasets in stored order.
    pub datasets: Vec<Dataset>,
    /// What could not be read.
    pub problems: Vec<String>,
}

impl Iptc {
    /// Whether 1:90 says the text is UTF-8.
    pub fn utf8(&self) -> bool {
        self.datasets
            .iter()
            .any(|d| d.tag == CODED_CHARACTER_SET && d.data == UTF8)
    }
}

/// Parse an IPTC block. Zero bytes after the last dataset are padding, as
/// writers leave it; anything else that is not a dataset is a problem.
pub fn parse(block: &[u8]) -> Iptc {
    let mut iptc = Iptc {
        datasets: Vec::new(),
        problems: Vec::new(),
    };
    let mut at = 0usize;
    while at < block.len() {
        if block[at] != 0x1C {
            if block[at..].iter().any(|&b| b != 0) {
                iptc.problems.push(format!(
                    "IPTC: byte {at} is not the start of a dataset; the rest was not read"
                ));
            }
            break;
        }
        let Some(head) = block.get(at..at + 5) else {
            iptc.problems
                .push(format!("IPTC: the dataset at {at} is cut off"));
            break;
        };
        let (record, dataset) = (head[1], head[2]);
        let short = u16::from_be_bytes([head[3], head[4]]);
        // A length with its top bit set gives the size of the real length.
        let (len, data_at) = if short & 0x8000 == 0 {
            (usize::from(short), at + 5)
        } else {
            let size = usize::from(short & 0x7FFF);
            let Some(bytes) = block
                .get(at + 5..at + 5 + size)
                .filter(|_| (1..=4).contains(&size))
            else {
                iptc.problems.push(format!(
                    "IPTC: the dataset at {at} has an unreadable length"
                ));
                break;
            };
            let len = bytes.iter().fold(0usize, |n, &b| n << 8 | usize::from(b));
            (len, at + 5 + size)
        };
        let Some(data) = data_at
            .checked_add(len)
            .and_then(|end| block.get(data_at..end))
        else {
            iptc.problems.push(format!(
                "IPTC {record}:{dataset:03}: its {len}-byte value runs past the end of the block"
            ));
            break;
        };
        iptc.datasets.push(Dataset {
            tag: tag(record, dataset),
            offset: at as u32,
            stored: block[at..data_at + len].to_vec(),
            data: data.to_vec(),
        });
        at = data_at + len;
    }
    iptc
}

/// Windows-1252's characters for 0x80 to 0x9F, where it differs from
/// Latin-1; 0 where it has none.
const CP1252: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC,
    0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// Text in the block's character set: UTF-8 when 1:90 says so, else
/// Windows-1252, as ExifTool reads IPTC by default.
fn decode_text(data: &[u8], utf8: bool) -> String {
    if utf8 {
        return String::from_utf8_lossy(data).into_owned();
    }
    data.iter()
        .map(|&b| match b {
            0x80..=0x9F => char::from_u32(u32::from(CP1252[usize::from(b - 0x80)]))
                .filter(|_| CP1252[usize::from(b - 0x80)] != 0)
                .unwrap_or(char::from(b)),
            _ => char::from(b),
        })
        .collect()
}

/// `text` in Windows-1252, if every character has a byte there.
fn encode_cp1252(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|c| {
            let u = u32::from(c);
            if u < 0x80 || (0xA0..=0xFF).contains(&u) {
                return Some(u as u8);
            }
            CP1252
                .iter()
                .position(|&x| x != 0 && u32::from(x) == u)
                .map(|i| 0x80 + i as u8)
        })
        .collect()
}

/// A dataset's value, typed.
fn value(tag: u16, datasets: &[&Dataset], utf8: bool) -> Value {
    match known(tag).map_or(Kind::Text, |k| k.kind) {
        Kind::Short if datasets.iter().all(|d| d.data.len() == 2) => Value::Short(
            datasets
                .iter()
                .map(|d| u16::from_be_bytes([d.data[0], d.data[1]]))
                .collect(),
        ),
        Kind::Binary | Kind::Short => {
            Value::Undefined(datasets.iter().flat_map(|d| d.data.clone()).collect())
        }
        Kind::Text => Value::Ascii(
            datasets
                .iter()
                .map(|d| decode_text(&d.data, utf8))
                .collect(),
        ),
    }
}

/// How a value reads: dates and times as ExifTool shows them
/// (`2020:02:20`, `20:20:20+01:00`), lists joined with commas.
fn display(tag: u16, value: &Value) -> String {
    let Value::Ascii(items) = value else {
        return value.display();
    };
    if tag == CODED_CHARACTER_SET && items.len() == 1 && items[0].as_bytes() == UTF8 {
        return "UTF8".into();
    }
    let one = |s: &String| -> String {
        let b = s.as_bytes();
        let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
        if is_date(tag) && b.len() == 8 && digits(0..8) {
            return format!("{}:{}:{}", &s[0..4], &s[4..6], &s[6..8]);
        }
        if is_time(tag) && b.len() >= 6 && digits(0..6) {
            let zone = match &s[6..] {
                z if z.len() == 5 && (z.starts_with('+') || z.starts_with('-')) => {
                    format!("{}:{}", &z[..3], &z[3..])
                }
                z => z.to_string(),
            };
            return format!("{}:{}:{}{zone}", &s[0..2], &s[2..4], &s[4..6]);
        }
        s.clone()
    };
    items.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// 1:70 DateSent, 2:30 ReleaseDate, 2:37 ExpirationDate, 2:47
/// ReferenceDate, 2:55 DateCreated, 2:62 DigitalCreationDate.
fn is_date(t: u16) -> bool {
    [
        tag(1, 70),
        tag(2, 30),
        tag(2, 37),
        tag(2, 47),
        tag(2, 55),
        tag(2, 62),
    ]
    .contains(&t)
}

/// 1:80 TimeSent, 2:35 ReleaseTime, 2:38 ExpirationTime, 2:60
/// TimeCreated, 2:63 DigitalCreationTime.
fn is_time(t: u16) -> bool {
    [tag(1, 80), tag(2, 35), tag(2, 38), tag(2, 60), tag(2, 63)].contains(&t)
}

/// The IPTC section of a parsed block found in `source`.
pub fn section(iptc: &Iptc, source: &str) -> Section {
    let utf8 = iptc.utf8();
    let mut tags: Vec<u16> = Vec::new();
    for d in &iptc.datasets {
        if !tags.contains(&d.tag) {
            tags.push(d.tag);
        }
    }
    let entries = tags
        .into_iter()
        .map(|t| {
            let group: Vec<&Dataset> = iptc.datasets.iter().filter(|d| d.tag == t).collect();
            let value = value(t, &group, utf8);
            let (type_name, type_code) = match &value {
                Value::Short(_) => ("int16u", 3),
                Value::Ascii(_) => ("string", 2),
                _ => ("binary", 7),
            };
            Entry {
                tag: t,
                name: label(t),
                type_name,
                type_code,
                count: group.len() as u32,
                display: display(t, &value),
                value,
                offset: group[0].offset,
                raw: group.iter().flat_map(|d| d.stored.clone()).collect(),
            }
        })
        .collect();
    Section {
        name: "IPTC".into(),
        ifd: IfdKind::Iptc,
        source: source.into(),
        entries,
        problems: Vec::new(),
    }
}

/// A value for dataset `tag` from text, as a person writes it: a list
/// dataset (Keywords) takes values separated by commas, a date
/// `YYYY:MM:DD` (or `YYYYMMDD`), a time `HH:MM:SS` with an optional zone
/// `+HH:MM`. Only the application record's text datasets with a known
/// maximum length are written.
pub fn parse_value(tag: u16, text: &str) -> Result<Value> {
    let label = format!("IPTC:{}", label(tag));
    let bad = |why: String| Error::InvalidEdit(format!("{label}: {why}"));
    let k = known(tag)
        .filter(|k| k.max > 0)
        .ok_or_else(|| bad("silverfish does not write this dataset".into()))?;
    if text.chars().any(char::is_control) {
        return Err(bad("text cannot hold control characters".into()));
    }
    let items: Vec<String> = if k.list {
        text.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        vec![text.to_string()]
    };
    if items.is_empty() || items.iter().all(String::is_empty) {
        return Err(bad("needs a value".into()));
    }
    let items = items
        .into_iter()
        .map(|s| {
            if is_date(tag) {
                date(&s).ok_or_else(|| bad("write a date as YYYY:MM:DD".into()))
            } else if is_time(tag) {
                time(&s).ok_or_else(|| {
                    bad("write a time as HH:MM:SS, with a zone as HH:MM:SS+HH:MM".into())
                })
            } else {
                Ok(s)
            }
        })
        .collect::<Result<Vec<_>>>()?;
    for s in &items {
        if s.len() > k.max {
            return Err(bad(format!(
                "{:?} is {} bytes; IPTC allows {} here",
                s,
                s.len(),
                k.max
            )));
        }
    }
    Ok(Value::Ascii(items))
}

/// `YYYY:MM:DD` or `YYYYMMDD` as IPTC stores a date, `YYYYMMDD`, in range.
fn date(s: &str) -> Option<String> {
    let digits: String = s.chars().filter(|&c| c != ':' && c != '-').collect();
    let ok_shape = digits.len() == 8
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (s.len() == 8 || s.len() == 10);
    let n = |r: std::ops::Range<usize>| digits[r].parse::<u32>().ok();
    (ok_shape && (1..=12).contains(&n(4..6)?) && (1..=31).contains(&n(6..8)?)).then_some(digits)
}

/// `HH:MM:SS[+HH:MM]` as IPTC stores a time, `HHMMSS±HHMM`. A time with
/// no zone is stored without one.
fn time(s: &str) -> Option<String> {
    let (clock, zone) = match s.find(['+', '-']) {
        Some(i) => (&s[..i], Some((&s[i..i + 1], &s[i + 1..]))),
        None => (s, None),
    };
    let field = |t: &str, max: u32| -> Option<String> {
        let parts: Vec<&str> = t.split(':').collect();
        if !parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        let first: u32 = parts.first()?.parse().ok()?;
        let rest_ok = parts[1..]
            .iter()
            .all(|p| p.parse::<u32>().is_ok_and(|n| n < 60));
        (first < max && rest_ok).then(|| parts.concat())
    };
    let clock = field(clock, 24).filter(|c| c.len() == 6)?;
    let zone = match zone {
        Some((sign, z)) => format!("{sign}{}", field(z, 15).filter(|z| z.len() == 4)?),
        None => String::new(),
    };
    Some(clock + &zone)
}

/// One change to an IPTC block.
#[derive(Clone, Debug)]
pub(crate) enum Change {
    /// Every occurrence of the dataset is replaced by these values.
    Set(u16, Vec<String>),
    /// Every occurrence of the dataset is removed.
    Delete(u16),
}

/// `old` (the stored block, if any) with `changes` applied. Untouched
/// datasets keep their bytes and order; a set dataset takes the place of
/// its first occurrence, or the place its number gives among the rest.
/// Text is written in the block's character set; non-ASCII text in a block
/// that has none gains 1:90 UTF-8 when nothing in it says otherwise.
pub(crate) fn rewrite(old: Option<&[u8]>, changes: &[Change]) -> Result<Vec<u8>> {
    let parsed = old.map(parse).unwrap_or(Iptc {
        datasets: Vec::new(),
        problems: Vec::new(),
    });
    if let Some(problem) = parsed.problems.first() {
        return Err(Error::InvalidEdit(format!(
            "the IPTC is damaged ({problem}); silverfish does not edit it"
        )));
    }
    let mut utf8 = parsed.utf8();
    // (tag, stored bytes) in order.
    let mut out: Vec<(u16, Vec<u8>)> = parsed
        .datasets
        .iter()
        .map(|d| (d.tag, d.stored.clone()))
        .collect();
    let needs_utf8 = !utf8
        && changes.iter().any(|c| {
            matches!(c, Change::Set(_, items) if items.iter().any(|s| encode_cp1252(s).is_none()))
        });
    if needs_utf8 {
        let all_ascii = parsed
            .datasets
            .iter()
            .filter(|d| known(d.tag).is_none_or(|k| k.kind == Kind::Text))
            .all(|d| d.data.is_ascii());
        if !all_ascii {
            return Err(Error::InvalidEdit(
                "this IPTC is in Latin-1, which cannot hold the new text, and its other text is not plain ASCII; silverfish will not change its character set".into(),
            ));
        }
        out.push((CODED_CHARACTER_SET, dataset(CODED_CHARACTER_SET, UTF8)?));
        utf8 = true;
    }
    if old.is_none() || !out.iter().any(|(t, _)| *t == RECORD_VERSION) {
        // IIM requires the record version before any other application
        // dataset; version 4 is the current one.
        if changes.iter().any(|c| matches!(c, Change::Set(..))) {
            out.push((
                RECORD_VERSION,
                dataset(RECORD_VERSION, &4u16.to_be_bytes())?,
            ));
        }
    }
    for change in changes {
        match change {
            Change::Delete(tag) => out.retain(|(t, _)| t != tag),
            Change::Set(tag, items) => {
                let encoded = items
                    .iter()
                    .map(|s| {
                        let bytes = if utf8 {
                            s.as_bytes().to_vec()
                        } else {
                            encode_cp1252(s).expect("checked above")
                        };
                        dataset(*tag, &bytes)
                    })
                    .collect::<Result<Vec<_>>>()?;
                let first = out.iter().position(|(t, _)| t == tag);
                out.retain(|(t, _)| t != tag);
                let at = first
                    .unwrap_or_else(|| out.iter().position(|(t, _)| t > tag).unwrap_or(out.len()));
                for (i, bytes) in encoded.into_iter().enumerate() {
                    out.insert(at + i, (*tag, bytes));
                }
            }
        }
    }
    // Record 1 before record 2, each in place otherwise: a dataset only
    // added above is moved to its record's start if it landed after it.
    out.sort_by_key(|(t, _)| t >> 8);
    let version = out.iter().position(|(t, _)| *t == RECORD_VERSION);
    let record2 = out.iter().position(|(t, _)| t >> 8 == 2);
    if let (Some(v), Some(r)) = (version, record2) {
        if v > r {
            let item = out.remove(v);
            out.insert(r, item);
        }
    }
    // Only the record version left: nothing to keep.
    if out
        .iter()
        .all(|(t, _)| matches!(*t, RECORD_VERSION | CODED_CHARACTER_SET))
    {
        return Ok(Vec::new());
    }
    Ok(out.into_iter().flat_map(|(_, b)| b).collect())
}

/// One dataset's bytes.
fn dataset(tag: u16, data: &[u8]) -> Result<Vec<u8>> {
    let len = u16::try_from(data.len())
        .ok()
        .filter(|n| n & 0x8000 == 0)
        .ok_or_else(|| Error::InvalidEdit("an IPTC value over 32 KB is not written".into()))?;
    let mut out = vec![0x1C, (tag >> 8) as u8, tag as u8];
    out.extend(len.to_be_bytes());
    out.extend(data);
    Ok(out)
}

/// What `rewrite` stores for a value: text as it will read back.
pub(crate) fn items(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::Ascii(items) => Some(items.clone()),
        _ => None,
    }
}

/// Whether silverfish writes dataset `tag`.
pub fn writable(tag: u16) -> bool {
    known(tag).is_some_and(|k| k.max > 0)
}
