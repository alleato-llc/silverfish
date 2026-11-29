//! Editing TIFF files, whose EXIF block is the file: the same edits as the
//! other formats, with the image data where it was, byte for byte, and the
//! tags it is decoded by left alone.

use silverfish_core::edit::parse_assignment;
use silverfish_core::{
    edit, read, tiff, write_unchanged, Error, IfdKind, Op, Preset, TagRef, Value,
};
use silverfish_fixtures::{
    known_ifds, layout, plain, tiled_tiff, with_exif, Field, Kind, Order, KNOWN,
};

fn pixels(bytes: &[u8]) -> image::RgbImage {
    image::load_from_memory(bytes).unwrap().to_rgb8()
}

/// Every (offset, bytes) of image data: strips, tiles, a thumbnail.
fn image_data(bytes: &[u8]) -> Vec<(u64, Vec<u8>)> {
    tiff::parse(bytes)
        .unwrap()
        .data_ranges(bytes.len() as u64)
        .into_iter()
        .map(|(at, n)| (at, bytes[at as usize..(at + n) as usize].to_vec()))
        .collect()
}

fn op(bytes: &[u8], text: &str) -> Op {
    parse_assignment(&read(bytes).unwrap(), text).unwrap()
}

fn delete(name: &str) -> Op {
    let r = TagRef::parse(name).unwrap();
    Op::Delete {
        ifd: r.ifd,
        tag: r.tag,
    }
}

fn fixtures() -> Vec<(String, Vec<u8>)> {
    Order::ALL
        .iter()
        .flat_map(|&order| {
            [
                (format!("strips {order:?}"), with_exif(Kind::Tiff, order)),
                (format!("tiles {order:?}"), tiled_tiff(order)),
            ]
        })
        .collect()
}

#[test]
fn every_edit_works_on_a_tiff_and_leaves_its_image_where_it_was() {
    for (what, original) in fixtures() {
        let data = image_data(&original);
        assert!(!data.is_empty(), "{what}: the fixture has image data");
        let ops_list = [
            // Not there yet: IFD0 grows, so its table is appended.
            vec![op(&original, "Artist=Ana Ruiz, long enough to be appended")],
            vec![op(&original, "TIFF:Model=EOS R")],
            vec![op(&original, "TIFF:XResolution=300")],
            vec![delete("Exif:FNumber")],
            vec![Op::Strip(Preset::Gps)],
            vec![Op::Strip(Preset::Serials)],
            vec![Op::Strip(Preset::All)],
            vec![Op::Strip(Preset::All), op(&original, "Artist=Ana")],
            vec![
                op(&original, "Exif:DateTimeOriginal=2020:02:20 20:20:20"),
                Op::Strip(Preset::Gps),
                op(&original, "Copyright=Ana Ruiz, all rights reserved"),
            ],
        ];
        for ops in ops_list {
            let out = edit(&original, &ops).unwrap_or_else(|e| panic!("{what} {ops:?}: {e}"));
            let after = read(&out.bytes).unwrap();
            assert!(after.problems.is_empty(), "{what}: {:?}", after.problems);
            assert_eq!(write_unchanged(&out.bytes).unwrap(), out.bytes, "{what}");
            assert_eq!(
                image_data(&out.bytes),
                data,
                "{what} {ops:?}: the image data moved or changed"
            );
            assert_eq!(
                pixels(&out.bytes),
                pixels(&original),
                "{what} {ops:?}: the image changed"
            );
        }
    }
}

#[test]
fn a_tiff_takes_the_values_it_is_given() {
    for (what, original) in fixtures() {
        let out = edit(
            &original,
            &[
                op(&original, "Artist=Ana Ruiz, long enough to be appended"),
                op(&original, "TIFF:Model=EOS R"),
            ],
        )
        .unwrap();
        let doc = read(&out.bytes).unwrap();
        let shown = |name: &str| doc.entry("TIFF", name).unwrap().display.clone();
        assert_eq!(
            shown("Artist"),
            "Ana Ruiz, long enough to be appended",
            "{what}"
        );
        assert_eq!(shown("Model"), "EOS R", "{what}");
        assert_eq!(shown("Make"), KNOWN.make, "{what}");
        assert_eq!(out.changes.len(), 2, "{what}: {:?}", out.changes);
    }
}

