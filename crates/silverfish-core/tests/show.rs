//! What `show` finds in a file: its format and its container, with the
//! metadata carriers named.

use std::path::Path;

use silverfish_core::storage::Memory;
use silverfish_core::{files, read, report, Error, Format};
use silverfish_fixtures::{plain, with_exif, Kind, Order};

fn format_of(kind: Kind) -> Format {
    match kind {
        Kind::Jpeg => Format::Jpeg,
        Kind::Png => Format::Png,
        Kind::WebP => Format::WebP,
        Kind::Tiff => Format::Tiff,
    }
}

/// Where each format keeps its EXIF, as the container names it.
fn exif_item(kind: Kind) -> &'static str {
    match kind {
        Kind::Jpeg => "APP1",
        Kind::Png => "eXIf",
        Kind::WebP => "EXIF",
        Kind::Tiff => "header",
    }
}

#[test]
fn every_format_is_recognised_and_its_exif_carrier_named() {
    for kind in Kind::ALL {
        for order in Order::ALL {
            let bytes = with_exif(kind, order);
            let doc = read(&bytes).unwrap_or_else(|e| panic!("{kind:?} {order:?}: {e}"));
            assert_eq!(doc.format, format_of(kind));
            assert_eq!(doc.file_bytes, bytes.len() as u64);
            let item = doc
                .container
                .iter()
                .find(|item| item.name == exif_item(kind))
                .unwrap_or_else(|| panic!("{kind:?}: no {}", exif_item(kind)));
            let expected = match (kind, order) {
                (Kind::Tiff, Order::Little) => "TIFF header, little-endian",
                (Kind::Tiff, Order::Big) => "TIFF header, big-endian",
                _ => "Exif",
            };
            assert_eq!(item.holds.as_deref(), Some(expected), "{kind:?} {order:?}");
        }
    }
}

#[test]
fn the_container_accounts_for_every_byte() {
    // Every segment or chunk is listed with its full size, so together they
    // cover the file: nothing is skipped or counted twice. (RIFF's own
    // 12-byte header is not a chunk; WebP's sizes start after it.)
    for kind in [Kind::Jpeg, Kind::Png, Kind::WebP] {
        for bytes in [with_exif(kind, Order::Little), plain(kind)] {
            let doc = read(&bytes).unwrap();
            let listed: u64 = doc.container.iter().map(|item| item.bytes).sum();
            let header = match kind {
                Kind::Png => 8,
                Kind::WebP => 12,
                _ => 0,
            };
            assert_eq!(listed + header, bytes.len() as u64, "{kind:?}");
        }
    }
}

#[test]
fn a_plain_file_has_no_metadata_carriers() {
    for kind in [Kind::Jpeg, Kind::Png, Kind::WebP] {
        let doc = read(&plain(kind)).unwrap();
        assert!(
            doc.container.iter().all(|item| item.holds.is_none()),
            "{kind:?}: {:?}",
            doc.container
        );
    }
}

#[test]
fn other_bytes_are_refused_with_a_reason() {
    assert!(matches!(read(b"GIF89a....."), Err(Error::Unsupported(_))));
    assert!(matches!(read(b""), Err(Error::Unsupported(_))));
    // The right signature, then nothing that holds together.
    assert!(matches!(
        read(b"II*\0\xff\xff\xff\xff"),
        Err(Error::Malformed(_))
    ));
    assert!(matches!(read(b"MM\0*"), Err(Error::Malformed(_))));
}

#[test]
fn the_service_reads_through_its_source_and_names_the_file() {
    let store = Memory::new();
    store.insert("photo.jpg", with_exif(Kind::Jpeg, Order::Little));
    store.insert("notes.txt", b"not an image".to_vec());

    let doc = files::show_with(&store, Path::new("photo.jpg")).unwrap();
    assert_eq!(doc.format, Format::Jpeg);

    let err = files::show_with(&store, Path::new("notes.txt")).unwrap_err();
    assert!(err.to_string().contains("notes.txt"), "{err}");
    let err = files::show_with(&store, Path::new("missing.png")).unwrap_err();
    assert!(err.to_string().contains("missing.png"), "{err}");
}

#[test]
fn the_report_names_the_file_and_lists_each_item() {
    let bytes = with_exif(Kind::Png, Order::Little);
    let doc = read(&bytes).unwrap();
    let lines = report::show_lines(&doc, Path::new("photo.png"));
    assert_eq!(
        lines[0],
        format!(
            "photo.png: PNG, {} bytes, {} container items",
            bytes.len(),
            doc.container.len()
        )
    );
    // The container's lines come right after the first.
    for (line, item) in lines[1..].iter().zip(&doc.container) {
        assert!(line.trim_start().starts_with(&item.name), "{line}");
    }
    assert!(
        lines
            .iter()
            .any(|l| l.contains("eXIf") && l.ends_with("Exif")),
        "{lines:?}"
    );
}

#[test]
fn a_damaged_marker_never_lets_image_data_vanish_on_write() {
    // Found by the no-op property: with the 0xFF of the SOS marker damaged,
    // the container parser skips the whole scan as stray bytes. Reading
    // must say so, and a rewrite must refuse rather than drop the image.
    let mut bytes = with_exif(Kind::Jpeg, Order::Little);
    let sos = bytes
        .windows(2)
        .position(|w| w == [0xFF, 0xDA])
        .expect("a scan");
    bytes[sos] = 0x00;

    let doc = read(&bytes).unwrap();
    assert!(
        doc.problems
            .iter()
            .any(|p| p.contains("outside every segment")),
        "{:?}",
        doc.problems
    );
    assert!(matches!(
        silverfish_core::write_unchanged(&bytes),
        Err(Error::Malformed(_))
    ));
}
