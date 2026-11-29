//! Reading EXIF: the known values, where they came from, a second reader's
//! agreement, and what happens when a block lies.

use std::io::{BufReader, Cursor};

use silverfish_core::{read, write_unchanged, IfdKind, Value};
use silverfish_fixtures::{
    exif, known_ifds, layout, plain, with_exif, wrap, Field, Kind, Order, KNOWN,
};

/// Where each format keeps its EXIF block, as the document names it.
fn source(kind: Kind) -> &'static str {
    match kind {
        Kind::Jpeg => "APP1",
        Kind::Png => "eXIf",
        Kind::WebP => "EXIF",
        Kind::Tiff => "file",
    }
}

#[test]
fn every_format_gives_the_known_values_typed() {
    for kind in Kind::ALL {
        for order in Order::ALL {
            let what = format!("{kind:?} {order:?}");
            let doc = read(&with_exif(kind, order)).unwrap();
            assert!(doc.problems.is_empty(), "{what}: {:?}", doc.problems);
            let names: Vec<&str> = doc.sections.iter().map(|s| s.name.as_str()).collect();
            assert_eq!(names, ["TIFF", "Exif", "GPS"], "{what}");
            assert!(
                doc.sections.iter().all(|s| s.source == source(kind)),
                "{what}"
            );

            let get = |section, name| {
                doc.entry(section, name)
                    .unwrap_or_else(|| panic!("{what}: {section} {name}"))
            };
            assert_eq!(
                get("TIFF", "Make").value,
                Value::Ascii(vec![KNOWN.make.into()])
            );
            assert_eq!(get("TIFF", "Model").display, KNOWN.model);
            assert_eq!(
                get("TIFF", "Orientation").value,
                Value::Short(vec![KNOWN.orientation])
            );
            assert_eq!(
                get("Exif", "FNumber").value,
                Value::Rational(vec![KNOWN.f_number])
            );
            assert_eq!(get("Exif", "ExposureTime").display, "1/125");
            assert_eq!(get("Exif", "ExifVersion").type_name, "UNDEFINED");
            assert_eq!(get("Exif", "ExifVersion").display, "0232");
            assert_eq!(
                get("Exif", "DateTimeOriginal").display,
                KNOWN.date_time_original
            );
            assert_eq!(
                get("GPS", "GPSVersionID").value,
                Value::Byte(KNOWN.gps_version.to_vec())
            );
            assert_eq!(get("GPS", "GPSLatitude").display, "40\u{b0} 44' 54.82\"");
            assert_eq!(get("GPS", "GPSLongitude").display, "73\u{b0} 59' 10.56\"");
        }
    }
}

#[test]
fn every_entry_remembers_its_original_bytes_and_where_they_are() {
    // In a JPEG, PNG or WebP the block is exactly what `exif` builds; in a
    // TIFF file the block is the file. Each entry's offset must point at
    // its own bytes there.
    for order in Order::ALL {
        for (kind, block) in [
            (Kind::Jpeg, exif(order)),
            (Kind::Png, exif(order)),
            (Kind::WebP, exif(order)),
            (Kind::Tiff, with_exif(Kind::Tiff, order)),
        ] {
            let doc = read(&with_exif(kind, order)).unwrap();
            for section in &doc.sections {
                for entry in &section.entries {
                    let at = entry.offset as usize;
                    assert_eq!(
                        &block[at..at + entry.raw.len()],
                        entry.raw.as_slice(),
                        "{kind:?} {order:?} {}",
                        entry.name
                    );
                }
            }
            let make = doc.entry("TIFF", "Make").unwrap();
            assert_eq!(make.raw, b"Canon\0");
        }
    }
}

#[test]
fn a_tiff_files_first_ifd_holds_its_image_tags_too() {
    let doc = read(&with_exif(Kind::Tiff, Order::Big)).unwrap();
    assert_eq!(
        doc.entry("TIFF", "ImageWidth").unwrap().value,
        Value::Long(vec![32])
    );
    assert!(doc.entry("TIFF", "StripOffsets").is_some());
}

#[test]
fn a_file_without_exif_has_no_sections_and_says_so() {
    for kind in [Kind::Jpeg, Kind::Png, Kind::WebP] {
        let doc = read(&plain(kind)).unwrap();
        assert!(doc.sections.is_empty(), "{kind:?}");
        let lines = silverfish_core::report::show_lines(&doc, std::path::Path::new("x"));
        assert_eq!(lines.last().unwrap(), "No EXIF metadata.");
    }
}

