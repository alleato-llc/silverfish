//! Writing XMP: every shape set in place, untouched properties byte for
//! byte, a packet that keeps its length where its padding allows, and what
//! cannot be done refused in words.

use silverfish_core::edit::{parse_assignment, parse_removal};
use silverfish_core::{edit, read, Error, MetadataDoc, Op, Preset};
use silverfish_fixtures::xmp::{jpeg_with_extended_xmp, with_xmp, EXTENDED, PACKET};
use silverfish_fixtures::{with_exif, Kind, Order};

fn apply(bytes: &[u8], assignments: &[&str]) -> Result<Vec<u8>, Error> {
    let doc = read(bytes).unwrap();
    let ops = assignments
        .iter()
        .map(|a| {
            if let Some(name) = a.strip_prefix("rm ") {
                parse_removal(&doc, name)
            } else {
                parse_assignment(&doc, a)
            }
        })
        .collect::<Result<Vec<Op>, Error>>()?;
    edit(bytes, &ops).map(|e| e.bytes)
}

fn shown(doc: &MetadataDoc, section: &str, path: &str) -> Option<String> {
    doc.entry(section, path).map(|e| e.display.clone())
}

/// The packet's bytes, as the JPEG fixture's APP1 holds them.
fn packet(jpeg: &[u8]) -> String {
    let header = b"http://ns.adobe.com/xap/1.0/\0";
    let at = jpeg
        .windows(header.len())
        .position(|w| w == header)
        .unwrap();
    let len = u16::from_be_bytes([jpeg[at - 2], jpeg[at - 1]]) as usize - 2;
    String::from_utf8(jpeg[at + header.len()..at + len].to_vec()).unwrap()
}

