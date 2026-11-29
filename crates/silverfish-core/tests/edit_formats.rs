//! Editing PNG and WebP files: the same edits as JPEG, and what each
//! container needs (where the EXIF chunk goes, WebP's VP8X header, what
//! `strip all` keeps).

use silverfish_core::edit::parse_assignment;
use silverfish_core::{edit, read, write_unchanged, Op, Preset, TagRef};
use silverfish_fixtures::{
    exif, plain, png_with_chunks, webp_with_alpha, with_exif, wrap, Kind, Order, KNOWN, SIZE,
};

fn set(bytes: &[u8], text: &str) -> Vec<u8> {
    let op = parse_assignment(&read(bytes).unwrap(), text).unwrap();
    edit(bytes, &[op]).unwrap().bytes
}

fn names(bytes: &[u8]) -> Vec<String> {
    read(bytes)
        .unwrap()
        .container
        .iter()
        .map(|i| i.name.clone())
        .collect()
}

fn pixels(bytes: &[u8]) -> image::RgbaImage {
    image::load_from_memory(bytes).unwrap().to_rgba8()
}

#[test]
fn every_edit_works_on_png_and_webp_and_leaves_the_image_alone() {
    for kind in [Kind::Png, Kind::WebP] {
        for order in Order::ALL {
            let what = format!("{kind:?} {order:?}");
            let original = with_exif(kind, order);
            let doc = read(&original).unwrap();
            let fnumber = TagRef::parse("Exif:FNumber").unwrap();
            for ops in [
                vec![
                    parse_assignment(&doc, "Artist=Ana Ruiz, long enough to be appended").unwrap(),
                ],
                vec![parse_assignment(&doc, "TIFF:Model=EOS R").unwrap()],
                vec![Op::Delete {
                    ifd: fnumber.ifd,
                    tag: fnumber.tag,
                }],
                vec![Op::Strip(Preset::Gps)],
                vec![Op::Strip(Preset::All)],
            ] {
                let out = edit(&original, &ops).unwrap_or_else(|e| panic!("{what} {ops:?}: {e}"));
                let after = read(&out.bytes).unwrap();
                assert!(after.problems.is_empty(), "{what}: {:?}", after.problems);
                assert_eq!(write_unchanged(&out.bytes).unwrap(), out.bytes, "{what}");
                assert_eq!(
                    pixels(&out.bytes),
                    pixels(&original),
                    "{what} {ops:?}: the image changed"
                );
            }
            let artist = set(&original, "Artist=Ana");
            assert_eq!(
                read(&artist)
                    .unwrap()
                    .entry("TIFF", "Artist")
                    .unwrap()
                    .display,
                "Ana"
            );
            assert_eq!(
                read(&artist)
                    .unwrap()
                    .entry("TIFF", "Make")
                    .unwrap()
                    .display,
                KNOWN.make
            );
        }
    }
}

#[test]
fn a_png_without_exif_gets_its_chunk_before_the_image_data() {
    let added = set(&plain(Kind::Png), "Artist=Ana");
    assert_eq!(names(&added)[..3], ["IHDR", "eXIf", "IDAT"]);
    assert_eq!(pixels(&added), pixels(&plain(Kind::Png)));
}

#[test]
fn a_chunks_exif_header_is_kept_if_it_had_one() {
    // Some writers put JPEG's Exif\0\0 in PNG's chunk, where it does not
    // belong; an edit changes the tags, not that.
    let prefixed = wrap(
        Kind::Png,
        &[b"Exif\0\0".as_slice(), &exif(Order::Little)].concat(),
    );
    let edited = set(&prefixed, "Artist=Ana");
    let at = edited.windows(4).position(|w| w == b"eXIf").unwrap();
    assert_eq!(&edited[at + 4..at + 10], b"Exif\0\0");
    assert_eq!(
        read(&edited)
            .unwrap()
            .entry("TIFF", "Artist")
            .unwrap()
            .display,
        "Ana"
    );
}

#[test]
fn a_simple_webp_becomes_extended_with_a_correct_header() {
    for (original, alpha) in [(plain(Kind::WebP), false), (webp_with_alpha(), true)] {
        let added = set(&original, "Artist=Ana");
        assert_eq!(names(&added)[0], "VP8X");
        assert!(names(&added).contains(&"EXIF".to_string()));
        let at = added.windows(4).position(|w| w == b"VP8X").unwrap() + 8;
        let flags = added[at];
        assert_eq!(flags & 0x08, 0x08, "EXIF flagged");
        assert_eq!(
            flags & 0x10 != 0,
            alpha,
            "alpha flagged exactly when the image has it"
        );
        let canvas = |i: usize| u32::from_le_bytes([added[i], added[i + 1], added[i + 2], 0]) + 1;
        assert_eq!((canvas(at + 4), canvas(at + 7)), SIZE);
        assert_eq!(pixels(&added), pixels(&original));
    }
}

#[test]
fn strip_all_keeps_what_a_png_needs_to_look_the_same() {
    let bytes = png_with_chunks(
        Order::Little,
        &[
            (*b"gAMA", &45455u32.to_be_bytes()),
            (*b"tEXt", b"Comment\0from somewhere"),
            (*b"iTXt", b"XML:com.adobe.xmp\0\0\0\0\0<x:xmpmeta/>"),
            (*b"tIME", &[7, 234, 11, 29, 10, 15, 0]),
            (*b"ktYd", b"a private chunk"),
        ],
    );
    let stripped = edit(&bytes, &[Op::Strip(Preset::All)]).unwrap();
    assert_eq!(names(&stripped.bytes), ["IHDR", "gAMA", "IDAT", "IEND"]);
    assert_eq!(pixels(&stripped.bytes), pixels(&bytes));
    let gone: Vec<&str> = stripped
        .changes
        .iter()
        .filter(|c| c.section == "Container")
        .map(|c| c.name.as_str())
        .collect();
    assert!(gone.contains(&"tEXt") && gone.contains(&"iTXt"), "{gone:?}");
}

#[test]
fn strip_all_clears_a_webps_metadata_flags() {
    let stripped = edit(
        &with_exif(Kind::WebP, Order::Big),
        &[Op::Strip(Preset::All)],
    )
    .unwrap()
    .bytes;
    assert!(!names(&stripped).contains(&"EXIF".to_string()));
    let at = stripped.windows(4).position(|w| w == b"VP8X").unwrap() + 8;
    assert_eq!(stripped[at] & 0x0C, 0, "neither EXIF nor XMP is flagged");
    assert_eq!(
        pixels(&stripped),
        pixels(&with_exif(Kind::WebP, Order::Big))
    );
}
