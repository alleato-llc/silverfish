//! Editing: every op on the fixtures, what is kept, what is refused.

use silverfish_core::edit::{parse_assignment, parse_value};
use silverfish_core::{edit, read, write_unchanged, Error, IfdKind, Op, Preset, TagRef, Value};
use silverfish_fixtures::{
    exif, known_ifds, layout, plain, with_exif, wrap, Field, Kind, Order, KNOWN,
};

fn jpeg() -> Vec<u8> {
    with_exif(Kind::Jpeg, Order::Little)
}

fn set(bytes: &[u8], text: &str) -> Vec<u8> {
    let op = parse_assignment(&read(bytes).unwrap(), text).unwrap();
    edit(bytes, &[op]).unwrap().bytes
}

fn display(bytes: &[u8], section: &str, name: &str) -> Option<String> {
    read(bytes)
        .unwrap()
        .entry(section, name)
        .map(|e| e.display.clone())
}

#[test]
fn a_value_is_set_in_place_or_appended_and_nothing_else_moves() {
    for order in Order::ALL {
        let original = with_exif(Kind::Jpeg, order);
        let before = read(&original).unwrap();
        // Shorter, but too long to sit in the entry itself (over four
        // bytes with its NUL): it fits where the old value was.
        let shorter = set(&original, "TIFF:Model=EOS R");
        assert_eq!(display(&shorter, "TIFF", "Model").as_deref(), Some("EOS R"));
        assert_eq!(
            read(&shorter)
                .unwrap()
                .entry("TIFF", "Model")
                .unwrap()
                .offset,
            before.entry("TIFF", "Model").unwrap().offset,
            "{order:?}: a shorter value stays where it was"
        );
        // Longer: appended; every other value keeps its offset.
        let longer = set(
            &original,
            "TIFF:Model=A model name far longer than the original",
        );
        let after = read(&longer).unwrap();
        assert_ne!(
            after.entry("TIFF", "Model").unwrap().offset,
            before.entry("TIFF", "Model").unwrap().offset
        );
        for name in ["Make", "Orientation"] {
            assert_eq!(
                after.entry("TIFF", name).unwrap().offset,
                before.entry("TIFF", name).unwrap().offset
            );
        }
        for (section, name) in [("Exif", "DateTimeOriginal"), ("GPS", "GPSLatitude")] {
            assert_eq!(
                after.entry(section, name).unwrap().offset,
                before.entry(section, name).unwrap().offset,
                "{order:?}: {name} moved"
            );
        }
    }
}

#[test]
fn a_new_tag_is_added_and_a_tag_removed() {
    let added = set(&jpeg(), "Artist=Ana Ruiz");
    assert_eq!(
        display(&added, "TIFF", "Artist").as_deref(),
        Some("Ana Ruiz")
    );
    assert_eq!(display(&added, "TIFF", "Make").as_deref(), Some(KNOWN.make));

    let r = TagRef::parse("Exif:FNumber").unwrap();
    let removed = edit(
        &added,
        &[Op::Delete {
            ifd: r.ifd,
            tag: r.tag,
        }],
    )
    .unwrap();
    assert!(display(&removed.bytes, "Exif", "FNumber").is_none());
    assert_eq!(removed.changes.len(), 1);
    assert_eq!(removed.changes[0].before.as_deref(), Some("28/10"));
    assert_eq!(removed.changes[0].after, None);
}

#[test]
fn a_file_without_exif_gets_one_and_a_file_without_gps_gets_a_gps_ifd() {
    let added = set(&plain(Kind::Jpeg), "Artist=Ana Ruiz");
    assert_eq!(
        display(&added, "TIFF", "Artist").as_deref(),
        Some("Ana Ruiz")
    );
    // After JFIF's APP0, where readers expect it.
    let names: Vec<String> = read(&added)
        .unwrap()
        .container
        .iter()
        .map(|i| i.name.clone())
        .collect();
    assert_eq!(names[..3], ["SOI", "APP0", "APP1"]);

    let no_gps = edit(&jpeg(), &[Op::Strip(Preset::Gps)]).unwrap().bytes;
    let with_gps = set(&no_gps, "GPS:GPSLatitudeRef=S");
    assert_eq!(
        display(&with_gps, "GPS", "GPSLatitudeRef").as_deref(),
        Some("S")
    );
}