/// A canonical form for comparing two readers' values.
fn canonical(value: &Value) -> String {
    match value {
        Value::Ascii(parts) => parts.join("\0"),
        Value::Rational(v) => format!("{v:?}"),
        Value::SRational(v) => format!("{v:?}"),
        Value::Byte(v) | Value::Undefined(v) => format!("{v:?}"),
        Value::Short(v) => format!("{:?}", v.iter().map(|&x| u64::from(x)).collect::<Vec<_>>()),
        Value::Long(v) => format!("{:?}", v.iter().map(|&x| u64::from(x)).collect::<Vec<_>>()),
        other => format!("{other:?}"),
    }
}

fn canonical_kamadak(value: &exif::Value) -> String {
    use exif::Value as K;
    match value {
        K::Ascii(parts) => parts
            .iter()
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect::<Vec<_>>()
            .join("\0"),
        K::Rational(v) => format!(
            "{:?}",
            v.iter().map(|r| (r.num, r.denom)).collect::<Vec<_>>()
        ),
        K::SRational(v) => format!(
            "{:?}",
            v.iter().map(|r| (r.num, r.denom)).collect::<Vec<_>>()
        ),
        K::Byte(v) | K::Undefined(v, _) => format!("{v:?}"),
        K::Short(v) => format!("{:?}", v.iter().map(|&x| u64::from(x)).collect::<Vec<_>>()),
        K::Long(v) => format!("{:?}", v.iter().map(|&x| u64::from(x)).collect::<Vec<_>>()),
        other => format!("{other:?}"),
    }
}

#[test]
fn kamadak_exif_reads_exactly_what_silverfish_reads() {
    use exif::{Context, In};
    for kind in Kind::ALL {
        for order in Order::ALL {
            let what = format!("{kind:?} {order:?}");
            let bytes = with_exif(kind, order);
            let theirs = exif::Reader::new()
                .read_from_container(&mut BufReader::new(Cursor::new(&bytes)))
                .unwrap();
            let ours = read(&bytes).unwrap();
            let mut compared = 0;
            for field in theirs.fields() {
                let kind_of = match (field.tag.context(), field.ifd_num) {
                    (Context::Tiff, In::PRIMARY) => IfdKind::Ifd0,
                    (Context::Tiff, In::THUMBNAIL) => IfdKind::Ifd1,
                    (Context::Exif, _) => IfdKind::Exif,
                    (Context::Gps, _) => IfdKind::Gps,
                    (Context::Interop, _) => IfdKind::Interop,
                    other => panic!("{what}: {other:?}"),
                };
                let entry = ours
                    .sections
                    .iter()
                    .filter(|s| s.ifd == kind_of)
                    .flat_map(|s| &s.entries)
                    .find(|e| e.tag == field.tag.number())
                    .unwrap_or_else(|| panic!("{what}: silverfish lacks {}", field.tag));
                assert_eq!(
                    canonical(&entry.value),
                    canonical_kamadak(&field.value),
                    "{what}: {}",
                    field.tag
                );
                compared += 1;
            }
            // kamadak-exif treats IFD pointers as structure and does not
            // list them; silverfish keeps them as the entries they are.
            let pointer = |ifd: IfdKind, tag: u16| {
                silverfish_core::tiff::POINTERS
                    .iter()
                    .any(|&(from, t, _)| from == ifd && t == tag)
            };
            let total = ours
                .sections
                .iter()
                .flat_map(|s| s.entries.iter().map(move |e| (s.ifd, e.tag)))
                .filter(|&(ifd, tag)| !pointer(ifd, tag))
                .count();
            assert_eq!(compared, total, "{what}: the readers saw different entries");
        }
    }
}

#[test]
fn a_no_op_write_gives_back_the_same_bytes() {
    for kind in Kind::ALL {
        for bytes in [
            with_exif(kind, Order::Little),
            with_exif(kind, Order::Big),
            plain(kind),
        ] {
            assert_eq!(write_unchanged(&bytes).unwrap(), bytes, "{kind:?}");
        }
    }
}

// --- when the block lies ------------------------------------------------------

/// The known IFDs with `change` applied, laid out and placed in a file of
/// `kind`.
fn broken(kind: Kind, change: impl Fn(&mut Vec<silverfish_fixtures::Ifd>)) -> Vec<u8> {
    let mut ifds = known_ifds();
    change(&mut ifds);
    wrap(kind, &layout(Order::Little, &ifds, &[]))
}

