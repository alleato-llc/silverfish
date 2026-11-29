//! The container layer: the segments or chunks a file is made of, and what
//! each one carries.
//!
//! JPEG, PNG and WebP are walked by img-parts. A TIFF file has no container
//! beyond its header and the IFD chain, which belong to the IFD layer, so
//! only the header is listed here.

use img_parts::jpeg::Jpeg;
use img_parts::png::Png;
use img_parts::webp::WebP;
use img_parts::Bytes;
use serde::Serialize;

use crate::error::{Error, Result};
use crate::format::Format;

/// One segment or chunk of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContainerItem {
    /// Its name in the format: `APP1`, `eXIf`, `VP8X`, ...
    pub name: String,
    /// Its size in the file, headers included.
    pub bytes: u64,
    /// What it carries, when that is metadata silverfish knows: `Exif`,
    /// `XMP`, `ICC`, `IPTC`, `Text`. A `TIFF header` says its byte order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<String>,
}

/// A file's container, and the EXIF block in it if there is one.
pub(crate) struct Parsed {
    pub items: Vec<ContainerItem>,
    pub exif: Option<ExifBlock>,
}

/// A TIFF-structured EXIF block and the container item it came from.
pub(crate) struct ExifBlock {
    /// The item's name (`APP1`, `eXIf`, `EXIF`), or `file` for a TIFF file,
    /// which is its own block.
    pub source: String,
    pub bytes: Bytes,
}

/// The `Exif\0\0` header a JPEG's APP1 puts before the TIFF block. Some
/// writers put it in PNG's and WebP's chunks too, where it does not belong;
/// it is skipped wherever it is found.
const EXIF_HEADER: &[u8] = b"Exif\0\0";

/// Parse the container of `bytes`, already known to be `format`.
pub(crate) fn parse(format: Format, bytes: &[u8]) -> Result<Parsed> {
    let owned = Bytes::copy_from_slice(bytes);
    let malformed = |e: img_parts::Error| Error::Malformed(format!("{format}: {e}"));
    let block = |source: String, contents: &Bytes| ExifBlock {
        source,
        bytes: if contents.starts_with(EXIF_HEADER) {
            contents.slice(EXIF_HEADER.len()..)
        } else {
            contents.clone()
        },
    };
    match format {
        Format::Jpeg => {
            let jpeg = Jpeg::from_bytes(owned).map_err(malformed)?;
            // img-parts consumes SOI before it lists segments; it is part of
            // the file all the same.
            let soi = ContainerItem {
                name: "SOI".into(),
                bytes: 2,
                holds: None,
            };
            let items = std::iter::once(soi)
                .chain(jpeg.segments().iter().map(|s| ContainerItem {
                    name: jpeg_marker_name(s.marker()),
                    bytes: s.len_with_entropy() as u64,
                    holds: jpeg_holds(s.marker(), s.contents()).map(str::to_string),
                }))
                .collect();
            // The first Exif APP1 is the one readers use.
            let exif = jpeg
                .segments()
                .iter()
                .find(|s| s.marker() == 0xE1 && s.contents().starts_with(EXIF_HEADER))
                .map(|s| block("APP1".into(), s.contents()));
            Ok(Parsed { items, exif })
        }
        Format::Png => {
            let png = Png::from_bytes(owned).map_err(malformed)?;
            let items = png
                .chunks()
                .iter()
                .map(|c| ContainerItem {
                    name: fourcc(c.kind()),
                    bytes: c.len() as u64,
                    holds: png_holds(c.kind(), c.contents()).map(str::to_string),
                })
                .collect();
            let exif = png
                .chunk_by_type(*b"eXIf")
                .map(|c| block("eXIf".into(), c.contents()));
            Ok(Parsed { items, exif })
        }
        Format::WebP => {
            let webp = WebP::from_bytes(owned).map_err(malformed)?;
            let items = webp
                .chunks()
                .iter()
                .map(|c| ContainerItem {
                    name: fourcc(c.id()),
                    bytes: u64::from(c.len()),
                    holds: webp_holds(c.id()).map(str::to_string),
                })
                .collect();
            let exif = webp
                .chunk_by_id(*b"EXIF")
                .and_then(|c| c.content().data())
                .map(|data| block("EXIF".into(), data));
            Ok(Parsed { items, exif })
        }
        Format::Tiff => Ok(Parsed {
            items: vec![tiff_header(bytes)?],
            exif: Some(ExifBlock {
                source: "file".into(),
                bytes: Bytes::copy_from_slice(bytes),
            }),
        }),
    }
}

