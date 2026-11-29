//! Randomized tests of the code that reads bytes it did not write.
//!
//! A file handed to silverfish is untrusted, and so is everything inside
//! it. No input may make a reader panic: it returns a document or an error.
//! Each parser added to the engine gets a property here.

use proptest::prelude::*;
use silverfish_core::read;
use silverfish_fixtures::{with_exif, Kind, Order};

fn bytes(max: usize) -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..max)
}

/// A real fixture with some bytes changed and its end possibly cut off: the
/// inputs most likely to reach deep into a parser.
fn damaged() -> impl Strategy<Value = Vec<u8>> {
    (
        prop::sample::select(Kind::ALL.to_vec()),
        prop::sample::select(Order::ALL.to_vec()),
        prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..8),
        prop::option::of(any::<prop::sample::Index>()),
    )
        .prop_map(|(kind, order, edits, cut)| {
            let mut file = with_exif(kind, order);
            for (at, byte) in edits {
                let i = at.index(file.len());
                file[i] = byte;
            }
            if let Some(cut) = cut {
                file.truncate(cut.index(file.len()));
            }
            file
        })
}

/// Each format's signature, then anything.
fn signed() -> impl Strategy<Value = Vec<u8>> {
    let signatures: Vec<&'static [u8]> = vec![
        b"\xFF\xD8\xFF",
        b"\x89PNG\r\n\x1a\n",
        b"RIFF\x00\x00\x00\x00WEBP",
        b"II*\0",
        b"MM\0*",
    ];
    (prop::sample::select(signatures), bytes(200)).prop_map(|(sig, rest)| [sig, &rest].concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn arbitrary_bytes_never_panic(data in bytes(400)) {
        let _ = read(&data);
    }

    #[test]
    fn a_signature_then_noise_never_panics(data in signed()) {
        let _ = read(&data);
    }

    #[test]
    fn a_damaged_fixture_never_panics(data in damaged()) {
        let _ = read(&data);
    }

    /// Whatever is read, the container never claims more bytes than the
    /// file has.
    #[test]
    fn the_container_never_outgrows_the_file(data in damaged()) {
        if let Ok(doc) = read(&data) {
            let listed: u64 = doc.container.iter().map(|item| item.bytes).sum();
            prop_assert!(listed <= data.len() as u64, "{} > {}", listed, data.len());
        }
    }
}