#[test]
fn an_ifd_that_points_back_at_itself_is_read_once() {
    // The Exif pointer leads back to IFD0.
    let bytes = broken(Kind::Jpeg, |ifds| {
        let pointer = ifds[0].iter_mut().find(|(tag, _)| *tag == 0x8769).unwrap();
        pointer.1 = Field::Ifd(0);
    });
    let doc = read(&bytes).unwrap();
    assert!(
        doc.problems.iter().any(|p| p.contains("already read")),
        "{:?}",
        doc.problems
    );
    assert_eq!(doc.entry("TIFF", "Make").unwrap().display, "Canon");
    assert_eq!(doc.entry("GPS", "GPSLatitudeRef").unwrap().display, "N");
}

#[test]
fn a_value_outside_the_block_is_a_problem_and_the_rest_still_reads() {
    let bytes = broken(Kind::Png, |ifds| {
        // 100 rationals, at an offset far past the end.
        ifds[1].push((
            0x9204,
            Field::Raw {
                type_code: 10,
                count: 100,
                field: [0x00, 0xFF, 0xFF, 0x7F],
            },
        ));
    });
    let doc = read(&bytes).unwrap();
    assert!(
        doc.problems
            .iter()
            .any(|p| p.contains("0x9204") && p.contains("outside")),
        "{:?}",
        doc.problems
    );
    assert!(doc.entry("Exif", "ExposureBiasValue").is_none());
    assert_eq!(doc.entry("Exif", "FNumber").unwrap().display, "28/10");
}

#[test]
fn a_count_too_large_for_any_block_is_refused_without_overflow() {
    let bytes = broken(Kind::WebP, |ifds| {
        ifds[0].push((
            0x010E,
            Field::Raw {
                type_code: 12,
                count: u32::MAX,
                field: [0, 0, 0, 8],
            },
        ));
    });
    let doc = read(&bytes).unwrap();
    assert!(
        doc.problems.iter().any(|p| p.contains("0x010E")),
        "{:?}",
        doc.problems
    );
}

#[test]
fn an_unknown_type_is_kept_as_its_field() {
    let bytes = broken(Kind::Jpeg, |ifds| {
        ifds[0].push((
            0xABCD,
            Field::Raw {
                type_code: 99,
                count: 3,
                field: [1, 2, 3, 4],
            },
        ));
    });
    let doc = read(&bytes).unwrap();
    let entry = doc.entry("TIFF", "Tag 0xABCD").unwrap();
    assert_eq!(
        entry.value,
        Value::Unknown {
            code: 99,
            field: vec![1, 2, 3, 4]
        }
    );
    assert!(doc.problems.is_empty(), "{:?}", doc.problems);
}

#[test]
fn an_entry_table_longer_than_the_block_is_a_problem_not_a_read() {
    // IFD0 claims 0xFFFF entries.
    let mut block = exif(Order::Little);
    block[8..10].copy_from_slice(&0xFFFFu16.to_le_bytes());
    let doc = read(&wrap(Kind::Jpeg, &block)).unwrap();
    assert!(doc.sections.is_empty());
    assert!(
        doc.problems.iter().any(|p| p.contains("65535 entries")),
        "{:?}",
        doc.problems
    );
}

#[test]
fn a_block_that_is_not_tiff_is_reported_and_the_file_still_shown() {
    let doc = read(&wrap(Kind::Jpeg, b"not a TIFF block at all")).unwrap();
    assert!(doc.sections.is_empty());
    assert_eq!(doc.problems, ["APP1: malformed file: not a TIFF header"]);
    assert!(doc.container.iter().any(|item| item.name == "APP1"));
}

#[test]
fn text_from_the_file_cannot_drive_a_terminal() {
    let bytes = broken(Kind::Jpeg, |ifds| {
        let model = ifds[0].iter_mut().find(|(tag, _)| *tag == 0x0110).unwrap();
        model.1 = Field::Ascii("EOS\u{1b}]0;owned\u{7}\u{202e}");
    });
    let doc = read(&bytes).unwrap();
    // The value is kept as stored...
    assert_eq!(
        doc.entry("TIFF", "Model").unwrap().display,
        "EOS\u{1b}]0;owned\u{7}\u{202e}"
    );
    // ...and shown escaped.
    let lines = silverfish_core::report::show_lines(&doc, std::path::Path::new("x.jpg"));
    let model = lines.iter().find(|l| l.contains("Model")).unwrap();
    assert!(
        model.ends_with("EOS\\u{1b}]0;owned\\u{7}\\u{202e}"),
        "{model}"
    );
    assert!(!lines.concat().chars().any(char::is_control));
}
