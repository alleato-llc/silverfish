//! The fixtures are what they claim, by two readers that are not silverfish:
//! the `image` crate decodes their pixels, and kamadak-exif reads their EXIF.

use std::io::{BufReader, Cursor};

use exif::{In, Reader, Tag, Value};
use silverfish_fixtures::{pixels, plain, with_exif, Kind, Order, KNOWN, SIZE};

fn read_exif(bytes: &[u8]) -> Result<exif::Exif, exif::Error> {
    Reader::new().read_from_container(&mut BufReader::new(Cursor::new(bytes)))
}

fn ascii(exif: &exif::Exif, tag: Tag) -> String {
    let field = exif
        .get_field(tag, In::PRIMARY)
        .unwrap_or_else(|| panic!("{tag} missing"));
    match &field.value {
        Value::Ascii(parts) => String::from_utf8(parts[0].clone()).unwrap(),
        other => panic!("{tag}: {other:?}"),
    }
}

fn rationals(exif: &exif::Exif, tag: Tag) -> Vec<(u32, u32)> {
    let field = exif
        .get_field(tag, In::PRIMARY)
        .unwrap_or_else(|| panic!("{tag} missing"));
    match &field.value {
        Value::Rational(v) => v.iter().map(|r| (r.num, r.denom)).collect(),
        other => panic!("{tag}: {other:?}"),
    }
}

#[test]
fn every_fixture_decodes_to_the_known_pixels() {
    for kind in Kind::ALL {
        for bytes in [
            with_exif(kind, Order::Little),
            with_exif(kind, Order::Big),
            plain(kind),
        ] {
            let img = image::load_from_memory(&bytes)
                .unwrap_or_else(|e| panic!("{kind:?}: {e}"))
                .to_rgb8();
            assert_eq!(img.dimensions(), SIZE, "{kind:?}");
            // JPEG is lossy: close, not equal. The rest are exact.
            if kind == Kind::Jpeg {
                let worst = img
                    .as_raw()
                    .iter()
                    .zip(pixels().as_raw())
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap();
                assert!(worst < 40, "JPEG strays by {worst}");
            } else {
                assert_eq!(img, pixels(), "{kind:?}");
            }
        }
    }
}

#[test]
fn every_fixture_with_exif_carries_the_known_values() {
    for kind in Kind::ALL {
        for order in Order::ALL {
            let what = format!("{kind:?} {order:?}");
            let exif = read_exif(&with_exif(kind, order)).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(exif.little_endian(), order == Order::Little, "{what}");
            assert_eq!(ascii(&exif, Tag::Make), KNOWN.make, "{what}");
            assert_eq!(ascii(&exif, Tag::Model), KNOWN.model, "{what}");
            assert_eq!(
                ascii(&exif, Tag::DateTimeOriginal),
                KNOWN.date_time_original,
                "{what}"
            );
            assert_eq!(rationals(&exif, Tag::FNumber), [KNOWN.f_number], "{what}");
            assert_eq!(
                rationals(&exif, Tag::ExposureTime),
                [KNOWN.exposure_time],
                "{what}"
            );
            assert_eq!(
                ascii(&exif, Tag::GPSLatitudeRef),
                KNOWN.latitude_ref,
                "{what}"
            );
            assert_eq!(rationals(&exif, Tag::GPSLatitude), KNOWN.latitude, "{what}");
            assert_eq!(
                rationals(&exif, Tag::GPSLongitude),
                KNOWN.longitude,
                "{what}"
            );
            let orientation = exif.get_field(Tag::Orientation, In::PRIMARY).unwrap();
            assert_eq!(
                orientation.value.get_uint(0),
                Some(u32::from(KNOWN.orientation)),
                "{what}"
            );
        }
    }
}

#[test]
fn a_plain_fixture_carries_no_exif() {
    for kind in Kind::ALL {
        // Most kinds have nothing for the reader to find at all. A TIFF file
        // is itself TIFF-structured, so the reader finds its image tags;
        // what it must not find is any EXIF value.
        if let Ok(exif) = read_exif(&plain(kind)) {
            assert!(
                exif.get_field(Tag::Make, In::PRIMARY).is_none()
                    && exif.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_none(),
                "{kind:?}"
            );
        }
    }
}