/// What to do with a JPEG's Exif APP1.
pub(crate) enum ExifChange {
    /// Leave it as it is.
    Keep,
    /// Put this TIFF block in it, adding the segment if there is none.
    Replace(Vec<u8>),
    /// Remove it.
    Remove,
}

/// The most a JPEG segment can hold: its length field is 16 bits and counts
/// itself.
const MAX_SEGMENT: usize = 65533;

/// Whether `strip all` keeps a JPEG segment: everything but the metadata.
/// JFIF (APP0), ICC and multi-picture data (APP2) and Adobe's colour
/// transform (APP14) stay, since decoders need them; every other APPn and
/// COM goes.
pub(crate) fn kept_by_strip_all(marker: u8) -> bool {
    !matches!(marker, 0xE1 | 0xE3..=0xED | 0xEF | 0xFE)
}

/// `bytes`, a JPEG, with its Exif APP1 changed as `change` says and, with
/// `strip_all`, every metadata segment removed. Every other segment is
/// carried over as it was.
pub(crate) fn jpeg_rebuilt(bytes: &[u8], change: ExifChange, strip_all: bool) -> Result<Vec<u8>> {
    let mut jpeg = Jpeg::from_bytes(Bytes::copy_from_slice(bytes))
        .map_err(|e| Error::Malformed(format!("JPEG: {e}")))?;
    let segments = jpeg.segments_mut();
    let is_exif = |s: &img_parts::jpeg::JpegSegment| {
        s.marker() == 0xE1 && s.contents().starts_with(EXIF_HEADER)
    };
    let at = segments.iter().position(is_exif);
    match change {
        ExifChange::Keep => {}
        ExifChange::Remove => {
            if let Some(at) = at {
                segments.remove(at);
            }
        }
        ExifChange::Replace(block) => {
            let mut contents = EXIF_HEADER.to_vec();
            contents.extend(block);
            if contents.len() > MAX_SEGMENT {
                return Err(Error::InvalidEdit(format!(
                    "the EXIF would grow to {} bytes, more than one JPEG segment holds ({MAX_SEGMENT})",
                    contents.len()
                )));
            }
            let segment =
                img_parts::jpeg::JpegSegment::new_with_contents(0xE1, Bytes::from(contents));
            match at {
                Some(at) => segments[at] = segment,
                // After JFIF's APP0 when there is one, else first: where
                // cameras and readers expect it.
                None => {
                    let at = segments.iter().take_while(|s| s.marker() == 0xE0).count();
                    segments.insert(at, segment);
                }
            }
        }
    }
    if strip_all {
        let keep_exif = segments.iter().position(is_exif);
        let mut i = 0;
        segments.retain(|s| {
            let keep = kept_by_strip_all(s.marker()) || Some(i) == keep_exif;
            i += 1;
            keep
        });
    }
    Ok(jpeg.encoder().bytes().to_vec())
}

/// Every JPEG segment of `bytes` as written in the file, SOS with its
/// scan; for checking that an edit left the others alone.
pub(crate) fn jpeg_segments(bytes: &[u8]) -> Result<Vec<(u8, Vec<u8>)>> {
    let jpeg = Jpeg::from_bytes(Bytes::copy_from_slice(bytes))
        .map_err(|e| Error::Malformed(format!("JPEG: {e}")))?;
    Ok(jpeg
        .segments()
        .iter()
        .map(|s| (s.marker(), s.clone().encoder().bytes().to_vec()))
        .collect())
}

/// Bytes of a `len`-byte file of `format` that no listed item accounts
/// for. Zero for a file the container parser walked completely; more where
/// it skipped bytes it could not place.
pub(crate) fn unaccounted(format: Format, len: u64, items: &[ContainerItem]) -> u64 {
    // The parts of a file that are not items: PNG's signature, RIFF's own
    // header. (JPEG's SOI is listed as an item.)
    let header = match format {
        Format::Png => 8,
        Format::WebP => 12,
        Format::Jpeg | Format::Tiff => 0,
    };
    if format == Format::Tiff {
        // A TIFF file's IFDs and image data are not container items.
        return 0;
    }
    let listed: u64 = items.iter().map(|item| item.bytes).sum();
    len.saturating_sub(listed + header)
}