#[test]
fn a_stripped_location_is_gone_from_the_file_not_just_unlinked() {
    for order in Order::ALL {
        let original = with_exif(Kind::Jpeg, order);
        // The latitude's stored bytes: 40/1 44/1 5482/100, in the block's order.
        let lat = Value::Rational(KNOWN.latitude.to_vec())
            .encode(order == Order::Little)
            .2;
        assert!(original.windows(lat.len()).any(|w| w == lat));

        let stripped = edit(&original, &[Op::Strip(Preset::Gps)]).unwrap();
        let doc = read(&stripped.bytes).unwrap();
        assert!(
            doc.sections.iter().all(|s| s.ifd != IfdKind::Gps),
            "{order:?}"
        );
        assert!(
            !stripped.bytes.windows(lat.len()).any(|w| w == lat),
            "{order:?}: the bytes are still there"
        );
        assert!(
            !stripped
                .bytes
                .windows(2)
                .any(|w| w == b"N\0" || w == b"W\0"),
            "{order:?}"
        );
        assert_eq!(stripped.changes.len(), 5);
        assert_eq!(doc.entry("TIFF", "Make").unwrap().display, KNOWN.make);
    }
}

#[test]
fn serials_are_stripped_and_nothing_else() {
    let mut ifds = known_ifds();
    ifds[1].push((0xA431, Field::Ascii("012345678901")));
    ifds[1].push((0xA430, Field::Ascii("Ana Ruiz")));
    let bytes = wrap(Kind::Jpeg, &layout(Order::Little, &ifds, &[]));
    let stripped = edit(&bytes, &[Op::Strip(Preset::Serials)]).unwrap();
    assert_eq!(stripped.changes.len(), 2);
    assert!(!stripped.bytes.windows(12).any(|w| w == b"012345678901"));
    assert!(!stripped.bytes.windows(8).any(|w| w == b"Ana Ruiz"));
    assert!(display(&stripped.bytes, "Exif", "DateTimeOriginal").is_some());
}

#[test]
fn strip_all_removes_the_exif_and_keeps_what_decoders_need() {
    let stripped = edit(&jpeg(), &[Op::Strip(Preset::All)]).unwrap().bytes;
    let doc = read(&stripped).unwrap();
    assert!(doc.sections.is_empty());
    let names: Vec<&str> = doc.container.iter().map(|i| i.name.as_str()).collect();
    assert!(
        names.contains(&"APP0") && !names.contains(&"APP1"),
        "{names:?}"
    );
    // The image itself is untouched.
    assert_eq!(
        image::load_from_memory(&stripped).unwrap().to_rgb8(),
        image::load_from_memory(&jpeg()).unwrap().to_rgb8()
    );
}

#[test]
fn an_edit_that_changes_nothing_returns_the_file_as_it_was() {
    let no_gps = edit(&jpeg(), &[Op::Strip(Preset::Gps)]).unwrap().bytes;
    let again = edit(&no_gps, &[Op::Strip(Preset::Gps)]).unwrap();
    assert!(again.changes.is_empty());
    assert_eq!(again.bytes, no_gps);
    assert_eq!(write_unchanged(&no_gps).unwrap(), no_gps);
}

#[test]
fn a_makernote_keeps_its_bytes_and_its_offset_through_any_edit() {
    let mut ifds = known_ifds();
    let note: &'static [u8] = Box::leak((0u8..=199).collect::<Vec<_>>().into_boxed_slice());
    ifds[1].push((0x927C, Field::Undefined(note.to_vec())));
    let bytes = wrap(Kind::Jpeg, &layout(Order::Big, &ifds, &[]));
    let before = read(&bytes)
        .unwrap()
        .entry("Exif", "MakerNote")
        .unwrap()
        .clone();
    let edited = edit(
        &bytes,
        &[
            parse_assignment(
                &read(&bytes).unwrap(),
                "Artist=Someone with a long name indeed",
            )
            .unwrap(),
            Op::Strip(Preset::Gps),
            parse_assignment(
                &read(&bytes).unwrap(),
                "Exif:DateTimeDigitized=2026:01:02 03:04:05",
            )
            .unwrap(),
        ],
    )
    .unwrap();
    let after = read(&edited.bytes)
        .unwrap()
        .entry("Exif", "MakerNote")
        .unwrap()
        .clone();
    assert_eq!((after.offset, &after.raw), (before.offset, &before.raw));
    assert!(edited.notes.is_empty());

    // Renaming the camera of a file with a MakerNote says what that costs.
    let renamed = edit(
        &bytes,
        &[parse_assignment(&read(&bytes).unwrap(), "Model=Other").unwrap()],
    )
    .unwrap();
    assert!(
        renamed.notes[0].contains("Make and Model"),
        "{:?}",
        renamed.notes
    );
}

