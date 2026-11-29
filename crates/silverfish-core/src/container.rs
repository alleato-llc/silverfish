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
use crate::photoshop;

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

/// `bytes`, of `format`, with its EXIF changed as `change` says and, with
/// `strip_all`, its metadata removed. Every other segment or chunk is
/// carried over as it was, where it was.
pub(crate) fn rebuilt(
    format: Format,
    bytes: &[u8],
    change: ExifChange,
    strip_all: bool,
) -> Result<Vec<u8>> {
    match format {
        Format::Jpeg => jpeg_rebuilt(bytes, change, strip_all),
        Format::Png => png_rebuilt(bytes, change, strip_all),
        Format::WebP => webp_rebuilt(bytes, change, strip_all),
        // A TIFF file's EXIF block is the file: the edited block is the
        // edited file, and there is no segment to remove.
        Format::Tiff => match change {
            ExifChange::Keep => Ok(bytes.to_vec()),
            ExifChange::Replace(block) => Ok(block),
            ExifChange::Remove => Err(Error::InvalidEdit(
                "a TIFF file's EXIF is the file; strip all removes its tags instead".into(),
            )),
        },
    }
}

/// The contents for a rebuilt EXIF chunk: `block`, behind the `Exif\0\0`
/// header only if the chunk had one before, so nothing changes but what
/// was asked.
fn chunk_contents(previous: Option<&Bytes>, block: Vec<u8>) -> Bytes {
    match previous {
        Some(old) if old.starts_with(EXIF_HEADER) => {
            let mut contents = EXIF_HEADER.to_vec();
            contents.extend(block);
            Bytes::from(contents)
        }
        _ => Bytes::from(block),
    }
}

/// PNG chunks `strip all` keeps: the critical ones, and the ancillary ones
/// a decoder needs to show the image as it was (colour, transparency,
/// physical size, animation). Every other chunk is metadata or unknown, and
/// goes: `eXIf`, the text chunks (XMP among them), `tIME`, and private
/// chunks such as katydid's `ktYd`.
pub(crate) fn png_kept_by_strip_all(kind: [u8; 4]) -> bool {
    kind[0].is_ascii_uppercase()
        || matches!(
            &kind,
            b"tRNS"
                | b"gAMA"
                | b"cHRM"
                | b"sRGB"
                | b"iCCP"
                | b"sBIT"
                | b"bKGD"
                | b"pHYs"
                | b"sPLT"
                | b"hIST"
                | b"cICP"
                | b"mDCV"
                | b"cLLI"
                | b"acTL"
                | b"fcTL"
                | b"fdAT"
        )
}

fn png_rebuilt(bytes: &[u8], change: ExifChange, strip_all: bool) -> Result<Vec<u8>> {
    use img_parts::png::PngChunk;
    let mut png = Png::from_bytes(Bytes::copy_from_slice(bytes))
        .map_err(|e| Error::Malformed(format!("PNG: {e}")))?;
    let chunks = png.chunks_mut();
    let at = chunks.iter().position(|c| c.kind() == *b"eXIf");
    match change {
        ExifChange::Keep => {}
        ExifChange::Remove => {
            if let Some(at) = at {
                chunks.remove(at);
            }
        }
        ExifChange::Replace(block) => {
            let previous = at.map(|i| chunks[i].contents().clone());
            let chunk = PngChunk::new(*b"eXIf", chunk_contents(previous.as_ref(), block));
            match at {
                Some(at) => chunks[at] = chunk,
                // Right after IHDR: eXIf must come before the image data.
                None => chunks.insert(chunks.len().min(1), chunk),
            }
        }
    }
    if strip_all {
        chunks.retain(|c| c.kind() == *b"eXIf" || png_kept_by_strip_all(c.kind()));
    }
    Ok(png.encoder().bytes().to_vec())
}

/// WebP chunks `strip all` keeps: the image, its alpha, animation and
/// colour profile, and the VP8X header. EXIF, XMP and unknown chunks (a
/// katydid note among them) go.
pub(crate) fn webp_kept_by_strip_all(id: [u8; 4]) -> bool {
    matches!(
        &id,
        b"VP8X" | b"VP8 " | b"VP8L" | b"ALPH" | b"ANIM" | b"ANMF" | b"ICCP"
    )
}

