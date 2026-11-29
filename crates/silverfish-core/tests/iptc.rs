//! IPTC: read from a JPEG's APP13 and a TIFF's IPTC-NAA tag, edited with
//! everything else kept, refused where it cannot be done.

use silverfish_core::edit::parse_assignment;
use silverfish_core::{edit, read, tiff, write_unchanged, Error, IfdKind, MetadataDoc, Op, Preset};
use silverfish_fixtures::iptc::{
    block, jpeg_with_iptc, known_block, tiff_with_iptc, Digest, KNOWN_IPTC, RESOLUTION_INFO,
};
use silverfish_fixtures::{plain, with_exif, Kind, Order};

fn shown(doc: &MetadataDoc, name: &str) -> Option<String> {
    doc.entry("IPTC", name).map(|e| e.display.clone())
}

fn apply(bytes: &[u8], assignments: &[&str]) -> Vec<u8> {
    let doc = read(bytes).unwrap();
    let ops: Vec<Op> = assignments
        .iter()
        .map(|a| parse_assignment(&doc, a).unwrap())
        .collect();
    edit(bytes, &ops)
        .unwrap_or_else(|e| panic!("{assignments:?}: {e}"))
        .bytes
}

fn remove(bytes: &[u8], name: &str) -> Result<Vec<u8>, Error> {
    let r = silverfish_core::TagRef::parse(name).unwrap();
    edit(
        bytes,
        &[Op::Delete {
            ifd: r.ifd,
            tag: r.tag,
        }],
    )
    .map(|e| e.bytes)
}

/// Every file with IPTC a fixture can hold, by name.
fn fixtures() -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for utf8 in [true, false] {
        for digest in [Digest::None, Digest::Current, Digest::Stale] {
            out.push((
                format!("JPEG utf8={utf8} {digest:?}"),
                jpeg_with_iptc(&known_block(utf8), digest),
            ));
        }
        for order in Order::ALL {
            out.push((
                format!("TIFF utf8={utf8} {order:?}"),
                tiff_with_iptc(order, &known_block(utf8)),
            ));
        }
    }
    out
}

#[test]
fn iptc_reads_from_jpeg_and_tiff_in_either_character_set() {
    let k = KNOWN_IPTC;
    for (what, bytes) in fixtures() {
        let doc = read(&bytes).unwrap();
        assert!(doc.problems.is_empty(), "{what}: {:?}", doc.problems);
        let section = doc
            .sections
            .iter()
            .find(|s| s.ifd == IfdKind::Iptc)
            .unwrap();
        assert!(
            section.problems.is_empty(),
            "{what}: {:?}",
            section.problems
        );
        assert_eq!(
            shown(&doc, "Keywords").unwrap(),
            k.keywords.join(", "),
            "{what}"
        );
        assert_eq!(doc.entry("IPTC", "Keywords").unwrap().count, 3, "{what}");
        // Latin-1 or UTF-8, it reads the same.
        assert_eq!(shown(&doc, "City").as_deref(), Some(k.city), "{what}");
        assert_eq!(
            shown(&doc, "DateCreated").as_deref(),
            Some("2020:02:20"),
            "{what}"
        );
        assert_eq!(shown(&doc, "By-line").as_deref(), Some(k.byline), "{what}");
        // The EXIF is still read beside it.
        if what.starts_with("TIFF") {
            assert!(doc.entry("TIFF", "Make").is_some(), "{what}");
        }
    }
}

#[test]
fn an_iptc_edit_changes_what_was_asked_and_keeps_the_rest() {
    for (what, original) in fixtures() {
        let out = apply(
            &original,
            &[
                "IPTC:City=Basel",
                "IPTC:Headline=Evening light",
                "IPTC:Keywords=dusk, boats",
            ],
        );
        let (before, after) = (read(&original).unwrap(), read(&out).unwrap());
        assert!(after.problems.is_empty(), "{what}: {:?}", after.problems);
        assert_eq!(write_unchanged(&out).unwrap(), out, "{what}");
        assert_eq!(shown(&after, "City").as_deref(), Some("Basel"), "{what}");
        assert_eq!(
            shown(&after, "Headline").as_deref(),
            Some("Evening light"),
            "{what}"
        );
        assert_eq!(
            shown(&after, "Keywords").as_deref(),
            Some("dusk, boats"),
            "{what}"
        );
        // Untouched datasets byte for byte.
        for name in [
            "By-line",
            "DateCreated",
            "Caption-Abstract",
            "ApplicationRecordVersion",
        ] {
            let raw = |d: &MetadataDoc| d.entry("IPTC", name).map(|e| e.raw.clone());
            assert_eq!(raw(&after), raw(&before), "{what}: {name}");
        }
        // And the EXIF.
        for (section, name) in [("TIFF", "Make"), ("Exif", "DateTimeOriginal")] {
            let raw = |d: &MetadataDoc| d.entry(section, name).map(|e| e.raw.clone());
            assert_eq!(raw(&after), raw(&before), "{what}: {name}");
        }
        if what.starts_with("JPEG") {
            assert!(
                out.windows(RESOLUTION_INFO.len())
                    .any(|w| w == RESOLUTION_INFO),
                "{what}: the other Photoshop resource is gone"
            );
        }
        if what.starts_with("TIFF") {
            let data = |b: &[u8]| {
                let t = tiff::parse(b).unwrap();
                t.data_ranges(b.len() as u64)
                    .into_iter()
                    .map(|(at, n)| b[at as usize..(at + n) as usize].to_vec())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                data(&out),
                data(&original),
                "{what}: the image data changed"
            );
        }
    }
}

