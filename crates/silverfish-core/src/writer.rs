//! Writing an edited EXIF block without moving what is already there.
//!
//! The block is changed in place, never laid out again. A new value that
//! fits where the old one was is written there; one that does not is
//! appended at the end of the block. An IFD that keeps or loses entries is
//! rewritten where it stands; one that gains entries is appended, and the
//! pointer to it updated. Nothing else moves, so every offset into the block
//! (a MakerNote's, a thumbnail's) stays valid without silverfish having to
//! understand what holds it.
//!
//! What an edit removes is zeroed, not just unlinked: a stripped location
//! must not stay in the file for anyone who looks past the IFDs. Bytes are
//! zeroed only where nothing in the edited block still points at them, and
//! never inside image data (a TIFF's strips and tiles, EXIF's thumbnail).

use crate::edit::{Op, Preset};
use crate::error::{Error, Result};
use crate::tiff::{self, IfdKind, IMAGE_TAGS, POINTERS};

/// An empty TIFF block (`II`, one IFD0 with no entries) to edit when a file
/// has no EXIF yet.
pub(crate) fn empty_block() -> Vec<u8> {
    let mut b = b"II*\0".to_vec();
    b.extend(8u32.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b
}

/// How an entry's value is held.
#[derive(Clone, Debug)]
enum Data {
    /// As stored: the entry's 4-byte value field, and where its value lies
    /// when it is not in the field.
    Stored {
        field: [u8; 4],
        outside: Option<(u32, u32)>,
    },
    /// A new value's bytes, and the old value's place, to reuse if it fits.
    New {
        bytes: Vec<u8>,
        old: Option<(u32, u32)>,
    },
    /// The offset of another IFD, known once that IFD has a place.
    Pointer(IfdKind),
}

#[derive(Clone, Debug)]
struct Slot {
    tag: u16,
    type_code: u16,
    count: u32,
    data: Data,
}

#[derive(Clone, Debug)]
struct Work {
    kind: IfdKind,
    /// Where the IFD's table was, and its size in bytes.
    table: Option<(u32, u32)>,
    next: u32,
    slots: Vec<Slot>,
    removed: bool,
}

/// `block` with `ops` applied, in order. `ops` are the EXIF ops: `Set`,
/// `Delete`, and `Strip` of GPS or serials. `Strip` of everything is for a
/// TIFF file, whose block is the file: it removes the Exif, GPS and Interop
/// IFDs and every tag the image is not decoded by (in JPEG, PNG and WebP it
/// happens at the container, which drops the whole block).
pub(crate) fn apply(block: &[u8], ops: &[Op]) -> Result<Vec<u8>> {
    let parsed = tiff::parse(block)?;
    if let Some(problem) = parsed.problems.first() {
        return Err(Error::InvalidEdit(format!(
            "the EXIF block is damaged ({problem}); silverfish does not edit a damaged block"
        )));
    }
    let little = parsed.little;
    let u32b = |v: u32| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };
    let u16b = |v: u16| {
        if little {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        }
    };

    let mut works: Vec<Work> = parsed
        .ifds
        .iter()
        .map(|ifd| Work {
            kind: ifd.kind,
            table: Some((ifd.offset, 2 + 12 * ifd.entries.len() as u32 + 4)),
            next: ifd.next,
            slots: ifd
                .entries
                .iter()
                .map(|e| {
                    let pointer = POINTERS
                        .iter()
                        .find(|&&(from, tag, _)| from == ifd.kind && tag == e.tag)
                        .map(|&(_, _, to)| to)
                        .filter(|to| parsed.ifds.iter().any(|i| i.kind == *to));
                    let data = match pointer {
                        Some(to) => Data::Pointer(to),
                        None => {
                            let mut field = [0u8; 4];
                            if e.inline {
                                field[..e.bytes.len().min(4)]
                                    .copy_from_slice(&e.bytes[..e.bytes.len().min(4)]);
                            } else {
                                field = u32b(e.value_offset);
                            }
                            Data::Stored {
                                field,
                                outside: (!e.inline)
                                    .then_some((e.value_offset, e.bytes.len() as u32)),
                            }
                        }
                    };
                    Slot {
                        tag: e.tag,
                        type_code: e.type_code,
                        count: e.count,
                        data,
                    }
                })
                .collect(),
            removed: false,
        })
        .collect();
    let mut freed: Vec<(u32, u32)> = Vec::new();

    for op in ops {
        match op {
            Op::Set { ifd, tag, value } => {
                let i = work_for(&mut works, *ifd)?;
                let (type_code, count, bytes) = value.encode(little);
                let slots = &mut works[i].slots;
                match slots.iter().position(|s| s.tag == *tag) {
                    Some(at) => {
                        let old = match &slots[at].data {
                            Data::Stored { outside, .. } => *outside,
                            Data::New { old, .. } => *old,
                            Data::Pointer(_) => {
                                return Err(Error::InvalidEdit(
                                    "an IFD pointer cannot be set".into(),
                                ))
                            }
                        };
                        slots[at] = Slot {
                            tag: *tag,
                            type_code,
                            count,
                            data: Data::New { bytes, old },
                        };
                    }
                    None => {
                        let at = slots.partition_point(|s| s.tag < *tag);
                        slots.insert(
                            at,
                            Slot {
                                tag: *tag,
                                type_code,
                                count,
                                data: Data::New { bytes, old: None },
                            },
                        );
                    }
                }
            }
            Op::Delete { ifd, tag } => {
                if let Some(i) = works.iter().position(|w| w.kind == *ifd && !w.removed) {
                    if let Some(at) = works[i].slots.iter().position(|s| s.tag == *tag) {
                        let slot = works[i].slots.remove(at);
                        free_value(&slot, &mut freed);
                    }
                }
            }
            Op::Strip(Preset::Gps) => {
                if let Some(g) = works
                    .iter()
                    .position(|w| w.kind == IfdKind::Gps && !w.removed)
                {
                    remove_ifd(&mut works, g, &mut freed);
                }
            }
            Op::Strip(Preset::Serials) => {
                if let Some(i) = works.iter().position(|w| w.kind == IfdKind::Exif) {
                    works[i].slots.retain(|s| {
                        let serial = Preset::SERIAL_TAGS.contains(&s.tag);
                        if serial {
                            free_value(s, &mut freed);
                        }
                        !serial
                    });
                }
            }
            Op::SetXmp { .. } | Op::DeleteXmp { .. } => {
                return Err(Error::InvalidEdit(
                    "XMP is written as its packet, not as EXIF".into(),
                ))
            }
            Op::Strip(Preset::All) => {
                for kind in [IfdKind::Interop, IfdKind::Exif, IfdKind::Gps] {
                    if let Some(i) = works.iter().position(|w| w.kind == kind && !w.removed) {
                        remove_ifd(&mut works, i, &mut freed);
                    }
                }
                for work in works
                    .iter_mut()
                    .filter(|w| matches!(w.kind, IfdKind::Ifd0 | IfdKind::Ifd1))
                {
                    work.slots.retain(|s| {
                        let kept = IMAGE_TAGS.contains(&s.tag);
                        if !kept {
                            free_value(s, &mut freed);
                        }
                        kept
                    });
                }
            }
        }
    }

    // Children before parents, so a parent's pointers know where its
    // children ended up.
    let mut out = block.to_vec();
    let mut placed: Vec<(IfdKind, u32)> = Vec::new();
    let header: [u8; 4] = block[4..8].try_into().expect("parsed, so 8 bytes");
    let original_first = if little {
        u32::from_le_bytes(header)
    } else {
        u32::from_be_bytes(header)
    };
    for kind in [
        IfdKind::Interop,
        IfdKind::Exif,
        IfdKind::Gps,
        IfdKind::Ifd1,
        IfdKind::Ifd0,
    ] {
        let Some(work) = works.iter().find(|w| w.kind == kind && !w.removed).cloned() else {
            continue;
        };
        let mut table = Vec::with_capacity(2 + 12 * work.slots.len() + 4);
        table.extend(u16b(work.slots.len() as u16));
        for slot in &work.slots {
            let field: [u8; 4] = match &slot.data {
                Data::Stored { field, .. } => *field,
                Data::Pointer(to) => {
                    let at = placed
                        .iter()
                        .find(|(k, _)| k == to)
                        .map(|&(_, at)| at)
                        .ok_or_else(|| Error::InvalidEdit("an IFD pointer lost its IFD".into()))?;
                    u32b(at)
                }
                Data::New { bytes, old } => {
                    if bytes.len() <= 4 {
                        if let Some(old) = old {
                            freed.push(*old);
                        }
                        let mut f = [0u8; 4];
                        f[..bytes.len()].copy_from_slice(bytes);
                        f
                    } else {
                        let len = bytes.len() as u32;
                        let at = match old {
                            Some((at, room)) if *room >= len => {
                                out[*at as usize..(*at + len) as usize].copy_from_slice(bytes);
                                freed.push((*at + len, *room - len));
                                *at
                            }
                            _ => {
                                if let Some(old) = old {
                                    freed.push(*old);
                                }
                                append(&mut out, bytes)
                            }
                        };
                        u32b(at)
                    }
                }
            };
            table.extend(u16b(slot.tag));
            table.extend(u16b(slot.type_code));
            table.extend(u32b(slot.count));
            table.extend(field);
        }
        let next = if kind == IfdKind::Ifd0 {
            placed
                .iter()
                .find(|(k, _)| *k == IfdKind::Ifd1)
                .map(|&(_, at)| at)
                .unwrap_or(work.next)
        } else {
            work.next
        };
        table.extend(u32b(next));

        let at = match work.table {
            Some((at, len)) if out[at as usize..(at + len) as usize] == table[..] => at,
            Some((at, len)) if table.len() as u32 <= len => {
                out[at as usize..at as usize + table.len()].copy_from_slice(&table);
                freed.push((at + table.len() as u32, len - table.len() as u32));
                at
            }
            Some(old) => {
                freed.push(old);
                append(&mut out, &table)
            }
            None => append(&mut out, &table),
        };
        placed.push((kind, at));
    }
    let first = placed
        .iter()
        .find(|(k, _)| *k == IfdKind::Ifd0)
        .map(|&(_, at)| at)
        .expect("IFD0 is always written");
    if first != original_first {
        out[4..8].copy_from_slice(&u32b(first));
    }

    zero_unreferenced(&mut out, &freed)?;
    Ok(out)
}