#[test]
fn what_cannot_be_done_is_refused_in_words() {
    let doc = read(&jpeg()).unwrap();
    let refused = |text: &str| match parse_assignment(&doc, text) {
        Err(Error::InvalidEdit(why)) => why,
        other => panic!("{text}: {other:?}"),
    };
    assert!(refused("Exif:DateTimeOriginal=yesterday").contains("YYYY:MM:DD HH:MM:SS"));
    assert!(refused("Exif:DateTimeOriginal=2026:13:01 00:00:00").contains("out of range"));
    assert!(refused("GPS:GPSLatitude=40").contains("takes 3 values"));
    assert!(refused("TIFF:Orientation=70000").contains("out of range"));
    assert!(refused("TIFF:ExifIFDPointer=8").contains("IFD pointer"));
    assert!(refused("Artist=bell\u{7}").contains("control characters"));
    assert!(refused("Exif:0x1234=x").contains("does not know its type"));
    assert!(refused("Nonsense=1").contains("not a tag"));
    assert!(refused("no equals sign").contains("TAG=VALUE"));
    assert!(
        TagRef::parse("0x010F").is_err(),
        "a number needs its section"
    );

    let gone = TagRef::parse("Exif:LensModel").unwrap();
    assert!(matches!(
        edit(&jpeg(), &[Op::Delete { ifd: gone.ifd, tag: gone.tag }]),
        Err(Error::InvalidEdit(why)) if why.contains("does not have it")
    ));
    // A damaged block is not edited.
    let mut looping = known_ifds();
    looping[0].iter_mut().find(|(t, _)| *t == 0x8769).unwrap().1 = Field::Ifd(0);
    let damaged = wrap(Kind::Jpeg, &layout(Order::Little, &looping, &[]));
    assert!(matches!(
        edit(&damaged, &[Op::Strip(Preset::Gps)]),
        Err(Error::InvalidEdit(why)) if why.contains("problems")
    ));
}

#[test]
fn a_decimal_becomes_an_exact_rational() {
    let r = TagRef::parse("Exif:FNumber").unwrap();
    assert_eq!(
        parse_value(r, "2.8", Some((5, 1))).unwrap(),
        Value::Rational(vec![(14, 5)])
    );
    assert_eq!(
        parse_value(r, "28/10", Some((5, 1))).unwrap(),
        Value::Rational(vec![(28, 10)])
    );
    let lat = TagRef::parse("GPS:GPSLatitude").unwrap();
    assert_eq!(
        parse_value(lat, "40 44 54.82", Some((5, 3))).unwrap(),
        Value::Rational(vec![(40, 1), (44, 1), (2741, 50)])
    );
}

#[test]
fn growing_past_one_segment_is_refused() {
    let huge = "x".repeat(70_000);
    let doc = read(&jpeg()).unwrap();
    let op = parse_assignment(&doc, &format!("Artist={huge}")).unwrap();
    assert!(
        matches!(edit(&jpeg(), &[op]), Err(Error::InvalidEdit(why)) if why.contains("one JPEG segment"))
    );
    let _ = exif(Order::Little);
}

#[test]
fn stripping_a_file_without_exif_adds_none() {
    for kind in [Kind::Jpeg, Kind::Png, Kind::WebP] {
        let original = plain(kind);
        for preset in [Preset::Gps, Preset::Serials] {
            let out = edit(&original, &[Op::Strip(preset)]).unwrap();
            assert!(out.changes.is_empty(), "{kind:?}");
            assert_eq!(
                out.bytes, original,
                "{kind:?} {preset:?}: something was added"
            );
        }
    }
}

#[test]
fn every_editable_entry_has_a_reference_that_set_takes_back() {
    use silverfish_core::edit::{edit_text, reference};
    for kind in Kind::ALL {
        let bytes = with_exif(kind, Order::Little);
        let doc = read(&bytes).unwrap();
        for section in &doc.sections {
            for entry in &section.entries {
                let Some(r) = reference(section, entry) else {
                    continue;
                };
                let tag = TagRef::parse(&r).unwrap_or_else(|e| panic!("{r}: {e}"));
                if tag.is_pointer() {
                    continue;
                }
                // Its own text, set back, changes nothing.
                let op = parse_assignment(&doc, &format!("{r}={}", edit_text(section, entry)))
                    .unwrap_or_else(|e| panic!("{r}: {e}"));
                match edit(&bytes, &[op]) {
                    Ok(out) => assert!(out.changes.is_empty(), "{kind:?} {r}: {:?}", out.changes),
                    // Tags the edit refuses on principle, such as how a
                    // TIFF's image is decoded.
                    Err(Error::InvalidEdit(_)) => {}
                    Err(e) => panic!("{kind:?} {r}: {e}"),
                }
            }
        }
    }
}
