//! Reading Canon MakerNotes: the values, what is refused, and that nothing
//! about them stops the rest of the file from being read or edited.

use std::path::Path;

use silverfish_core::edit::parse_assignment;
use silverfish_core::files;
use silverfish_core::storage::Memory;
use silverfish_core::{edit, read, Error, IfdKind, MetadataDoc, Op, Preset, Value};
use silverfish_fixtures::{
    known_ifds, layout, with_canon_makernote, wrap, Field, Kind, Order, KNOWN_CANON,
};

fn canon(doc: &MetadataDoc, name: &str) -> Option<Value> {
    doc.sections
        .iter()
        .filter(|s| s.ifd == IfdKind::MakerNote)
        .flat_map(|s| &s.entries)
        .find(|e| e.name == name)
        .map(|e| e.value.clone())
}

#[test]
fn every_canon_value_reads_typed_in_both_byte_orders() {
    let k = KNOWN_CANON;
    for order in Order::ALL {
        let doc = read(&with_canon_makernote(order)).unwrap();
        let names: Vec<&str> = doc.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            ["TIFF", "Exif", "GPS", "Canon", "Canon camera settings"],
            "{order:?}"
        );
        let text = |s: &str| Some(Value::Ascii(vec![s.into()]));
        assert_eq!(canon(&doc, "CanonImageType"), text(k.image_type));
        assert_eq!(canon(&doc, "CanonFirmwareVersion"), text(k.firmware));
        assert_eq!(canon(&doc, "OwnerName"), text(k.owner));
        assert_eq!(
            canon(&doc, "SerialNumber"),
            Some(Value::Long(vec![k.serial]))
        );
        assert_eq!(
            canon(&doc, "CanonModelID"),
            Some(Value::Long(vec![k.model_id]))
        );
        // A 70-byte field with leftovers past its NUL reads as its text.
        assert_eq!(canon(&doc, "LensModel"), text(k.lens));
        assert_eq!(canon(&doc, "InternalSerialNumber"), text(k.internal_serial));
        assert_eq!(canon(&doc, "FocusMode"), Some(Value::SShort(vec![1])));
        assert_eq!(canon(&doc, "SelfTimer"), Some(Value::SShort(vec![0])));
        assert_eq!(canon(&doc, "MeteringMode"), Some(Value::SShort(vec![3])));
        // Lens codes are unsigned: an RF lens's 61182 is not -4354.
        assert_eq!(canon(&doc, "LensType"), Some(Value::Short(vec![61182])));
        assert_eq!(canon(&doc, "MaxFocalLength"), Some(Value::Short(vec![105])));
        assert!(doc.problems.is_empty(), "{:?}", doc.problems);
    }
}

#[test]
fn another_makers_makernote_stays_one_opaque_entry() {
    let mut ifds = known_ifds();
    ifds[0].iter_mut().find(|(t, _)| *t == 0x010F).unwrap().1 = Field::Ascii("NIKON CORPORATION");
    ifds[1].push((
        0x927C,
        Field::Undefined(b"Nikon\0\x02\x10\0\0opaque bytes".to_vec()),
    ));
    let doc = read(&wrap(Kind::Jpeg, &layout(Order::Little, &ifds, &[]))).unwrap();
    assert!(doc.sections.iter().all(|s| s.ifd != IfdKind::MakerNote));
    assert!(doc.entry("Exif", "MakerNote").is_some());
}

#[test]
fn a_makernote_that_does_not_decode_is_reported_and_does_not_block_edits() {
    // Make says Canon, but the MakerNote is not an IFD at all.
    let mut ifds = known_ifds();
    ifds[1].push((0x927C, Field::Undefined(vec![0xFF; 40])));
    let bytes = wrap(Kind::Jpeg, &layout(Order::Little, &ifds, &[]));
    let doc = read(&bytes).unwrap();
    let section = doc.sections.iter().find(|s| s.name == "Canon").unwrap();
    assert!(
        !section.problems.is_empty(),
        "the section says what it could not read"
    );
    assert!(doc.problems.is_empty(), "the file itself has no problem");
    let edited = edit(&bytes, &[parse_assignment(&doc, "Artist=Ana").unwrap()]).unwrap();
    assert_eq!(
        read(&edited.bytes)
            .unwrap()
            .entry("TIFF", "Artist")
            .unwrap()
            .display,
        "Ana"
    );
}

#[test]
fn canon_values_survive_every_edit_and_are_never_editable() {
    let bytes = with_canon_makernote(Order::Big);
    let before = read(&bytes).unwrap();
    let edited = edit(
        &bytes,
        &[
            parse_assignment(&before, "Artist=Someone with a long enough name to append").unwrap(),
            Op::Strip(Preset::Gps),
        ],
    )
    .unwrap();
    let after = read(&edited.bytes).unwrap();
    for section in ["Canon", "Canon camera settings"] {
        let get = |doc: &MetadataDoc| {
            doc.sections
                .iter()
                .find(|s| s.name == section)
                .unwrap()
                .entries
                .clone()
        };
        assert_eq!(get(&before), get(&after), "{section}");
    }
    assert!(edited
        .changes
        .iter()
        .all(|c| !c.section.starts_with("Canon")));
    assert!(matches!(
        parse_assignment(&before, "Canon:OwnerName=Someone"),
        Err(Error::InvalidEdit(why)) if why.contains("read only")
    ));
}

#[test]
fn strip_serials_says_what_the_makernote_still_holds() {
    let bytes = with_canon_makernote(Order::Little);
    let edited = edit(&bytes, &[Op::Strip(Preset::Serials)]).unwrap();
    let note = edited.notes.join(" ");
    for held in [
        "Canon:OwnerName",
        "Canon:SerialNumber",
        "Canon:InternalSerialNumber",
    ] {
        assert!(note.contains(held), "{note}");
    }
    // strip all takes the MakerNote with everything else.
    let all = edit(&bytes, &[Op::Strip(Preset::All)]).unwrap();
    assert!(read(&all.bytes).unwrap().sections.is_empty());
}

#[test]
fn get_finds_a_canon_value_by_name() {
    let store = Memory::new();
    store.insert("canon.jpg", with_canon_makernote(Order::Little));
    let (label, entry) =
        files::get_with(&store, Path::new("canon.jpg"), "canon:lensmodel").unwrap();
    assert_eq!(label, "Canon:LensModel", "Canon's own spelling");
    assert_eq!(entry.display, KNOWN_CANON.lens);
    assert!(files::get_with(&store, Path::new("canon.jpg"), "Canon:Nothing").is_err());
}
