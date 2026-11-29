//! The TIFF/IFD layer: a TIFF-structured block, as EXIF stores it and as a
//! TIFF file is.
//!
//! The block is untrusted. Every count and offset is checked against its
//! length before it is used, the IFDs reachable from IFD0 are visited at most
//! once each (a block can point back at itself), and their number is capped.
//! What cannot be read is recorded as a problem and skipped; the rest of the
//! block is still read, because one bad entry should not hide a whole file.

use std::collections::HashSet;

use serde::Serialize;

use crate::error::{Error, Result};
use crate::value::unit_size;

/// Which IFD this is, which decides how its tags are named.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum IfdKind {
    /// The first IFD: the primary image's TIFF tags.
    Ifd0,
    /// The IFD after IFD0 in the chain: a thumbnail in EXIF, the second
    /// image in a TIFF file.
    Ifd1,
    /// The Exif IFD, from IFD0's tag 0x8769.
    Exif,
    /// The GPS IFD, from IFD0's tag 0x8825.
    Gps,
    /// The Interoperability IFD, from the Exif IFD's tag 0xA005.
    Interop,
    /// A camera maker's IFD inside the Exif IFD's MakerNote (0x927C), read
    /// by that maker's [`crate::makernote::MakerNote`]. Read only.
    MakerNote,
    /// Not an IFD: the IPTC datasets, numbered `record << 8 | dataset`
    /// (see [`crate::iptc`]). Sections are keyed by this enum, and IPTC
    /// edits are `Op`s like EXIF ones.
    Iptc,
    /// Not an IFD: the XMP packet's properties, by namespace. Read only for
    /// now, and named, not numbered.
    Xmp,
}

/// Tags whose value is the offset of another IFD, and which IFD it is.
pub const POINTERS: [(IfdKind, u16, IfdKind); 3] = [
    (IfdKind::Ifd0, 0x8769, IfdKind::Exif),
    (IfdKind::Ifd0, 0x8825, IfdKind::Gps),
    (IfdKind::Exif, 0xA005, IfdKind::Interop),
];

/// More IFDs than this in one block is not a real file.
const MAX_IFDS: usize = 16;

/// One entry as stored: where its value is and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawEntry {
    /// The tag.
    pub tag: u16,
    /// The TIFF type code as stored.
    pub type_code: u16,
    /// The number of items.
    pub count: u32,
    /// Where the value's bytes start in the block: inside the entry itself
    /// when they fit in four bytes, elsewhere when they do not.
    pub value_offset: u32,
    /// Whether the value sits in the entry's own value field.
    pub inline: bool,
    /// The value's bytes, exactly as stored (for an unknown type, the four
    /// bytes of the value field).
    pub bytes: Vec<u8>,
}

/// One IFD as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ifd {
    /// Which IFD.
    pub kind: IfdKind,
    /// Where it starts in the block.
    pub offset: u32,
    /// Its entries, in stored order.
    pub entries: Vec<RawEntry>,
    /// The offset of the next IFD in the chain, 0 for none.
    pub next: u32,
}

/// A parsed TIFF-structured block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tiff {
    /// `II` (true) or `MM` (false).
    pub little: bool,
    /// The IFDs that could be read, in the order they were reached.
    pub ifds: Vec<Ifd>,
    /// What could not be read, in words.
    pub problems: Vec<String>,
}

/// Parse a TIFF-structured block. Only a header that is not TIFF at all is
/// an error; anything wrong past it is a problem in the result.
pub fn parse(block: &[u8]) -> Result<Tiff> {
    let little = match block.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return Err(Error::Malformed("not a TIFF header".into())),
    };
    let reader = Reader { block, little };
    let first = reader
        .u32(4)
        .ok_or_else(|| Error::Malformed("TIFF header is truncated".into()))?;

    let mut tiff = Tiff {
        little,
        ifds: Vec::new(),
        problems: Vec::new(),
    };
    let mut visited = HashSet::new();
    let mut queue = vec![(IfdKind::Ifd0, first)];
    while let Some((kind, offset)) = queue.pop() {
        if tiff.ifds.len() >= MAX_IFDS {
            tiff.problems
                .push(format!("more than {MAX_IFDS} IFDs; the rest were not read"));
            break;
        }
        if !visited.insert(offset) {
            tiff.problems.push(format!(
                "{kind:?} at offset {offset} was already read; the block points back at itself"
            ));
            continue;
        }
        let Some(ifd) = reader.ifd(kind, offset, &mut tiff.problems) else {
            continue;
        };
        // Follow the pointers this IFD holds, then its chain. Pushed in
        // reverse so they are read in the order listed.
        let mut next = Vec::new();
        if kind == IfdKind::Ifd0 && ifd.next != 0 {
            next.push((IfdKind::Ifd1, ifd.next));
        }
        for (from, tag, to) in POINTERS {
            if from != kind {
                continue;
            }
            if let Some(entry) = ifd.entries.iter().find(|e| e.tag == tag) {
                match reader.pointer(entry) {
                    Some(at) => next.push((to, at)),
                    None => tiff.problems.push(format!(
                        "{kind:?} tag 0x{tag:04X} is not a usable IFD offset"
                    )),
                }
            }
        }
        tiff.ifds.push(ifd);
        queue.extend(next.into_iter().rev());
    }
    Ok(tiff)
}