/// The file rebuilt from its parsed container with nothing changed: the
/// first half of saving, and what the no-op round trip checks. A TIFF file
/// has no container apart from its IFDs, so its bytes come back as they are.
pub(crate) fn reassemble(format: Format, bytes: &[u8]) -> Result<Vec<u8>> {
    let owned = Bytes::copy_from_slice(bytes);
    let malformed = |e: img_parts::Error| Error::Malformed(format!("{format}: {e}"));
    Ok(match format {
        Format::Jpeg => Jpeg::from_bytes(owned)
            .map_err(malformed)?
            .encoder()
            .bytes()
            .to_vec(),
        Format::Png => Png::from_bytes(owned)
            .map_err(malformed)?
            .encoder()
            .bytes()
            .to_vec(),
        Format::WebP => WebP::from_bytes(owned)
            .map_err(malformed)?
            .encoder()
            .bytes()
            .to_vec(),
        Format::Tiff => bytes.to_vec(),
    })
}

/// A TIFF file's header: its byte order and where the first IFD is, which
/// must lie inside the file.
fn tiff_header(bytes: &[u8]) -> Result<ContainerItem> {
    let malformed = |why: &str| Error::Malformed(format!("TIFF: {why}"));
    let header = bytes
        .get(..8)
        .ok_or_else(|| malformed("shorter than its 8-byte header"))?;
    let (order, first) = match &header[..2] {
        b"II" => (
            "little-endian",
            u32::from_le_bytes(header[4..8].try_into().unwrap()),
        ),
        b"MM" => (
            "big-endian",
            u32::from_be_bytes(header[4..8].try_into().unwrap()),
        ),
        _ => return Err(malformed("unknown byte order")),
    };
    // An IFD is at least its entry count, so it cannot start in the header
    // or in the last byte.
    if first < 8 || u64::from(first) + 2 > bytes.len() as u64 {
        return Err(malformed("the first IFD lies outside the file"));
    }
    Ok(ContainerItem {
        name: "header".to_string(),
        bytes: 8,
        holds: Some(format!("TIFF header, {order}")),
    })
}

/// A four-character code as text, with anything unprintable escaped: the
/// code comes from the file and is shown to people.
fn fourcc(code: [u8; 4]) -> String {
    code.iter()
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                char::from(b).to_string()
            } else {
                format!("\\x{b:02x}")
            }
        })
        .collect()
}

fn jpeg_marker_name(marker: u8) -> String {
    match marker {
        0xD8 => "SOI".into(),
        0xD9 => "EOI".into(),
        0xDA => "SOS".into(),
        0xDB => "DQT".into(),
        0xC4 => "DHT".into(),
        0xDD => "DRI".into(),
        0xFE => "COM".into(),
        0xC0..=0xCF if marker != 0xC4 && marker != 0xC8 && marker != 0xCC => {
            format!("SOF{}", marker - 0xC0)
        }
        0xE0..=0xEF => format!("APP{}", marker - 0xE0),
        other => format!("0x{other:02X}"),
    }
}

fn jpeg_holds(marker: u8, contents: &[u8]) -> Option<&'static str> {
    match marker {
        0xE1 if contents.starts_with(b"Exif\0\0") => Some("Exif"),
        0xE1 if contents.starts_with(b"http://ns.adobe.com/xap/1.0/\0") => Some("XMP"),
        0xE1 if contents.starts_with(b"http://ns.adobe.com/xmp/extension/\0") => {
            Some("Extended XMP")
        }
        0xE2 if contents.starts_with(b"ICC_PROFILE\0") => Some("ICC"),
        0xED if contents.starts_with(b"Photoshop 3.0\0") => Some("IPTC"),
        0xFE => Some("Text"),
        _ => None,
    }
}

fn png_holds(kind: [u8; 4], contents: &[u8]) -> Option<&'static str> {
    match &kind {
        b"eXIf" => Some("Exif"),
        b"iCCP" => Some("ICC"),
        b"iTXt" if contents.starts_with(b"XML:com.adobe.xmp\0") => Some("XMP"),
        b"tEXt" | b"zTXt" | b"iTXt" => Some("Text"),
        _ => None,
    }
}

fn webp_holds(id: [u8; 4]) -> Option<&'static str> {
    match &id {
        b"EXIF" => Some("Exif"),
        b"XMP " => Some("XMP"),
        b"ICCP" => Some("ICC"),
        _ => None,
    }
}