#[test]
fn every_shape_is_set_and_nothing_else_changes_a_byte() {
    let original = with_xmp(Kind::Jpeg, PACKET, false);
    let out = apply(
        &original,
        &[
            "XMP-xmp:CreatorTool=Silverfish",                   // an attribute
            "XMP-photoshop:City=Bern",                          // an element
            "XMP-dc:title=Night",                               // a language default
            "XMP-dc:subject=snow, alps, night",                 // a bag
            "XMP-iptcCore:CreatorContactInfo/CiAdrCity=Zürich", // a structure's field
            "XMP-xmpRights:WebStatement=https://example.com/terms", // a resource
        ],
    )
    .unwrap();
    let doc = read(&out).unwrap();
    for (section, path, want) in [
        ("XMP-xmp", "CreatorTool", "Silverfish"),
        ("XMP-photoshop", "City", "Bern"),
        ("XMP-dc", "title", "Night"),
        ("XMP-dc", "title-fr", "Soir"),
        ("XMP-dc", "subject", "snow, alps, night"),
        ("XMP-iptcCore", "CreatorContactInfo/CiAdrCity", "Zürich"),
        (
            "XMP-iptcCore",
            "CreatorContactInfo/CiEmailWork",
            "ana@example.com",
        ),
        ("XMP-xmpRights", "WebStatement", "https://example.com/terms"),
        ("XMP-xmp", "CreateDate", "2020-02-20T20:20:20+01:00"),
    ] {
        assert_eq!(
            shown(&doc, section, path).as_deref(),
            Some(want),
            "{section}:{path}"
        );
    }
    // Untouched properties are the same bytes: here, the history and the
    // creator, character for character.
    let (before, after) = (packet(&original), packet(&out));
    for untouched in ["<xmpMM:History>", "<dc:creator>", "<xmpRights:Marked>"] {
        let span = |p: &str| {
            let s = p.find(untouched).unwrap();
            let close = format!("</{}", &untouched[1..]);
            p[s..p[s..].find(&close).unwrap() + s].to_string()
        };
        assert_eq!(span(&after), span(&before), "{untouched}");
    }
    // The rest of the file too.
    let rest = |b: &[u8]| {
        let doc = read(b).unwrap();
        doc.container
            .iter()
            .filter(|i| i.holds.as_deref() != Some("XMP"))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(rest(&out), rest(&original));
}

#[test]
fn new_properties_are_added_with_their_namespace() {
    let original = with_xmp(Kind::Jpeg, PACKET, false);
    let out = apply(
        &original,
        &[
            "XMP-dc:description=At dusk",             // new language alternative
            "XMP-dc:rights=CC BY 4.0",                // another
            "XMP-lr:hierarchicalSubject=Places|Lake", // a namespace the packet lacks
            "XMP-xmp:Rating=3",
            "XMP-photoshop:DateCreated=2020:02:20 20:20:20", // EXIF's form, written ISO
        ],
    )
    .unwrap();
    let doc = read(&out).unwrap();
    assert_eq!(
        shown(&doc, "XMP-dc", "description").as_deref(),
        Some("At dusk")
    );
    assert_eq!(
        doc.entry("XMP-dc", "description").unwrap().type_name,
        "Lang Alt"
    );
    assert_eq!(
        shown(&doc, "XMP-lr", "hierarchicalSubject").as_deref(),
        Some("Places|Lake")
    );
    assert_eq!(
        doc.entry("XMP-lr", "hierarchicalSubject")
            .unwrap()
            .type_name,
        "Bag"
    );
    assert_eq!(shown(&doc, "XMP-xmp", "Rating").as_deref(), Some("3"));
    assert_eq!(
        shown(&doc, "XMP-photoshop", "DateCreated").as_deref(),
        Some("2020-02-20T20:20:20")
    );
    assert!(packet(&out).contains("xmlns:lr=\"http://ns.adobe.com/lightroom/1.0/\""));
}

#[test]
fn a_removed_property_leaves_no_bytes_behind() {
    let original = with_xmp(Kind::Jpeg, PACKET, false);
    let out = apply(
        &original,
        &["rm XMP-xmpMM:History", "rm XMP-xmp:CreatorTool"],
    )
    .unwrap();
    let doc = read(&out).unwrap();
    assert!(doc.entry("XMP-xmpMM", "History[1]/action").is_none());
    assert!(doc.entry("XMP-xmp", "CreatorTool").is_none());
    assert!(doc.entry("XMP-xmp", "CreateDate").is_some());
    let p = packet(&out);
    assert!(
        !p.contains("Fixture 1.0") && !p.contains("Fixture &amp; Co"),
        "{p}"
    );
}

#[test]
fn every_format_gains_a_packet_and_keeps_its_length_where_it_can() {
    for kind in Kind::ALL {
        let original = with_exif(kind, Order::Little);
        let first = apply(&original, &["XMP-dc:title=Evening", "XMP-xmp:Rating=2"]).unwrap();
        let doc = read(&first).unwrap();
        assert!(doc.problems.is_empty(), "{kind:?}: {:?}", doc.problems);
        assert_eq!(
            shown(&doc, "XMP-dc", "title").as_deref(),
            Some("Evening"),
            "{kind:?}"
        );
        // The EXIF is untouched.
        assert_eq!(
            doc.entry("TIFF", "Make").map(|e| e.raw.clone()),
            read(&original)
                .unwrap()
                .entry("TIFF", "Make")
                .map(|e| e.raw.clone())
        );
        // A new packet is padded, so a later edit fits in it.
        let second = apply(&first, &["XMP-photoshop:City=a longer value than before"]).unwrap();
        assert_eq!(second.len(), first.len(), "{kind:?}: the packet grew");
        assert_eq!(
            image::load_from_memory(&second).unwrap().to_rgb8(),
            image::load_from_memory(&original).unwrap().to_rgb8(),
            "{kind:?}"
        );
    }
}

#[test]
fn a_compressed_png_packet_is_written_back_plain() {
    let original = with_xmp(Kind::Png, PACKET, true);
    let out = apply(&original, &["XMP-photoshop:City=Bern"]).unwrap();
    assert!(
        out.windows(15).any(|w| w == b"ph:City>Bern</p"),
        "the packet is plain text"
    );
    assert_eq!(
        shown(&read(&out).unwrap(), "XMP-photoshop", "City").as_deref(),
        Some("Bern")
    );
}

#[test]
fn strip_gps_and_serials_reach_the_xmp() {
    let packet = PACKET.replace(
        "<ph:City>",
        "<exif:GPSLatitude xmlns:exif=\"http://ns.adobe.com/exif/1.0/\">47,22.18N</exif:GPSLatitude><aux:SerialNumber xmlns:aux=\"http://ns.adobe.com/exif/1.0/aux/\">0123456</aux:SerialNumber><ph:City>",
    );
    for kind in Kind::ALL {
        let original = with_xmp(kind, &packet, false);
        let gps = edit(&original, &[Op::Strip(Preset::Gps)]).unwrap().bytes;
        assert!(
            read(&gps)
                .unwrap()
                .entry("XMP-exif", "GPSLatitude")
                .is_none(),
            "{kind:?}"
        );
        assert!(
            !gps.windows(8).any(|w| w == b"47,22.18"),
            "{kind:?}: the bytes are still there"
        );
        let serials = edit(&original, &[Op::Strip(Preset::Serials)])
            .unwrap()
            .bytes;
        assert!(read(&serials)
            .unwrap()
            .entry("XMP-aux", "SerialNumber")
            .is_none());
        assert!(read(&serials)
            .unwrap()
            .entry("XMP-exif", "GPSLatitude")
            .is_some());
    }
}

#[test]
fn what_cannot_be_written_is_refused_in_words() {
    let jpeg = with_xmp(Kind::Jpeg, PACKET, false);
    let refused = |a: &str| match apply(&jpeg, &[a]) {
        Err(Error::InvalidEdit(why)) => why,
        other => panic!("{a}: {other:?}"),
    };
    assert!(refused("XMP-xmpMM:History[1]/action=x").contains("not items of an array"));
    assert!(refused("XMP-iptcCore:CreatorContactInfo=x").contains("set one of its fields"));
    assert!(refused("XMP-iptcCore:CreatorContactInfo/CiTelWork=1").contains("has no text field"));
    assert!(refused("XMP-nonsense:thing=x").contains("not a namespace silverfish knows"));
    assert!(refused("XMP-xmp:Rating=6").contains("-1 to 5"));
    assert!(refused("XMP-xmp:CreateDate=yesterday").contains("YYYY-MM-DD"));
    assert!(refused("XMP-dc:title=bell\u{7}").contains("control characters"));
    assert!(refused("rm XMP-dc:nothing").contains("does not have it"));
    assert!(refused("rm XMP-xmpMM:History[1]/action").contains("whole properties"));

    // A property in the Extended XMP is not written; the main packet is.
    let extended = jpeg_with_extended_xmp(50, false);
    let set = format!("{}:{}=x", EXTENDED.0, EXTENDED.1);
    assert!(
        matches!(apply(&extended, &[&set]), Err(Error::InvalidEdit(w)) if w.contains("Extended XMP"))
    );
    let doc = read(&apply(&extended, &["XMP-photoshop:City=Bern"]).unwrap()).unwrap();
    assert_eq!(
        shown(&doc, "XMP-photoshop", "City").as_deref(),
        Some("Bern")
    );
    assert_eq!(
        shown(&doc, EXTENDED.0, EXTENDED.1).as_deref(),
        Some(EXTENDED.2)
    );

    // XMP that does not read is not edited; the EXIF still is.
    let broken = with_xmp(
        Kind::Jpeg,
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><open>",
        false,
    );
    assert!(
        matches!(apply(&broken, &["XMP-dc:title=x"]), Err(Error::InvalidEdit(w)) if w.contains("XMP has problems"))
    );
    assert!(apply(&broken, &["Artist=Ana"]).is_ok());
}