#[test]
fn strip_all_on_a_tiff_keeps_what_its_image_is_decoded_by() {
    for (what, original) in fixtures() {
        let out = edit(&original, &[Op::Strip(Preset::All)]).unwrap();
        let doc = read(&out.bytes).unwrap();
        let kinds: Vec<IfdKind> = doc.sections.iter().map(|s| s.ifd).collect();
        assert_eq!(kinds, [IfdKind::Ifd0], "{what}");
        for e in &doc.sections[0].entries {
            assert!(
                tiff::IMAGE_TAGS.contains(&e.tag),
                "{what}: {} survived strip all",
                e.name
            );
        }
        // What made the file says nothing any more, anywhere in it.
        assert!(
            !out.bytes
                .windows(KNOWN.model.len())
                .any(|w| w == KNOWN.model.as_bytes()),
            "{what}: the model is still in the file"
        );
        assert_eq!(pixels(&out.bytes), pixels(&original), "{what}");
    }
}

#[test]
fn a_tiff_without_exif_gets_an_exif_ifd() {
    let original = plain(Kind::Tiff);
    let out = edit(
        &original,
        &[op(&original, "Exif:DateTimeOriginal=2020:02:20 20:20:20")],
    )
    .unwrap();
    let doc = read(&out.bytes).unwrap();
    assert_eq!(
        doc.entry("Exif", "DateTimeOriginal").unwrap().display,
        "2020:02:20 20:20:20"
    );
    assert_eq!(image_data(&out.bytes), image_data(&original));
    assert_eq!(pixels(&out.bytes), pixels(&original));
}

#[test]
fn how_a_tiff_is_decoded_and_where_its_data_is_are_refused() {
    let original = with_exif(Kind::Tiff, Order::Little);
    let refused = |ops: &[Op]| match edit(&original, ops) {
        Err(Error::InvalidEdit(why)) => why,
        other => panic!("{ops:?}: {other:?}"),
    };
    assert!(refused(&[op(&original, "TIFF:StripOffsets=8")]).contains("where image data is"));
    assert!(refused(&[delete("TIFF:StripByteCounts")]).contains("where image data is"));
    assert!(refused(&[op(&original, "TIFF:Compression=5")]).contains("decoded"));
    assert!(refused(&[delete("TIFF:ImageWidth")]).contains("decoded"));

    // Outside a TIFF the decoding tags are only labels; the data tags are
    // refused everywhere.
    let jpeg = with_exif(Kind::Jpeg, Order::Little);
    let width = Op::Set {
        ifd: IfdKind::Ifd0,
        tag: 0x0100,
        value: Value::Short(vec![10]),
    };
    assert!(edit(&jpeg, &[width]).is_ok());
    let r = TagRef::parse("IFD1:0x0201").unwrap();
    assert!(matches!(
        edit(&jpeg, &[Op::Set { ifd: r.ifd, tag: r.tag, value: Value::Long(vec![8]) }]),
        Err(Error::InvalidEdit(why)) if why.contains("where image data is")
    ));
}

#[test]
fn bytes_the_ifds_do_not_account_for_are_never_written() {
    // A value placed inside the image data: freeing it must not zero the
    // pixels it shares bytes with.
    let mut ifds = known_ifds();
    let ifd0 = &mut ifds[0];
    ifd0.extend([
        (0x0100, Field::Long(vec![2])),
        (0x0101, Field::Long(vec![1])),
        (0x0102, Field::Short(vec![8, 8, 8])),
        (0x0103, Field::Short(vec![1])),
        (0x0106, Field::Short(vec![2])),
        (0x0111, Field::Tail),
        (0x0115, Field::Short(vec![3])),
        (0x0116, Field::Long(vec![1])),
        (0x0117, Field::Long(vec![6])),
        (
            0x013B,
            Field::Raw {
                type_code: 2,
                count: 6,
                field: [0; 4],
            },
        ),
    ]);
    let tail = b"Ana R\0";
    let mut bytes = layout(Order::Little, &ifds, tail);
    // Point Artist's value at the strip, which holds "Ana R\0".
    let strip = image_data(&bytes)[0].0 as u32;
    let parsed = tiff::parse(&bytes).unwrap();
    let entry = parsed.ifds[0]
        .entries
        .iter()
        .position(|e| e.tag == 0x013B)
        .unwrap();
    // Entries are stored sorted, as `layout` writes them.
    let field = parsed.ifds[0].offset as usize + 2 + 12 * entry + 8;
    bytes[field..field + 4].copy_from_slice(&strip.to_le_bytes());
    assert_eq!(
        read(&bytes)
            .unwrap()
            .entry("TIFF", "Artist")
            .unwrap()
            .display,
        "Ana R"
    );

    let out = edit(&bytes, &[delete("TIFF:Artist")]).unwrap();
    assert_eq!(image_data(&out.bytes), image_data(&bytes));
}