/// The index of the work for `kind`, creating the Exif or GPS IFD (and its
/// pointer in IFD0) when the block has none.
fn work_for(works: &mut Vec<Work>, kind: IfdKind) -> Result<usize> {
    if let Some(i) = works.iter().position(|w| w.kind == kind && !w.removed) {
        return Ok(i);
    }
    let pointer = match kind {
        IfdKind::Exif => 0x8769,
        IfdKind::Gps => 0x8825,
        IfdKind::Ifd1 => {
            return Err(Error::InvalidEdit(
                "the file has no thumbnail IFD to edit".into(),
            ))
        }
        _ => {
            return Err(Error::InvalidEdit(format!(
                "the file has no {kind:?} IFD, and silverfish does not create one"
            )))
        }
    };
    works.push(Work {
        kind,
        table: None,
        next: 0,
        slots: Vec::new(),
        removed: false,
    });
    let ifd0 = works
        .iter_mut()
        .find(|w| w.kind == IfdKind::Ifd0)
        .expect("every block has IFD0");
    let at = ifd0.slots.partition_point(|s| s.tag < pointer);
    ifd0.slots.insert(
        at,
        Slot {
            tag: pointer,
            type_code: 4,
            count: 1,
            data: Data::Pointer(kind),
        },
    );
    Ok(works.len() - 1)
}

