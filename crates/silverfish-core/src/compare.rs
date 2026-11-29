//! What differs between two documents, tag by tag: what an edit changed,
//! what `--dry-run` shows, and what `diff` reports between two files.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::doc::{Entry, MetadataDoc};
use crate::edit::{section_label, TagRef};
use crate::tiff::IfdKind;

/// One difference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change {
    /// The section: `TIFF`, `Exif`, `GPS`, `Interop`, `Thumbnail`, or
    /// `Container` for a whole metadata segment or chunk.
    pub section: String,
    /// The tag's name, or the container item's.
    pub name: String,
    /// How it read before; `None` if it was not there.
    pub before: Option<String>,
    /// How it reads after; `None` if it is gone.
    pub after: Option<String>,
}

/// The sort order of sections in a list of changes.
fn rank(ifd: IfdKind) -> u8 {
    match ifd {
        IfdKind::Ifd0 => 0,
        IfdKind::Exif => 1,
        IfdKind::Gps => 2,
        IfdKind::Interop => 3,
        IfdKind::Ifd1 => 4,
        IfdKind::MakerNote => 5,
        IfdKind::Iptc => 6,
        IfdKind::Xmp => 7,
    }
}

/// Every EXIF entry of `doc` but the IFD pointers, by section and tag.
pub(crate) fn entries(doc: &MetadataDoc) -> BTreeMap<(u8, u16), (IfdKind, &Entry)> {
    doc.sections
        .iter()
        .flat_map(|s| s.entries.iter().map(move |e| (s.ifd, e)))
        // A MakerNote's values are read from its bytes, which the Exif
        // entry already compares; and they are never edited. XMP
        // properties are named, not numbered: compared on their own.
        .filter(|(ifd, _)| !matches!(ifd, IfdKind::MakerNote | IfdKind::Xmp))
        .filter(|(ifd, e)| {
            !TagRef {
                ifd: *ifd,
                tag: e.tag,
            }
            .is_pointer()
        })
        .map(|(ifd, e)| ((rank(ifd), e.tag), (ifd, e)))
        .collect()
}

/// What changed from `a` to `b`: every EXIF entry added, removed or
/// altered, then every metadata segment or chunk that appeared or went.
pub fn diff(a: &MetadataDoc, b: &MetadataDoc) -> Vec<Change> {
    let (ea, eb) = (entries(a), entries(b));
    let mut keys: Vec<&(u8, u16)> = ea.keys().chain(eb.keys()).collect();
    keys.sort();
    keys.dedup();
    let mut changes: Vec<Change> = keys
        .into_iter()
        .filter_map(|key| {
            let (x, y) = (ea.get(key), eb.get(key));
            let same = match (x, y) {
                (Some((_, x)), Some((_, y))) => x.raw == y.raw && x.type_code == y.type_code,
                _ => false,
            };
            if same {
                return None;
            }
            let (ifd, entry) = x.or(y).copied()?;
            Some(Change {
                section: section_label(ifd).to_string(),
                name: entry.name.clone(),
                before: x.map(|(_, e)| e.display.clone()),
                after: y.map(|(_, e)| e.display.clone()),
            })
        })
        .collect();

    // XMP properties, by section and path.
    let xmp = |doc: &MetadataDoc| -> Vec<(String, String, String)> {
        doc.sections
            .iter()
            .filter(|s| s.ifd == IfdKind::Xmp)
            .flat_map(|s| {
                s.entries
                    .iter()
                    .map(move |e| (s.name.clone(), e.name.clone(), e.display.clone()))
            })
            .collect()
    };
    let (xa, xb) = (xmp(a), xmp(b));
    let find = |list: &[(String, String, String)], s: &str, n: &str| {
        list.iter()
            .find(|(ls, ln, _)| ls == s && ln == n)
            .map(|(_, _, d)| d.clone())
    };
    let mut seen = Vec::new();
    for (section, name, _) in xa.iter().chain(&xb) {
        if seen.contains(&(section, name)) {
            continue;
        }
        seen.push((section, name));
        let (before, after) = (find(&xa, section, name), find(&xb, section, name));
        if before != after {
            changes.push(Change {
                section: section.clone(),
                name: name.clone(),
                before,
                after,
            });
        }
    }

    // Metadata the container holds outside the EXIF: XMP, IPTC, ICC, text.
    let carried = |doc: &MetadataDoc| -> Vec<(String, String)> {
        doc.container
            .iter()
            .filter_map(|item| {
                let holds = item.holds.as_ref()?;
                (holds != "Exif" && !holds.starts_with("TIFF header"))
                    .then(|| (item.name.clone(), holds.clone()))
            })
            .collect()
    };
    let (ca, mut cb) = (carried(a), carried(b));
    for item in ca {
        match cb.iter().position(|x| *x == item) {
            Some(at) => {
                cb.remove(at);
            }
            None => changes.push(Change {
                section: "Container".into(),
                name: item.0,
                before: Some(item.1),
                after: None,
            }),
        }
    }
    for item in cb {
        changes.push(Change {
            section: "Container".into(),
            name: item.0,
            before: None,
            after: Some(item.1),
        });
    }
    changes
}
