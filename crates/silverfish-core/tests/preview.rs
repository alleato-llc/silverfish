//! The preview: every format decodes, turned as its orientation says and
//! scaled down, and an image that would not decode, or would take too long
//! or too much memory, is an error and never a hang or a panic.

use std::time::Duration;

use silverfish_core::edit::parse_assignment;
use silverfish_core::preview::{picture, SIDE};
use silverfish_core::{edit, read, Error};
use silverfish_fixtures::{plain, with_exif, Kind, Order, SIZE};

#[test]
fn every_format_decodes_at_its_size() {
    for kind in Kind::ALL {
        for bytes in [with_exif(kind, Order::Little), plain(kind)] {
            let p = picture(&bytes, Some(Duration::from_secs(10)))
                .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            assert_eq!((p.width, p.height), SIZE, "{kind:?}");
            assert_eq!(p.size, SIZE, "{kind:?}");
            assert_eq!(p.rgba.len(), (SIZE.0 * SIZE.1 * 4) as usize);
        }
    }
}

#[test]
fn the_orientation_turns_the_picture() {
    let original = with_exif(Kind::Jpeg, Order::Little);
    let op = parse_assignment(&read(&original).unwrap(), "TIFF:Orientation=6").unwrap();
    let turned = edit(&original, &[op]).unwrap().bytes;
    let p = picture(&turned, None).unwrap();
    assert_eq!(
        (p.width, p.height),
        (SIZE.1, SIZE.0),
        "a quarter turn swaps the sides"
    );
}

#[test]
fn a_large_image_is_scaled_down() {
    let img = image::RgbImage::from_fn(2000, 1000, |x, y| image::Rgb([x as u8, y as u8, 0]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let p = picture(png.get_ref(), None).unwrap();
    assert_eq!((p.width, p.height), (SIDE, SIDE / 2));
    assert_eq!(p.size, (2000, 1000));
}

#[test]
fn what_will_not_decode_is_an_error() {
    // Damaged.
    let mut jpeg = plain(Kind::Jpeg);
    let n = jpeg.len();
    jpeg.truncate(n / 3);
    jpeg.extend([0xFF, 0xD9]);
    assert!(matches!(
        picture(&jpeg, Some(Duration::from_secs(10))),
        Err(Error::Malformed(_))
    ));
    assert!(picture(b"not an image", None).is_err());

    // A PNG that claims to be 100,000 pixels a side is refused before any
    // memory is spent on it.
    let mut png = plain(Kind::Png);
    png[16..20].copy_from_slice(&100_000u32.to_be_bytes());
    png[20..24].copy_from_slice(&100_000u32.to_be_bytes());
    let started = std::time::Instant::now();
    assert!(picture(&png, None).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));

    // A deadline that passes is an error, not a wait: no decoder finishes a
    // 2000 by 1000 PNG in no time at all.
    let img = image::RgbImage::from_fn(2000, 1000, |x, y| image::Rgb([x as u8, y as u8, 7]));
    let mut big = std::io::Cursor::new(Vec::new());
    img.write_to(&mut big, image::ImageFormat::Png).unwrap();
    assert!(matches!(
        picture(big.get_ref(), Some(Duration::ZERO)),
        Err(Error::Malformed(why)) if why.contains("abandoned")
    ));
}
