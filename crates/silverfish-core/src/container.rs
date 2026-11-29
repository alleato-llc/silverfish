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

/// The container items of `bytes`, already known to be `format`.
pub fn items(format: Format, bytes: &[u8]) -> Result<Vec<ContainerItem>> {
    let owned = Bytes::copy_from_slice(bytes);
    let malformed = |e: img_parts::Error| Error::Malformed(format!("{format}: {e}"));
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
            Ok(std::iter::once(soi)
                .chain(jpeg.segments().iter().map(|s| ContainerItem {
                    name: jpeg_marker_name(s.marker()),
                    bytes: s.len_with_entropy() as u64,
                    holds: jpeg_holds(s.marker(), s.contents()).map(str::to_string),
                }))
                .collect())
        }
        Format::Png => Ok(Png::from_bytes(owned)
            .map_err(malformed)?
            .chunks()
            .iter()
            .map(|c| ContainerItem {
                name: fourcc(c.kind()),
                bytes: c.len() as u64,
                holds: png_holds(c.kind(), c.contents()).map(str::to_string),
            })
            .collect()),
        Format::WebP => Ok(WebP::from_bytes(owned)
            .map_err(malformed)?
            .chunks()
            .iter()
            .map(|c| ContainerItem {
                name: fourcc(c.id()),
                bytes: u64::from(c.len()),
                holds: webp_holds(c.id()).map(str::to_string),
            })
            .collect()),
        Format::Tiff => tiff_header(bytes).map(|item| vec![item]),
    }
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