/// One IFD at `offset` in `block`, outside the chain from IFD0: a maker's
/// IFD inside a MakerNote, whose offsets count from the same TIFF header.
/// The same bounds as [`parse`]; what cannot be read is a problem, and an
/// IFD that is not there at all is `None`.
pub fn parse_ifd_at(
    block: &[u8],
    little: bool,
    offset: u32,
    problems: &mut Vec<String>,
) -> Option<Ifd> {
    Reader { block, little }.ifd(IfdKind::MakerNote, offset, problems)
}

struct Reader<'a> {
    block: &'a [u8],
    little: bool,
}

impl Reader<'_> {
    fn bytes(&self, at: u64, len: u64) -> Option<&[u8]> {
        let end = at.checked_add(len)?;
        if end > self.block.len() as u64 {
            return None;
        }
        Some(&self.block[at as usize..end as usize])
    }

    fn u16(&self, at: u64) -> Option<u16> {
        let b: [u8; 2] = self.bytes(at, 2)?.try_into().ok()?;
        Some(if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32(&self, at: u64) -> Option<u32> {
        let b: [u8; 4] = self.bytes(at, 4)?.try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    fn ifd(&self, kind: IfdKind, offset: u32, problems: &mut Vec<String>) -> Option<Ifd> {
        let at = u64::from(offset);
        let Some(count) = self.u16(at) else {
            problems.push(format!("{kind:?} at offset {offset} is outside the block"));
            return None;
        };
        // The whole entry table must be there before any of it is read.
        let table = 12 * u64::from(count);
        if self.bytes(at + 2, table).is_none() {
            problems.push(format!(
                "{kind:?} at offset {offset} claims {count} entries, more than the block holds"
            ));
            return None;
        }
        let mut entries = Vec::with_capacity(usize::from(count));
        for i in 0..u64::from(count) {
            let pos = at + 2 + 12 * i;
            let (tag, type_code, n) = (
                self.u16(pos).unwrap(),
                self.u16(pos + 2).unwrap(),
                self.u32(pos + 4).unwrap(),
            );
            let field = pos + 8;
            let Some(unit) = unit_size(type_code) else {
                entries.push(RawEntry {
                    tag,
                    type_code,
                    count: n,
                    value_offset: field as u32,
                    inline: true,
                    bytes: self.bytes(field, 4).unwrap().to_vec(),
                });
                continue;
            };
            let size = unit * u64::from(n);
            let (value_offset, inline) = if size <= 4 {
                (field, true)
            } else {
                (u64::from(self.u32(field).unwrap()), false)
            };
            match self.bytes(value_offset, size) {
                Some(bytes) => entries.push(RawEntry {
                    tag,
                    type_code,
                    count: n,
                    value_offset: value_offset as u32,
                    inline,
                    bytes: bytes.to_vec(),
                }),
                None => problems.push(format!(
                    "{kind:?} tag 0x{tag:04X}: its {size}-byte value lies outside the block"
                )),
            }
        }
        // A missing next-IFD offset ends the chain rather than the IFD.
        let next = self.u32(at + 2 + table).unwrap_or(0);
        Some(Ifd {
            kind,
            offset,
            entries,
            next,
        })
    }

    /// The IFD offset an entry holds, if it holds exactly one.
    fn pointer(&self, entry: &RawEntry) -> Option<u32> {
        if entry.count != 1 || !matches!(entry.type_code, 4 | 13) {
            return None;
        }
        let b: [u8; 4] = entry.bytes.as_slice().try_into().ok()?;
        Some(if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }
}

/// Tags that say where an image's data is: strip and tile offsets with
/// their byte counts, EXIF's thumbnail, and a TIFF's SubIFDs. Nothing but
/// silverfish's own layout may change them, and none of them is edited.
pub const DATA_TAGS: [u16; 7] = [0x0111, 0x0117, 0x0144, 0x0145, 0x0201, 0x0202, 0x014A];

/// The tags a TIFF image is decoded by (TIFF 6.0's baseline and the
/// extensions for colour, tiles and JPEG), its data tags among them. In a
/// TIFF file they are not edited, and `strip all` keeps them, with the
/// colour profile; the resolution tags are among them for that reason but
/// can be set.
pub const IMAGE_TAGS: [u16; 50] = [
    0x00FE, 0x00FF, 0x0100, 0x0101, 0x0102, 0x0103, 0x0106, 0x0107, 0x0108, 0x0109, 0x010A, 0x0111,
    0x0115, 0x0116, 0x0117, 0x0118, 0x0119, 0x011A, 0x011B, 0x011C, 0x0122, 0x0123, 0x0124, 0x0125,
    0x0128, 0x012D, 0x013D, 0x013E, 0x013F, 0x0140, 0x0141, 0x0142, 0x0143, 0x0144, 0x0145, 0x014A,
    0x014C, 0x0152, 0x0153, 0x0154, 0x0155, 0x015B, 0x0200, 0x0201, 0x0202, 0x0211, 0x0212, 0x0213,
    0x0214, 0x8773,
];

/// The image tags a TIFF's edits may still set: its resolution.
pub const SETTABLE_IMAGE_TAGS: [u16; 3] = [0x011A, 0x011B, 0x0128];

impl Tiff {
    /// Where each IFD's image data lies, as (offset, length): its strips,
    /// its tiles, or an EXIF thumbnail. Pairs whose counts disagree are
    /// cut to the shorter list; what reaches past the block's `len` bytes is
    /// cut at its end (and [`Tiff::data_past_end`] says so).
    pub fn data_ranges(&self, len: u64) -> Vec<(u64, u64)> {
        self.ifds
            .iter()
            .flat_map(|ifd| self.claimed_data(ifd))
            .map(|(at, n)| {
                let at = at.min(len);
                (at, n.min(len - at))
            })
            .collect()
    }

    /// The first image data that reaches past the block's `len` bytes, as
    /// (IFD, offset, length). Something appended to such a block would land
    /// in what the image claims, so it is a problem, not just a short file.
    pub fn data_past_end(&self, len: u64) -> Option<(IfdKind, u64, u64)> {
        self.ifds.iter().find_map(|ifd| {
            self.claimed_data(ifd)
                .into_iter()
                .find(|&(at, n)| at.saturating_add(n) > len)
                .map(|(at, n)| (ifd.kind, at, n))
        })
    }

    /// Image data as `ifd` claims it, unchecked.
    fn claimed_data(&self, ifd: &Ifd) -> Vec<(u64, u64)> {
        let uints = |e: &RawEntry| -> Vec<u64> {
            match e.type_code {
                3 => e
                    .bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&b| {
                        u64::from(if self.little {
                            u16::from_le_bytes(b)
                        } else {
                            u16::from_be_bytes(b)
                        })
                    })
                    .collect(),
                4 | 13 => e
                    .bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&b| {
                        u64::from(if self.little {
                            u32::from_le_bytes(b)
                        } else {
                            u32::from_be_bytes(b)
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            }
        };
        let get = |tag: u16| ifd.entries.iter().find(|e| e.tag == tag).map(uints);
        let mut ranges = Vec::new();
        for (offsets, counts) in [(0x0111, 0x0117), (0x0144, 0x0145), (0x0201, 0x0202)] {
            if let (Some(at), Some(n)) = (get(offsets), get(counts)) {
                ranges.extend(at.into_iter().zip(n));
            }
        }
        ranges
    }

    /// Every byte range the parse accounts for: the header, each IFD's
    /// table, each value stored outside its entry. What lies elsewhere (image
    /// data, IFDs silverfish does not follow) is not silverfish's to change.
    pub fn known_ranges(&self) -> Vec<(u64, u64)> {
        let mut ranges = vec![(0, 8)];
        for ifd in &self.ifds {
            ranges.push((u64::from(ifd.offset), 2 + 12 * ifd.entries.len() as u64 + 4));
            for e in ifd.entries.iter().filter(|e| !e.inline) {
                ranges.push((u64::from(e.value_offset), e.bytes.len() as u64));
            }
        }
        ranges
    }
}
