//! Edits: what a person asks to change, checked before anything is touched.
//!
//! An edit names a tag ([`TagRef`]) and, to set it, gives text that is
//! turned into a typed [`Value`] here, validated on the way in: the EXIF
//! date format, number ranges, no control characters. A tag keeps the type
//! the file stores it with; a tag the file does not have yet gets the type
//! [`tags::default_type`] gives it, and silverfish refuses to invent one.

use serde::Serialize;

use crate::doc::MetadataDoc;
use crate::error::{Error, Result};
use crate::tags;
use crate::tiff::{IfdKind, POINTERS};
use crate::value::{type_name, Value};

/// One change to make.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Give a tag this value, adding it if the file does not have it.
    Set {
        /// Which IFD.
        ifd: IfdKind,
        /// Which tag.
        tag: u16,
        /// The new value.
        value: Value,
    },
    /// Remove a tag.
    Delete {
        /// Which IFD.
        ifd: IfdKind,
        /// Which tag.
        tag: u16,
    },
    /// Remove a whole group of metadata.
    Strip(Preset),
}

/// What `strip` removes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// The GPS IFD: where the photo was taken.
    Gps,
    /// Serial numbers and the owner's name: `CameraOwnerName`,
    /// `BodySerialNumber`, `LensSerialNumber`. A MakerNote can hold serials
    /// too, which this cannot reach; `All` removes those.
    Serials,
    /// Every metadata segment: EXIF (MakerNotes included), XMP, IPTC,
    /// comments, and application segments silverfish does not know (a
    /// katydid note among them). Kept: JFIF (APP0), ICC profiles and
    /// multi-picture data (APP2), and Adobe's colour transform (APP14),
    /// which decoders need to show the image correctly.
    All,
}

impl Preset {
    /// Every preset.
    pub const ALL: [Preset; 3] = [Preset::Gps, Preset::Serials, Preset::All];

    /// The name used on the command line.
    pub fn id(self) -> &'static str {
        match self {
            Preset::Gps => "gps",
            Preset::Serials => "serials",
            Preset::All => "all",
        }
    }

    /// Parse a command-line name.
    pub fn parse(s: &str) -> Option<Preset> {
        Preset::ALL
            .into_iter()
            .find(|p| p.id().eq_ignore_ascii_case(s))
    }

    /// The Exif tags `Serials` removes.
    pub const SERIAL_TAGS: [u16; 3] = [0xA430, 0xA431, 0xA435];
}

/// A tag as a person names it: `Exif:DateTimeOriginal`, `GPS:0x0002`, or a
/// bare name like `Artist` when only one IFD has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagRef {
    /// Which IFD.
    pub ifd: IfdKind,
    /// Which tag.
    pub tag: u16,
}

impl TagRef {
    /// Parse a tag reference.
    pub fn parse(text: &str) -> Result<TagRef> {
        let bad = |why: String| Error::InvalidEdit(why);
        let (section, name) = match text.split_once(':') {
            Some((section, name)) => (Some(section.trim()), name.trim()),
            None => (None, text.trim()),
        };
        if let Some(s) =
            section.filter(|s| matches!(s.to_ascii_lowercase().as_str(), "canon" | "makernote"))
        {
            return Err(bad(format!(
                "{s} values are read from the MakerNote and are read only: silverfish keeps the MakerNote byte for byte"
            )));
        }
        if section.is_some_and(|s| s.to_ascii_lowercase().starts_with("xmp")) {
            return Err(bad(
                "XMP is read only for now: silverfish shows it but does not write it yet".into(),
            ));
        }
        let ifd = section
            .map(|s| {
                section_ifd(s).ok_or_else(|| {
                    bad(format!(
                        "{s:?} is not a section: use TIFF, Exif, GPS, Interop, Thumbnail or IPTC"
                    ))
                })
            })
            .transpose()?;
        if let Some(hex) = name.strip_prefix("0x").or_else(|| name.strip_prefix("0X")) {
            let tag = u16::from_str_radix(hex, 16)
                .map_err(|_| bad(format!("{name:?} is not a tag number")))?;
            let ifd = ifd
                .ok_or_else(|| bad(format!("say which section {name} is in, as in Exif:{name}")))?;
            return Ok(TagRef { ifd, tag });
        }
        let found = tags::find(name);
        let candidates: Vec<(IfdKind, u16)> = match ifd {
            // The thumbnail's IFD uses the TIFF names.
            Some(IfdKind::Ifd1) => found
                .iter()
                .filter(|(k, _)| *k == IfdKind::Ifd0)
                .map(|&(_, t)| (IfdKind::Ifd1, t))
                .collect(),
            Some(ifd) => found.into_iter().filter(|(k, _)| *k == ifd).collect(),
            None => found,
        };
        match candidates[..] {
            [(ifd, tag)] => Ok(TagRef { ifd, tag }),
            [] => Err(bad(format!("{text:?} is not a tag silverfish knows"))),
            _ => Err(bad(format!(
                "{name} is in more than one section; say which, as in Exif:{name}"
            ))),
        }
    }