/// VP8X flag bits.
const VP8X_ALPHA: u8 = 0x10;
const VP8X_EXIF: u8 = 0x08;
const VP8X_XMP: u8 = 0x04;

fn webp_rebuilt(bytes: &[u8], change: ExifChange, strip_all: bool) -> Result<Vec<u8>> {
    use img_parts::riff::{RiffChunk, RiffContent};
    let malformed = |why: &str| Error::Malformed(format!("WebP: {why}"));
    let mut webp =
        WebP::from_bytes(Bytes::copy_from_slice(bytes)).map_err(|e| malformed(&e.to_string()))?;
    let dimensions = webp.dimensions();
    let chunks = webp.chunks_mut();
    let at = chunks.iter().position(|c| c.id() == *b"EXIF");
    match change {
        ExifChange::Keep => {}
        ExifChange::Remove => {
            if let Some(at) = at {
                chunks.remove(at);
            }
        }
        ExifChange::Replace(block) => {
            let previous = at.and_then(|i| chunks[i].content().data().cloned());
            let chunk = RiffChunk::new(
                *b"EXIF",
                RiffContent::Data(chunk_contents(previous.as_ref(), block)),
            );
            match at {
                Some(at) => chunks[at] = chunk,
                // After the image data, before XMP and anything unknown:
                // the order the WebP specification gives.
                None => {
                    let after_image = chunks
                        .iter()
                        .rposition(|c| matches!(&c.id(), b"VP8 " | b"VP8L" | b"ALPH" | b"ANMF"))
                        .map_or(chunks.len(), |i| i + 1);
                    chunks.insert(after_image, chunk);
                }
            }
        }
    }
    if strip_all {
        chunks.retain(|c| webp_kept_by_strip_all(c.id()));
    }

    webp_fix_vp8x(chunks, dimensions)?;
    Ok(webp.encoder().bytes().to_vec())
}

/// A WebP's VP8X header made to fit its chunks: there must be one if any
/// chunk needs the extended format, and its EXIF and XMP flags must say
/// which of those it has. `dimensions` is the image's size, for a header
/// made new.
fn webp_fix_vp8x(
    chunks: &mut Vec<img_parts::riff::RiffChunk>,
    dimensions: Option<(u32, u32)>,
) -> Result<()> {
    use img_parts::riff::{RiffChunk, RiffContent};
    let malformed = |why: &str| Error::Malformed(format!("WebP: {why}"));
    let has = |id: &[u8; 4]| chunks.iter().any(|c| c.id() == *id);
    let (exif, xmp) = (has(b"EXIF"), has(b"XMP "));
    match chunks.iter().position(|c| c.id() == *b"VP8X") {
        Some(i) => {
            let Some(data) = chunks[i].content().data() else {
                return Err(malformed("its VP8X chunk is not data"));
            };
            let mut header = data.to_vec();
            if header.len() < 10 {
                return Err(malformed("its VP8X chunk is too short"));
            }
            header[0] = (header[0] & !(VP8X_EXIF | VP8X_XMP))
                | if exif { VP8X_EXIF } else { 0 }
                | if xmp { VP8X_XMP } else { 0 };
            chunks[i] = RiffChunk::new(*b"VP8X", RiffContent::Data(Bytes::from(header)));
        }
        None if exif || xmp => {
            // A simple WebP gaining metadata becomes extended. The canvas is
            // the image's size, and alpha is flagged if the image has it.
            let (w, h) = dimensions.ok_or_else(|| malformed("its size cannot be read"))?;
            let alpha = chunks.iter().any(|c| {
                c.id() == *b"ALPH"
                    || (c.id() == *b"VP8L" && c.content().data().is_some_and(|d| vp8l_has_alpha(d)))
            });
            let mut header = vec![
                if exif { VP8X_EXIF } else { 0 }
                    | if xmp { VP8X_XMP } else { 0 }
                    | if alpha { VP8X_ALPHA } else { 0 },
                0,
                0,
                0,
            ];
            header.extend(&(w - 1).to_le_bytes()[..3]);
            header.extend(&(h - 1).to_le_bytes()[..3]);
            chunks.insert(
                0,
                RiffChunk::new(*b"VP8X", RiffContent::Data(Bytes::from(header))),
            );
        }
        None => {}
    }
    Ok(())
}