#[test]
fn the_iptc_digest_stays_true_and_a_stale_one_stays_stale() {
    use md5::{Digest as _, Md5};
    let digest_of = |bytes: &[u8]| -> (Vec<u8>, Vec<u8>) {
        // The IPTC resource's data, and the digest resource's.
        let find = |id: u16| {
            let tag = [b"8BIM".as_slice(), &id.to_be_bytes(), &[0, 0]].concat();
            let at = bytes.windows(8).position(|w| w == tag).unwrap() + 8;
            let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            bytes[at + 4..at + 4 + len].to_vec()
        };
        (find(0x0404), find(0x0425))
    };
    let current = apply(
        &jpeg_with_iptc(&known_block(true), Digest::Current),
        &["IPTC:City=Basel"],
    );
    let (iptc, digest) = digest_of(&current);
    assert_eq!(
        digest,
        Md5::digest(&iptc).to_vec(),
        "a current digest follows the edit"
    );

    let stale = apply(
        &jpeg_with_iptc(&known_block(true), Digest::Stale),
        &["IPTC:City=Basel"],
    );
    assert_eq!(
        digest_of(&stale).1,
        vec![0xAB; 16],
        "a stale digest is left as it was"
    );
}

#[test]
fn text_is_written_in_the_character_set_the_iptc_has() {
    // Latin-1 can hold "Genève": stored as Latin-1, no character set added.
    let latin = jpeg_with_iptc(&known_block(false), Digest::None);
    let out = apply(&latin, &["IPTC:City=Genève"]);
    let doc = read(&out).unwrap();
    assert_eq!(shown(&doc, "City").as_deref(), Some("Genève"));
    assert!(doc.entry("IPTC", "CodedCharacterSet").is_none());
    assert!(out.windows(6).any(|w| w == b"Gen\xe8ve"));
    // It cannot hold "東京", and its other text is not ASCII ("Zürich").
    let doc = read(&latin).unwrap();
    let op = parse_assignment(&doc, "IPTC:City=東京").unwrap();
    assert!(matches!(edit(&latin, &[op]), Err(Error::InvalidEdit(why)) if why.contains("Latin-1")));

    // An all-ASCII IPTC with no character set gains 1:90 UTF-8.
    let ascii = jpeg_with_iptc(&block(&[(2, 0, &[0, 4]), (2, 5, b"Harbour")]), Digest::None);
    let doc = read(&apply(&ascii, &["IPTC:City=東京"])).unwrap();
    assert_eq!(shown(&doc, "City").as_deref(), Some("東京"));
    assert_eq!(shown(&doc, "CodedCharacterSet").as_deref(), Some("UTF8"));
    assert_eq!(shown(&doc, "ObjectName").as_deref(), Some("Harbour"));
}

