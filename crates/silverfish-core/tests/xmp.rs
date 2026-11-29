//! XMP: found where each format keeps it, read into sections by namespace,
//! every shape of value, and nothing in a packet can make reading fail.

use silverfish_core::edit::parse_assignment;
use silverfish_core::{edit, read, IfdKind, MetadataDoc, Op, Preset};
use silverfish_fixtures::xmp::{jpeg_with_extended_xmp, with_xmp, EXTENDED, KNOWN_XMP, PACKET};
use silverfish_fixtures::Kind;

fn xmp_problems(doc: &MetadataDoc) -> Vec<String> {
    doc.sections
        .iter()
        .filter(|s| s.ifd == IfdKind::Xmp)
        .flat_map(|s| s.problems.clone())
        .collect()
}

fn files() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Kind::ALL
        .iter()
        .map(|&k| (format!("{k:?}"), with_xmp(k, PACKET, false)))
        .collect();
    out.push(("PNG compressed".into(), with_xmp(Kind::Png, PACKET, true)));
    out
}

#[test]
fn every_shape_of_xmp_reads_in_every_format() {
    for (what, bytes) in files() {
        let doc = read(&bytes).unwrap();
        assert!(doc.problems.is_empty(), "{what}: {:?}", doc.problems);
        assert!(
            xmp_problems(&doc).is_empty(),
            "{what}: {:?}",
            xmp_problems(&doc)
        );
        for (section, path, display) in KNOWN_XMP {
            assert_eq!(
                doc.entry(section, path).map(|e| e.display.as_str()),
                Some(*display),
                "{what}: {section} {path}"
            );
        }
        assert_eq!(doc.entry("XMP-dc", "subject").unwrap().type_name, "Bag");
        assert_eq!(doc.entry("XMP-dc", "subject").unwrap().count, 2);
    }
}

#[test]
fn extended_xmp_is_read_when_it_adds_up() {
    for chunk in [7, 50, 10_000] {
        let doc = read(&jpeg_with_extended_xmp(chunk, false)).unwrap();
        assert!(
            xmp_problems(&doc).is_empty(),
            "{chunk}: {:?}",
            xmp_problems(&doc)
        );
        assert_eq!(doc.entry("XMP-photoshop", "City").unwrap().display, "Basel");
        assert_eq!(
            doc.entry(EXTENDED.0, EXTENDED.1)
                .map(|e| e.display.as_str()),
            Some(EXTENDED.2),
            "chunks of {chunk}"
        );
    }
    // An extension whose digest is not its GUID is not read, and says so.
    let doc = read(&jpeg_with_extended_xmp(50, true)).unwrap();
    assert!(doc.entry(EXTENDED.0, EXTENDED.1).is_none());
    assert!(
        xmp_problems(&doc).iter().any(|p| p.contains("digest")),
        "{:?}",
        xmp_problems(&doc)
    );
    assert_eq!(doc.entry("XMP-photoshop", "City").unwrap().display, "Basel");
}

#[test]
fn a_packet_that_is_not_xmp_is_a_problem_of_its_own() {
    let bad = [
        // Entities from a DTD: a billion laughs, never expanded.
        r#"<!DOCTYPE x [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;">]><x:xmpmeta xmlns:x="adobe:ns:meta/">&b;</x:xmpmeta>"#.to_string(),
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><unclosed>".to_string(),
        "<a>&undefined;</a>".to_string(),
        "<a>".repeat(200) + &"</a>".repeat(200),
    ];
    for packet in &bad {
        for kind in Kind::ALL {
            let bytes = with_xmp(kind, packet, false);
            let doc = read(&bytes).unwrap();
            assert!(
                doc.problems.is_empty(),
                "{kind:?}: the file itself has no problem"
            );
            assert!(!xmp_problems(&doc).is_empty(), "{kind:?}: {packet:.40}");
            // The EXIF is still edited.
            let op = parse_assignment(&doc, "Artist=Ana").unwrap();
            assert!(edit(&bytes, &[op]).is_ok(), "{kind:?}");
        }
    }
}

#[test]
fn xmp_is_kept_through_other_edits() {
    for (what, bytes) in files() {
        let before = read(&bytes).unwrap();
        let op = parse_assignment(&before, "Artist=Ana Ruiz").unwrap();
        let after = read(&edit(&bytes, &[op]).unwrap().bytes).unwrap();
        let xmp = |d: &MetadataDoc| {
            d.sections
                .iter()
                .filter(|s| s.ifd == IfdKind::Xmp)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(xmp(&after), xmp(&before), "{what}");
        // Strip all removes it with the rest.
        let stripped = read(&edit(&bytes, &[Op::Strip(Preset::All)]).unwrap().bytes).unwrap();
        assert!(xmp(&stripped).is_empty(), "{what}");
    }
}

#[test]
fn diff_shows_what_differs_in_xmp() {
    let a = read(&with_xmp(Kind::Jpeg, PACKET, false)).unwrap();
    let b = read(&with_xmp(
        Kind::Jpeg,
        &PACKET.replace("Basel", "Bern"),
        false,
    ))
    .unwrap();
    let changes = silverfish_core::diff(&a, &b);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].name, "CreatorContactInfo/CiAdrCity");
    assert_eq!(changes[0].after.as_deref(), Some("Bern"));
}

#[test]
fn character_references_read_in_either_base() {
    let packet = PACKET.replace("Gen&#232;ve", "Gen&#xE8;ve &#x4E2D; &#20013;");
    let doc = silverfish_core::read(&with_xmp(Kind::Jpeg, &packet, false)).unwrap();
    assert_eq!(
        doc.entry("XMP-photoshop", "City").unwrap().display,
        "Genève 中 中"
    );
}