/// The `alpha_is_used` bit of a VP8L bitstream: after its signature byte,
/// 14 bits of width and 14 of height.
fn vp8l_has_alpha(data: &[u8]) -> bool {
    data.get(1..5)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()) >> 28 & 1 == 1)
        .unwrap_or(false)
}

/// A WebP's VP8X header, if it has one.
pub(crate) fn webp_vp8x(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let webp = WebP::from_bytes(Bytes::copy_from_slice(bytes))
        .map_err(|e| Error::Malformed(format!("WebP: {e}")))?;
    Ok(webp
        .chunk_by_id(*b"VP8X")
        .and_then(|c| c.content().data().map(|d| d.to_vec())))
}

/// Every segment or chunk of `bytes` as written, apart from the EXIF one
/// (and a WebP's VP8X header, which is checked on its own), and with
/// `strip`, apart from what `strip all` removes, and with `iptc`, apart from
/// a JPEG's Photoshop APP13 (whose other resources are checked on their
/// own), and with `xmp`, apart from the XMP packet's segment or chunk
/// (whose untouched properties are checked on their own): what an edit
/// must leave byte for byte.
pub(crate) fn untouched(
    format: Format,
    bytes: &[u8],
    strip: bool,
    iptc: bool,
    xmp: bool,
) -> Result<Vec<Vec<u8>>> {
    let owned = Bytes::copy_from_slice(bytes);
    let malformed = |e: img_parts::Error| Error::Malformed(format!("{format}: {e}"));
    Ok(match format {
        Format::Jpeg => Jpeg::from_bytes(owned)
            .map_err(malformed)?
            .segments()
            .iter()
            .filter(|s| !(s.marker() == 0xE1 && s.contents().starts_with(EXIF_HEADER)))
            .filter(|s| {
                !(iptc && s.marker() == 0xED && s.contents().starts_with(photoshop::HEADER))
            })
            .filter(|s| !(xmp && s.marker() == 0xE1 && s.contents().starts_with(XMP_HEADER)))
            .filter(|s| !strip || kept_by_strip_all(s.marker()))
            .map(|s| s.clone().encoder().bytes().to_vec())
            .collect(),
        Format::Png => Png::from_bytes(owned)
            .map_err(malformed)?
            .chunks()
            .iter()
            .filter(|c| c.kind() != *b"eXIf")
            .filter(|c| !(xmp && c.kind() == *b"iTXt" && c.contents().starts_with(XMP_KEYWORD)))
            .filter(|c| !strip || png_kept_by_strip_all(c.kind()))
            .map(|c| c.clone().encoder().bytes().to_vec())
            .collect(),
        Format::WebP => WebP::from_bytes(owned)
            .map_err(malformed)?
            .chunks()
            .iter()
            .filter(|c| c.id() != *b"EXIF" && c.id() != *b"VP8X")
            .filter(|c| !(xmp && c.id() == *b"XMP "))
            .filter(|c| !strip || webp_kept_by_strip_all(c.id()))
            .map(|c| c.clone().encoder().bytes().to_vec())
            .collect(),
        Format::Tiff => Vec::new(),
    })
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

/// A file's IPTC block: where it was found, its bytes (none when the
/// resources holding it could not be read), and what got in the way.
pub(crate) struct IptcBlock {
    pub source: String,
    pub bytes: Option<Vec<u8>>,
    pub problems: Vec<String>,
}

/// The Photoshop APP13 segments of a JPEG, as their resources' bytes after
/// the header.
fn jpeg_photoshop(bytes: &[u8]) -> Result<Vec<Bytes>> {
    let jpeg = Jpeg::from_bytes(Bytes::copy_from_slice(bytes))
        .map_err(|e| Error::Malformed(format!("JPEG: {e}")))?;
    Ok(jpeg
        .segments()
        .iter()
        .filter(|s| s.marker() == 0xED && s.contents().starts_with(photoshop::HEADER))
        .map(|s| s.contents().slice(photoshop::HEADER.len()..))
        .collect())
}

/// A JPEG's IPTC, from the IPTC resource of its Photoshop APP13. Only one
/// such segment is read; a file with more is read from the first and
/// reported, since its resources may be split across them.
pub(crate) fn jpeg_iptc(bytes: &[u8]) -> Result<Option<IptcBlock>> {
    let segments = jpeg_photoshop(bytes)?;
    let Some(first) = segments.first() else {
        return Ok(None);
    };
    let mut problems = Vec::new();
    if segments.len() > 1 {
        problems.push(format!(
            "the Photoshop resources are split across {} APP13 segments; only the first is read, and the IPTC is not edited",
            segments.len()
        ));
    }
    let bytes = match photoshop::parse(first) {
        Ok(resources) => {
            let iptc = resources.iter().find(|r| r.id == photoshop::IPTC);
            if iptc.is_none() && problems.is_empty() {
                return Ok(None);
            }
            iptc.map(|r| r.data().to_vec())
        }
        Err(why) => {
            problems.push(why);
            None
        }
    };
    Ok(Some(IptcBlock {
        source: "APP13".into(),
        bytes,
        problems,
    }))
}

/// `bytes`, a JPEG, with its IPTC replaced by `iptc` (removed when `None`).
/// The other Photoshop resources are kept byte for byte and in order. The
/// IPTC digest is kept true: updated when it matched the old IPTC, removed
/// with the IPTC, and left alone when it already did not match (it then
/// says what it said before, that another tool changed the IPTC). A file
/// without a Photoshop APP13 gains one after its APP0 to APP12 segments.
pub(crate) fn jpeg_with_iptc(bytes: &[u8], iptc: Option<&[u8]>) -> Result<Vec<u8>> {
    use img_parts::jpeg::JpegSegment;
    let mut jpeg = Jpeg::from_bytes(Bytes::copy_from_slice(bytes))
        .map_err(|e| Error::Malformed(format!("JPEG: {e}")))?;
    let segments = jpeg.segments_mut();
    let is_photoshop =
        |s: &JpegSegment| s.marker() == 0xED && s.contents().starts_with(photoshop::HEADER);
    let found: Vec<usize> = (0..segments.len())
        .filter(|&i| is_photoshop(&segments[i]))
        .collect();
    if found.len() > 1 {
        return Err(Error::InvalidEdit(
            "the Photoshop resources are split across APP13 segments; silverfish does not edit their IPTC".into(),
        ));
    }
    let mut resources = match found.first() {
        Some(&i) => photoshop::parse(&segments[i].contents()[photoshop::HEADER.len()..])
            .map_err(|why| Error::InvalidEdit(format!("APP13: {why}")))?,
        None => Vec::new(),
    };
    let old = resources
        .iter()
        .find(|r| r.id == photoshop::IPTC)
        .map(|r| r.data().to_vec());
    let digest_true = resources.iter().any(|r| {
        r.id == photoshop::DIGEST
            && old
                .as_deref()
                .is_some_and(|o| r.data() == photoshop::digest(o))
    });
    match iptc {
        Some(new) => {
            let resource = photoshop::resource(photoshop::IPTC, new)?;
            match resources.iter().position(|r| r.id == photoshop::IPTC) {
                Some(at) => resources[at] = resource,
                None => resources.push(resource),
            }
            if digest_true {
                let at = resources
                    .iter()
                    .position(|r| r.id == photoshop::DIGEST)
                    .expect("found above");
                resources[at] = photoshop::resource(photoshop::DIGEST, &photoshop::digest(new))?;
            }
        }
        None => resources
            .retain(|r| r.id != photoshop::IPTC && !(digest_true && r.id == photoshop::DIGEST)),
    }
    let segment = (!resources.is_empty())
        .then(|| {
            let mut contents = photoshop::HEADER.to_vec();
            for r in &resources {
                contents.extend(&r.stored);
            }
            if contents.len() > MAX_SEGMENT {
                return Err(Error::InvalidEdit(format!(
                    "the Photoshop resources would grow to {} bytes, more than one JPEG segment holds ({MAX_SEGMENT})",
                    contents.len()
                )));
            }
            Ok(JpegSegment::new_with_contents(0xED, Bytes::from(contents)))
        })
        .transpose()?;
    match (found.first(), segment) {
        (Some(&i), Some(s)) => segments[i] = s,
        (Some(&i), None) => {
            segments.remove(i);
        }
        (None, Some(s)) => {
            let at = segments
                .iter()
                .position(|s| !(0xE0..=0xEC).contains(&s.marker()))
                .unwrap_or(segments.len());
            segments.insert(at, s);
        }
        (None, None) => {}
    }
    Ok(jpeg.encoder().bytes().to_vec())
}

/// A JPEG's Photoshop resources other than the IPTC and its digest, as
/// stored: what an IPTC edit must leave alone.
pub(crate) fn jpeg_other_resources(bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    for segment in jpeg_photoshop(bytes)? {
        let resources = photoshop::parse(&segment).map_err(Error::Malformed)?;
        out.extend(
            resources
                .into_iter()
                .filter(|r| r.id != photoshop::IPTC && r.id != photoshop::DIGEST)
                .map(|r| r.stored),
        );
    }
    Ok(out)
}

/// Whether a JPEG's IPTC digest is present and matches its IPTC.
pub(crate) fn jpeg_iptc_digest(bytes: &[u8]) -> Result<Option<bool>> {
    let Some(segment) = jpeg_photoshop(bytes)?.into_iter().next() else {
        return Ok(None);
    };
    let resources = photoshop::parse(&segment).map_err(Error::Malformed)?;
    let iptc = resources.iter().find(|r| r.id == photoshop::IPTC);
    Ok(resources
        .iter()
        .find(|r| r.id == photoshop::DIGEST)
        .map(|d| iptc.is_some_and(|i| d.data() == photoshop::digest(i.data()))))
}

/// A file's XMP packet: where it was found, its bytes, and what got in the
/// way of reading all of it.
pub(crate) struct XmpPacket {
    pub source: String,
    pub bytes: Option<Vec<u8>>,
    /// A JPEG's Extended XMP, reassembled: the rest of a packet too large
    /// for one segment.
    pub extended: Option<Vec<u8>>,
    pub problems: Vec<String>,
}

/// The APP1 header of a JPEG's XMP packet, and of the extended packet that
/// continues one too large for a segment.
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_EXTENSION: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
/// The PNG iTXt keyword of an XMP packet.
const XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp";
/// The most a compressed PNG XMP packet may inflate to.
const MAX_XMP: usize = 16 << 20;

/// The XMP packet of a JPEG, PNG or WebP file (a TIFF's is an IFD0 tag).
pub(crate) fn xmp_packet(format: Format, bytes: &[u8]) -> Result<Option<XmpPacket>> {
    let owned = Bytes::copy_from_slice(bytes);
    let malformed = |e: img_parts::Error| Error::Malformed(format!("{format}: {e}"));
    let packet = |source: &str, bytes: Option<Vec<u8>>, problems: Vec<String>| {
        Some(XmpPacket {
            source: source.into(),
            bytes,
            extended: None,
            problems,
        })
    };
    Ok(match format {
        Format::Jpeg => {
            let jpeg = Jpeg::from_bytes(owned).map_err(malformed)?;
            let app1 = |header: &[u8]| -> Vec<Bytes> {
                jpeg.segments()
                    .iter()
                    .filter(|s| s.marker() == 0xE1 && s.contents().starts_with(header))
                    .map(|s| s.contents().slice(header.len()..))
                    .collect()
            };
            let (main, extended) = (app1(XMP_HEADER), app1(XMP_EXTENSION));
            let mut problems = Vec::new();
            if main.len() > 1 {
                problems.push(format!(
                    "{} XMP segments; only the first is read",
                    main.len()
                ));
            }
            let rest = match (main.first(), extended.is_empty()) {
                (Some(m), false) => match extended_xmp(m, &extended) {
                    Ok(rest) => Some(rest),
                    Err(why) => {
                        problems.push(why);
                        None
                    }
                },
                (None, false) => {
                    problems.push("Extended XMP with no main packet to extend".into());
                    None
                }
                _ => None,
            };
            match main.first() {
                Some(m) => Some(XmpPacket {
                    source: "APP1".into(),
                    bytes: Some(m.to_vec()),
                    extended: rest,
                    problems,
                }),
                None if !problems.is_empty() => packet("APP1", None, problems),
                None => None,
            }
        }
        Format::Png => {
            let png = Png::from_bytes(owned).map_err(malformed)?;
            png.chunks()
                .iter()
                .find(|c| {
                    c.kind() == *b"iTXt"
                        && c.contents().starts_with(XMP_KEYWORD)
                        && c.contents().get(XMP_KEYWORD.len()) == Some(&0)
                })
                .and_then(|c| {
                    let (bytes, problems) = match png_itxt_text(c.contents()) {
                        Ok(text) => (Some(text), Vec::new()),
                        Err(why) => (None, vec![why]),
                    };
                    packet("iTXt", bytes, problems)
                })
        }
        Format::WebP => {
            let webp = WebP::from_bytes(owned).map_err(malformed)?;
            webp.chunk_by_id(*b"XMP ")
                .and_then(|c| c.content().data().map(|d| d.to_vec()))
                .and_then(|d| packet("XMP ", Some(d), Vec::new()))
        }
        Format::Tiff => None,
    })
}

/// A JPEG's Extended XMP reassembled. Each segment holds a 32-character
/// GUID (the MD5 of the whole extension, in hex, which the main packet
/// names in `xmpNote:HasExtendedXMP`), the extension's length, this
/// chunk's offset in it, and the chunk. The chunks must cover the
/// extension exactly once, and it must have the digest its GUID says.
fn extended_xmp(main: &[u8], segments: &[Bytes]) -> std::result::Result<Vec<u8>, String> {
    let mut chunks: Vec<(&[u8], u32, u32, &[u8])> = Vec::new();
    for s in segments {
        if s.len() < 40 {
            return Err("an Extended XMP segment is cut off".into());
        }
        let n = |at: usize| u32::from_be_bytes([s[at], s[at + 1], s[at + 2], s[at + 3]]);
        chunks.push((&s[..32], n(32), n(36), &s[40..]));
    }
    // The extension the main packet names; any other is a stray.
    let guid = chunks
        .iter()
        .map(|c| c.0)
        .find(|g| main.windows(32).any(|w| w == *g))
        .ok_or("the Extended XMP is not the one the packet names")?;
    let mut ours: Vec<_> = chunks.into_iter().filter(|c| c.0 == guid).collect();
    ours.sort_by_key(|c| c.2);
    let total = ours[0].1;
    let mut out = Vec::new();
    for (_, len, offset, data) in ours {
        if len != total || offset as usize != out.len() {
            return Err("the Extended XMP's chunks do not fit together".into());
        }
        out.extend(data);
    }
    if out.len() != total as usize {
        return Err(format!(
            "the Extended XMP holds {} of its {total} bytes",
            out.len()
        ));
    }
    let digest: String = photoshop::digest(&out)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    if !digest.as_bytes().eq_ignore_ascii_case(guid) {
        return Err("the Extended XMP does not have the digest its GUID gives".into());
    }
    Ok(out)
}

/// An iTXt chunk's text: after the keyword and its NUL come the compression
/// flag and method, the language tag and translated keyword (each ended by
/// a NUL), then the text, zlib-compressed when the flag says so.
fn png_itxt_text(contents: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let cut = || "the iTXt chunk is cut off".to_string();
    let mut at = contents.iter().position(|&b| b == 0).ok_or_else(cut)? + 1;
    let (flag, method) = (
        *contents.get(at).ok_or_else(cut)?,
        *contents.get(at + 1).ok_or_else(cut)?,
    );
    at += 2;
    for _ in 0..2 {
        at += contents[at.min(contents.len())..]
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(cut)?
            + 1;
    }
    let text = &contents[at.min(contents.len())..];
    match (flag, method) {
        (0, _) => Ok(text.to_vec()),
        (1, 0) => {
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(text, MAX_XMP).map_err(|_| {
                format!("the compressed packet does not inflate, or inflates past {MAX_XMP} bytes")
            })
        }
        _ => Err(format!(
            "the iTXt chunk's compression ({flag}, {method}) is not one PNG defines"
        )),
    }
}

/// `bytes`, a JPEG, PNG or WebP, with `packet` as its XMP: the packet
/// replaced where it is, or added where readers look for it (a JPEG's
/// APP1 after the Exif one, a PNG's iTXt before its image data, a WebP's
/// `XMP ` chunk last, with the VP8X header saying so). A PNG packet is
/// written uncompressed.
pub(crate) fn with_xmp(format: Format, bytes: &[u8], packet: &[u8]) -> Result<Vec<u8>> {
    let owned = Bytes::copy_from_slice(bytes);
    let malformed = |e: img_parts::Error| Error::Malformed(format!("{format}: {e}"));
    match format {
        Format::Jpeg => {
            use img_parts::jpeg::JpegSegment;
            let mut contents = XMP_HEADER.to_vec();
            contents.extend(packet);
            if contents.len() > MAX_SEGMENT {
                return Err(Error::InvalidEdit(format!(
                    "the XMP would grow to {} bytes, more than one JPEG segment holds ({MAX_SEGMENT}); silverfish does not write Extended XMP",
                    contents.len()
                )));
            }
            let mut jpeg = Jpeg::from_bytes(owned).map_err(malformed)?;
            let segments = jpeg.segments_mut();
            let segment = JpegSegment::new_with_contents(0xE1, Bytes::from(contents));
            match segments
                .iter()
                .position(|s| s.marker() == 0xE1 && s.contents().starts_with(XMP_HEADER))
            {
                Some(at) => segments[at] = segment,
                None => {
                    let at = segments
                        .iter()
                        .rposition(|s| s.marker() == 0xE1 && s.contents().starts_with(EXIF_HEADER))
                        .map(|i| i + 1)
                        .unwrap_or_else(|| {
                            segments.iter().take_while(|s| s.marker() == 0xE0).count()
                        });
                    segments.insert(at, segment);
                }
            }
            Ok(jpeg.encoder().bytes().to_vec())
        }
        Format::Png => {
            use img_parts::png::PngChunk;
            let mut png = Png::from_bytes(owned).map_err(malformed)?;
            let chunks = png.chunks_mut();
            let is_xmp = |c: &PngChunk| {
                c.kind() == *b"iTXt"
                    && c.contents().starts_with(XMP_KEYWORD)
                    && c.contents().get(XMP_KEYWORD.len()) == Some(&0)
            };
            let at = chunks.iter().position(is_xmp);
            // Uncompressed, as the XMP specification requires of PNG, so
            // Adobe's readers find it: a compressed packet is read, but
            // written back plain.
            let mut contents = XMP_KEYWORD.to_vec();
            contents.extend([0, 0, 0, 0, 0]);
            contents.extend(packet);
            let chunk = PngChunk::new(*b"iTXt", Bytes::from(contents));
            match at {
                Some(at) => chunks[at] = chunk,
                None => {
                    let at = chunks
                        .iter()
                        .position(|c| c.kind() == *b"IDAT")
                        .unwrap_or(chunks.len());
                    chunks.insert(at, chunk);
                }
            }
            Ok(png.encoder().bytes().to_vec())
        }
        Format::WebP => {
            use img_parts::riff::{RiffChunk, RiffContent};
            let mut webp = WebP::from_bytes(owned).map_err(malformed)?;
            let dimensions = webp.dimensions();
            let chunks = webp.chunks_mut();
            let chunk = RiffChunk::new(*b"XMP ", RiffContent::Data(Bytes::copy_from_slice(packet)));
            match chunks.iter().position(|c| c.id() == *b"XMP ") {
                Some(at) => chunks[at] = chunk,
                None => chunks.push(chunk),
            }
            webp_fix_vp8x(chunks, dimensions)?;
            Ok(webp.encoder().bytes().to_vec())
        }
        Format::Tiff => Err(Error::InvalidEdit(
            "a TIFF's XMP is an IFD0 tag, written with the EXIF".into(),
        )),
    }
}