/// Remove IFD `i` and the pointer to it, freeing its table and values.
fn remove_ifd(works: &mut [Work], i: usize, freed: &mut Vec<(u32, u32)>) {
    let kind = works[i].kind;
    works[i].removed = true;
    if let Some(table) = works[i].table {
        freed.push(table);
    }
    for slot in &works[i].slots {
        free_value(slot, freed);
    }
    for w in works.iter_mut() {
        w.slots
            .retain(|s| !matches!(s.data, Data::Pointer(to) if to == kind));
    }
}

fn free_value(slot: &Slot, freed: &mut Vec<(u32, u32)>) {
    match &slot.data {
        Data::Stored {
            outside: Some(range),
            ..
        }
        | Data::New {
            old: Some(range), ..
        } => freed.push(*range),
        _ => {}
    }
}

/// Append `bytes` at an even offset (TIFF offsets are word-aligned) and
/// return where.
fn append(out: &mut Vec<u8>, bytes: &[u8]) -> u32 {
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let at = out.len() as u32;
    out.extend(bytes);
    at
}

/// Zero every freed byte that nothing in the edited block points at: no
/// IFD table, no value, not the header, no image data.
fn zero_unreferenced(out: &mut [u8], freed: &[(u32, u32)]) -> Result<()> {
    let parsed = tiff::parse(out)?;
    let mut live = vec![false; out.len()];
    let mut mark = |at: u64, len: u64| {
        let end = (at + len).min(live.len() as u64);
        for b in &mut live[at.min(end) as usize..end as usize] {
            *b = true;
        }
    };
    // Image data is an offset and a length, not a value: marked too.
    for (at, len) in parsed
        .known_ranges()
        .into_iter()
        .chain(parsed.data_ranges(out.len() as u64))
    {
        mark(at, len);
    }
    for &(at, len) in freed {
        let end = (u64::from(at) + u64::from(len)).min(out.len() as u64) as usize;
        for i in (at as usize).min(end)..end {
            if !live[i] {
                out[i] = 0;
            }
        }
    }
    Ok(())
}

/// The thumbnail's bytes in `block`: IFD1's JPEGInterchangeFormat offset
/// and length, when both are there and inside the block.
pub(crate) fn thumbnail(block: &[u8]) -> Option<Vec<u8>> {
    let parsed = tiff::parse(block).ok()?;
    let ifd1 = parsed.ifds.iter().find(|i| i.kind == IfdKind::Ifd1)?;
    let get = |tag: u16| {
        ifd1.entries.iter().find(|e| e.tag == tag).and_then(|e| {
            let b: [u8; 4] = e.bytes.as_slice().try_into().ok()?;
            Some(if parsed.little {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            } as usize)
        })
    };
    let (at, len) = (get(0x0201)?, get(0x0202)?);
    block.get(at..at.checked_add(len)?).map(<[u8]>::to_vec)
}