    /// How the tag is shown: `Exif:DateTimeOriginal`.
    pub fn label(self) -> String {
        format!(
            "{}:{}",
            section_label(self.ifd),
            tags::label(self.ifd, self.tag)
        )
    }

    /// Whether the tag is an IFD pointer: structure that silverfish keeps
    /// right itself, not a value a person edits.
    pub fn is_pointer(self) -> bool {
        POINTERS
            .iter()
            .any(|&(from, tag, _)| from == self.ifd && tag == self.tag)
    }
}

/// The section names a person can use, and the IFD each means.
fn section_ifd(name: &str) -> Option<IfdKind> {
    match name.to_ascii_lowercase().as_str() {
        "tiff" | "ifd0" => Some(IfdKind::Ifd0),
        "thumbnail" | "ifd1" => Some(IfdKind::Ifd1),
        "exif" => Some(IfdKind::Exif),
        "gps" => Some(IfdKind::Gps),
        "interop" | "interoperability" => Some(IfdKind::Interop),
        "iptc" => Some(IfdKind::Iptc),
        // Maker sections are read, never written.
        "canon" | "makernote" => None,
        _ => None,
    }
}

/// The name of an IFD's section in tag references.
pub fn section_label(ifd: IfdKind) -> &'static str {
    match ifd {
        IfdKind::Ifd0 => "TIFF",
        IfdKind::Ifd1 => "Thumbnail",
        IfdKind::Exif => "Exif",
        IfdKind::Gps => "GPS",
        IfdKind::Interop => "Interop",
        IfdKind::MakerNote => "MakerNote",
        IfdKind::Iptc => "IPTC",
        IfdKind::Xmp => "XMP",
    }
}

/// `TAG=VALUE` as a person writes it, turned into a [`Op::Set`] for `doc`:
/// the value takes the type the file stores the tag with.
pub fn parse_assignment(doc: &MetadataDoc, text: &str) -> Result<Op> {
    let (tag, value) = text
        .split_once('=')
        .ok_or_else(|| Error::InvalidEdit(format!("{text:?} is not TAG=VALUE")))?;
    let tag = TagRef::parse(tag)?;
    let stored = doc
        .sections
        .iter()
        .filter(|s| s.ifd == tag.ifd)
        .flat_map(|s| &s.entries)
        .find(|e| e.tag == tag.tag);
    let value = parse_value(tag, value, stored.map(|e| (e.type_code(), e.count)))?;
    Ok(Op::Set {
        ifd: tag.ifd,
        tag: tag.tag,
        value,
    })
}