#[test]
fn a_file_without_iptc_gains_it_and_loses_it_again() {
    for (what, original) in [
        ("JPEG", plain(Kind::Jpeg)),
        ("JPEG with EXIF", with_exif(Kind::Jpeg, Order::Little)),
        ("TIFF", with_exif(Kind::Tiff, Order::Big)),
    ] {
        let out = apply(
            &original,
            &["IPTC:Keywords=one, two", "IPTC:By-line=Ana Ruiz"],
        );
        let doc = read(&out).unwrap();
        assert!(doc.problems.is_empty(), "{what}: {:?}", doc.problems);
        assert_eq!(
            shown(&doc, "Keywords").as_deref(),
            Some("one, two"),
            "{what}"
        );
        // IIM wants its record version first.
        let first = &doc
            .sections
            .iter()
            .find(|s| s.ifd == IfdKind::Iptc)
            .unwrap()
            .entries[0];
        assert_eq!(first.name, "ApplicationRecordVersion", "{what}");
        if what.starts_with("JPEG") {
            let names: Vec<&str> = doc.container.iter().map(|i| i.name.as_str()).collect();
            let app13 = names.iter().position(|n| *n == "APP13").unwrap();
            assert!(
                names[..app13]
                    .iter()
                    .all(|n| n.starts_with("APP") || *n == "SOI"),
                "{what}: {names:?}"
            );
        }
        // Removing every dataset removes the IPTC, and the APP13 with it.
        let gone = remove(&remove(&out, "IPTC:Keywords").unwrap(), "IPTC:By-line").unwrap();
        let doc = read(&gone).unwrap();
        assert!(
            doc.sections.iter().all(|s| s.ifd != IfdKind::Iptc),
            "{what}"
        );
        assert!(doc.container.iter().all(|i| i.name != "APP13"), "{what}");
    }
}

#[test]
fn strip_all_removes_the_iptc() {
    for (what, original) in fixtures() {
        let out = edit(&original, &[Op::Strip(Preset::All)]).unwrap().bytes;
        let doc = read(&out).unwrap();
        assert!(
            doc.sections.iter().all(|s| s.ifd != IfdKind::Iptc),
            "{what}"
        );
        assert!(!out.windows(6).any(|w| w == b"sunset"), "{what}");
    }
}

#[test]
fn what_cannot_be_done_with_iptc_is_refused() {
    let jpeg = jpeg_with_iptc(&known_block(true), Digest::None);
    let doc = read(&jpeg).unwrap();
    let refused = |text: &str| match parse_assignment(&doc, text) {
        Err(Error::InvalidEdit(why)) => why,
        Ok(op) => match edit(&jpeg, &[op]) {
            Err(Error::InvalidEdit(why)) => why,
            other => panic!("{text}: {other:?}"),
        },
        other => panic!("{text}: {other:?}"),
    };
    assert!(refused(&format!("IPTC:City={}", "x".repeat(40))).contains("IPTC allows 32"));
    assert!(refused("IPTC:DateCreated=yesterday").contains("YYYY:MM:DD"));
    assert!(refused("IPTC:TimeCreated=25:00:00").contains("HH:MM:SS"));
    assert!(refused("IPTC:ObjectPreviewData=x").contains("does not write"));
    assert!(refused("IPTC:Headline=bell\u{7}").contains("control characters"));
    assert!(
        matches!(remove(&jpeg, "IPTC:CodedCharacterSet"), Err(Error::InvalidEdit(w)) if w.contains("keeps it right"))
    );
    assert!(
        matches!(remove(&jpeg, "IPTC:Headline"), Err(Error::InvalidEdit(w)) if w.contains("does not have it"))
    );

    // PNG and WebP have no place for it.
    for kind in [Kind::Png, Kind::WebP] {
        let bytes = with_exif(kind, Order::Little);
        let op = parse_assignment(&read(&bytes).unwrap(), "IPTC:City=Basel").unwrap();
        assert!(
            matches!(edit(&bytes, &[op]), Err(Error::InvalidEdit(w)) if w.contains("no standard place"))
        );
    }
    // A TIFF's IPTC tag is edited through its datasets, not as a whole.
    let tiff = tiff_with_iptc(Order::Little, &known_block(true));
    assert!(
        matches!(remove(&tiff, "TIFF:0x83BB"), Err(Error::InvalidEdit(w)) if w.contains("IPTC:Keywords"))
    );

    // Damaged IPTC is read as far as it goes and not edited; the EXIF is.
    let mut damaged = known_block(true);
    damaged.truncate(damaged.len() - 3);
    let bytes = jpeg_with_iptc(&damaged, Digest::None);
    let doc = read(&bytes).unwrap();
    assert!(doc.problems.is_empty());
    let section = doc
        .sections
        .iter()
        .find(|s| s.ifd == IfdKind::Iptc)
        .unwrap();
    assert!(!section.problems.is_empty());
    let op = parse_assignment(&doc, "IPTC:City=Basel").unwrap();
    assert!(
        matches!(edit(&bytes, &[op]), Err(Error::InvalidEdit(w)) if w.contains("IPTC has problems"))
    );
    assert!(edit(&bytes, &[parse_assignment(&doc, "Artist=Ana").unwrap()]).is_ok());
}