/// A value for `tag` from text. `stored` is the type and count the file
/// already has for it, which the new value keeps.
pub fn parse_value(tag: TagRef, text: &str, stored: Option<(u16, u32)>) -> Result<Value> {
    if tag.ifd == IfdKind::Iptc {
        return crate::iptc::parse_value(tag.tag, text);
    }
    let label = tag.label();
    let bad = |why: String| Error::InvalidEdit(format!("{label}: {why}"));
    if tag.is_pointer() {
        return Err(bad(
            "is an IFD pointer, which silverfish keeps right itself".into(),
        ));
    }
    let type_code = stored
        .map(|(t, _)| t)
        .or_else(|| tags::default_type(tag.ifd, tag.tag))
        .ok_or_else(|| {
            bad("the file does not have it, and silverfish does not know its type".into())
        })?;
    let items = || text.split([' ', ',']).filter(|s| !s.is_empty());
    let value = match type_code {
        2 => {
            if text.chars().any(char::is_control) {
                return Err(bad("text cannot hold control characters".into()));
            }
            if tags::is_date_time(tag.ifd, tag.tag) {
                check_date_time(text).map_err(|why| bad(why.into()))?;
            }
            Value::Ascii(vec![text.to_string()])
        }
        7 => {
            if !text.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
                return Err(bad("only printable ASCII can be written here".into()));
            }
            Value::Undefined(text.as_bytes().to_vec())
        }
        1 => Value::Byte(integers(items(), &bad)?),
        3 => Value::Short(integers(items(), &bad)?),
        4 => Value::Long(integers(items(), &bad)?),
        6 => Value::SByte(integers(items(), &bad)?),
        8 => Value::SShort(integers(items(), &bad)?),
        9 => Value::SLong(integers(items(), &bad)?),
        5 => Value::Rational(
            items()
                .map(|t| {
                    let (n, d) =
                        rational(t).ok_or_else(|| bad(format!("{t:?} is not a number")))?;
                    let n = u32::try_from(n).map_err(|_| bad(format!("{t} is out of range")))?;
                    Ok((n, d))
                })
                .collect::<Result<_>>()?,
        ),
        10 => Value::SRational(
            items()
                .map(|t| {
                    let (n, d) =
                        rational(t).ok_or_else(|| bad(format!("{t:?} is not a number")))?;
                    let n = i32::try_from(n).map_err(|_| bad(format!("{t} is out of range")))?;
                    let d = i32::try_from(d).map_err(|_| bad(format!("{t} is out of range")))?;
                    Ok((n, d))
                })
                .collect::<Result<_>>()?,
        ),
        other => {
            return Err(bad(format!(
                "silverfish does not write {} values",
                type_name(other)
            )))
        }
    };
    // Numbers keep the count the file stores: a GPS coordinate is three.
    if let (Some((_, count)), false) = (stored, matches!(type_code, 2 | 7)) {
        let given = value.len();
        if given != count as usize {
            return Err(bad(format!("takes {count} values, not {given}")));
        }
    }
    if value.is_empty() {
        return Err(bad("needs a value".into()));
    }
    Ok(value)
}

fn integers<T: TryFrom<i64>>(
    items: impl Iterator<Item = impl AsRef<str>>,
    bad: &impl Fn(String) -> Error,
) -> Result<Vec<T>> {
    items
        .map(|t| {
            let t = t.as_ref();
            let n: i64 = t
                .parse()
                .map_err(|_| bad(format!("{t:?} is not a whole number")))?;
            T::try_from(n).map_err(|_| bad(format!("{t} is out of range")))
        })
        .collect()
}

/// `n/d`, or a decimal as the smallest exact fraction with a power of ten
/// below it (`2.8` is 28/10, reduced to 14/5). Up to six decimal places.
fn rational(text: &str) -> Option<(i64, u32)> {
    if let Some((n, d)) = text.split_once('/') {
        let d: u32 = d.parse().ok()?;
        return (d != 0).then_some((n.parse().ok()?, d));
    }
    let (whole, frac) = text.split_once('.').unwrap_or((text, ""));
    if frac.len() > 6 || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let scale = 10u32.pow(frac.len() as u32);
    let negative = whole.starts_with('-');
    let whole: i64 = whole.parse().ok()?;
    let frac: i64 = if frac.is_empty() {
        0
    } else {
        frac.parse().ok()?
    };
    let n = whole.checked_mul(i64::from(scale))? + if negative { -frac } else { frac };
    let g = gcd(n.unsigned_abs(), u64::from(scale)).max(1);
    Some((n / g as i64, (u64::from(scale) / g) as u32))
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// EXIF's date and time: `YYYY:MM:DD HH:MM:SS`, every field in range.
fn check_date_time(text: &str) -> std::result::Result<(), &'static str> {
    const FORMAT: &str = "write it as YYYY:MM:DD HH:MM:SS";
    let b = text.as_bytes();
    let shape = b.len() == 19
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 | 13 | 16 => *c == b':',
            10 => *c == b' ',
            _ => c.is_ascii_digit(),
        });
    if !shape {
        return Err(FORMAT);
    }
    let n = |r: std::ops::Range<usize>| text[r].parse::<u32>().unwrap();
    let ok = (1..=12).contains(&n(5..7))
        && (1..=31).contains(&n(8..10))
        && n(11..13) < 24
        && n(14..16) < 60
        && n(17..19) < 60;
    if ok {
        Ok(())
    } else {
        Err("a field is out of range (month 1-12, day 1-31, hour 0-23, minute and second 0-59)")
    }
}
