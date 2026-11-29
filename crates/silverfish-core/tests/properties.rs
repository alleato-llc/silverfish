//! Randomized tests of the code that reads bytes it did not write.
//!
//! A file handed to silverfish is untrusted, and so is everything inside
//! it. No input may make a reader panic: it returns a document or an error.
//! Each parser added to the engine gets a property here.

use proptest::prelude::*;
use silverfish_core::edit::parse_assignment;
use silverfish_core::{edit, read, tiff, write_unchanged, IfdKind, Op, Preset, TagRef, Value};
use silverfish_fixtures::{exif, with_exif, Kind, Order};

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

/// A real EXIF block with some bytes changed and possibly cut short: the
/// IFD parser's input at its most plausible.
fn damaged_block() -> impl Strategy<Value = Vec<u8>> {
    (
        prop::sample::select(Order::ALL.to_vec()),
        prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..12),
        prop::option::of(any::<prop::sample::Index>()),
    )
        .prop_map(|(order, edits, cut)| {
            let mut block = exif(order);
            // Leave the header alone, so the IFDs are what gets exercised.
            for (at, byte) in edits {
                let i = 8 + at.index(block.len() - 8);
                block[i] = byte;
            }
            if let Some(cut) = cut {
                block.truncate(cut.index(block.len()));
            }
            block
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

    /// The IFD parser on any bytes after a valid header: it never panics,
    /// and every entry it keeps lies inside the block.
    #[test]
    fn any_ifd_bytes_are_read_within_the_block(
        little in any::<bool>(),
        rest in bytes(300),
    ) {
        let mut block = if little { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        block.extend(rest);
        if let Ok(parsed) = tiff::parse(&block) {
            for ifd in &parsed.ifds {
                for entry in &ifd.entries {
                    let end = entry.value_offset as usize + entry.bytes.len();
                    prop_assert!(end <= block.len(), "{} > {}", end, block.len());
                }
            }
        }
    }

    #[test]
    fn a_damaged_exif_block_never_panics_and_stays_in_bounds(block in damaged_block()) {
        if let Ok(parsed) = tiff::parse(&block) {
            prop_assert!(parsed.ifds.len() <= 16);
            for ifd in &parsed.ifds {
                for entry in &ifd.entries {
                    let at = entry.value_offset as usize;
                    prop_assert_eq!(&block[at..at + entry.bytes.len()], entry.bytes.as_slice());
                }
            }
        }
    }

    /// An edit of a damaged file never panics; what it returns reads
    /// cleanly and, for a TIFF, keeps its image data where it was.
    #[test]
    fn an_edit_of_a_damaged_file_never_panics_or_moves_its_image(data in damaged()) {
        let ops = [
            Op::Set { ifd: IfdKind::Ifd0, tag: 0x013B, value: Value::Ascii(vec!["Ana Ruiz, long enough to be appended".into()]) },
            Op::Strip(Preset::Gps),
        ];
        for op in &ops {
            if let Ok(out) = edit(&data, std::slice::from_ref(op)) {
                prop_assert!(read(&out.bytes).unwrap().problems.is_empty());
                if data.starts_with(b"II") || data.starts_with(b"MM") {
                    prop_assert!(image_data(&out.bytes) == image_data(&data));
                }
            }
        }
        let _ = edit(&data, &[Op::Strip(Preset::All)]);
    }

    /// A no-op write never panics, and anything it returns is the input,
    /// byte for byte: a damaged file is refused, never quietly shortened.
    #[test]
    fn a_no_op_write_is_the_input_or_a_refusal(data in damaged()) {
        if let Ok(out) = write_unchanged(&data) {
            prop_assert_eq!(out, data);
        }
    }

    /// Whenever a file reads with nothing unaccounted for, it also writes
    /// back unchanged: the two checks agree.
    #[test]
    fn a_fully_accounted_file_writes_back(data in damaged()) {
        if let Ok(doc) = read(&data) {
            if !doc.problems.iter().any(|p| p.contains("outside every segment")) {
                prop_assert!(write_unchanged(&data).is_ok(), "{:?}", doc.problems);
            }
        }
    }
}

/// One random edit, as text where it sets a tag.
#[derive(Clone, Debug)]
enum Step {
    Set(&'static str, String),
    Delete(&'static str),
    Strip(Preset),
}

fn step() -> impl Strategy<Value = Step> {
    let text = "[ -~]{1,120}";
    prop_oneof![
        text.prop_map(|t| Step::Set("Artist", t)),
        text.prop_map(|t| Step::Set("TIFF:Model", t)),
        text.prop_map(|t| Step::Set("Exif:LensModel", t)),
        "[ -~]{1,32}".prop_map(|t| Step::Set("IPTC:City", t)),
        text.prop_map(|t| Step::Set("IPTC:Headline", t)),
        (
            1990u32..2030,
            1u32..13,
            1u32..29,
            0u32..24,
            0u32..60,
            0u32..60
        )
            .prop_map(|(y, mo, d, h, mi, s)| Step::Set(
                "Exif:DateTimeDigitized",
                format!("{y:04}:{mo:02}:{d:02} {h:02}:{mi:02}:{s:02}")
            )),
        (1u32..64, 1u32..10).prop_map(|(n, d)| Step::Set("Exif:FNumber", format!("{n}/{d}"))),
        prop::sample::select(vec![
            "TIFF:Make",
            "Exif:FNumber",
            "Exif:ExifVersion",
            "Artist",
            "Exif:LensModel",
            "IPTC:City",
            "IPTC:Headline"
        ])
        .prop_map(Step::Delete),
        prop::sample::select(vec![Preset::Gps, Preset::Serials, Preset::All]).prop_map(Step::Strip),
    ]
}

/// Every (offset, bytes) of a file's image data, as its IFDs place it.
fn image_data(bytes: &[u8]) -> Vec<(u64, Vec<u8>)> {
    tiff::parse(bytes)
        .unwrap()
        .data_ranges(bytes.len() as u64)
        .into_iter()
        .map(|(at, n)| (at, bytes[at as usize..(at + n) as usize].to_vec()))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// Edits in any order and number, each on the last one's output: every
    /// result reads cleanly, writes back unchanged, and holds what was set.
    #[test]
    fn any_chain_of_edits_stays_readable_and_exact(
        order in prop::sample::select(Order::ALL.to_vec()),
        start in prop::sample::select(vec!["jpeg", "tiff", "tiled tiff"]),
        steps in prop::collection::vec(step(), 1..12),
    ) {
        let mut bytes = match start {
            "jpeg" => with_exif(Kind::Jpeg, order),
            "tiff" => with_exif(Kind::Tiff, order),
            _ => silverfish_fixtures::tiled_tiff(order),
        };
        let tiff = start != "jpeg";
        let data = if tiff { image_data(&bytes) } else { Vec::new() };
        for step in steps {
            let doc = read(&bytes).unwrap();
            let op = match &step {
                Step::Set(tag, value) => parse_assignment(&doc, &format!("{tag}={value}")).unwrap(),
                Step::Delete(tag) => {
                    let r = TagRef::parse(tag).unwrap();
                    let present = doc.sections.iter().any(|s| s.ifd == r.ifd && s.entries.iter().any(|e| e.tag == r.tag));
                    if !present {
                        continue;
                    }
                    Op::Delete { ifd: r.ifd, tag: r.tag }
                }
                Step::Strip(p) => Op::Strip(*p),
            };
            let out = edit(&bytes, &[op]).map_err(|e| TestCaseError::fail(format!("{step:?}: {e}")))?;
            let after = read(&out.bytes).unwrap();
            prop_assert!(after.problems.is_empty(), "{:?}", after.problems);
            prop_assert_eq!(write_unchanged(&out.bytes).unwrap(), out.bytes.clone());
            if tiff {
                prop_assert!(image_data(&out.bytes) == data, "{:?}: the image data moved", step);
            }
            if let Step::Set(tag, value) = &step {
                let r = TagRef::parse(tag).unwrap();
                let entry = after.sections.iter().filter(|s| s.ifd == r.ifd).flat_map(|s| &s.entries).find(|e| e.tag == r.tag).unwrap();
                if r.tag != 0x829D {
                    prop_assert_eq!(&entry.display, value);
                }
            }
            bytes = out.bytes;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// A Canon MakerNote of any bytes: reading never panics, the file never
    /// gets a problem from it, and every value read lies in the block.
    #[test]
    fn any_canon_makernote_reads_safely(note in bytes(400), order in prop::sample::select(Order::ALL.to_vec())) {
        let mut ifds = silverfish_fixtures::known_ifds();
        ifds[1].push((0x927C, silverfish_fixtures::Field::Undefined(note)));
        let block = silverfish_fixtures::layout(order, &ifds, &[]);
        let doc = read(&silverfish_fixtures::wrap(Kind::Jpeg, &block)).unwrap();
        prop_assert!(doc.problems.is_empty(), "{:?}", doc.problems);
        for section in doc.sections.iter().filter(|s| s.ifd == silverfish_core::IfdKind::MakerNote) {
            for e in &section.entries {
                let at = e.offset as usize;
                prop_assert_eq!(&block[at..at + e.raw.len()], e.raw.as_slice());
            }
        }
    }

    /// The Canon fixture with bytes of its MakerNote changed: still no panic.
    #[test]
    fn a_damaged_canon_makernote_reads_safely(
        order in prop::sample::select(Order::ALL.to_vec()),
        edits in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..16),
    ) {
        let mut bytes = silverfish_fixtures::with_canon_makernote(order);
        let note = read(&bytes).unwrap().entry("Exif", "MakerNote").unwrap().clone();
        let start = bytes.windows(6).position(|w| w == b"Exif\0\0").unwrap() + 6 + note.offset as usize;
        for (at, byte) in edits {
            bytes[start + at.index(note.raw.len())] = byte;
        }
        let _ = read(&bytes);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any bytes as an IPTC block read without a panic, every dataset
    /// inside the block.
    #[test]
    fn any_iptc_block_reads_within_itself(block in bytes(300)) {
        let iptc = silverfish_core::iptc::parse(&block);
        for d in &iptc.datasets {
            prop_assert!(d.offset as usize + d.stored.len() <= block.len());
        }
    }

    /// A real IPTC block damaged, and any bytes as a Photoshop APP13, read
    /// without a panic in a JPEG and a TIFF, and an IPTC edit of them is
    /// refused or reads back exactly.
    #[test]
    fn damaged_iptc_and_photoshop_resources_never_panic(
        edits in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..8),
        cut in prop::option::of(any::<prop::sample::Index>()),
        noise in bytes(200),
    ) {
        use silverfish_fixtures::iptc::{jpeg_with_iptc, known_block, tiff_with_iptc, Digest};
        let mut block = known_block(true);
        for (at, byte) in edits {
            let i = at.index(block.len());
            block[i] = byte;
        }
        if let Some(cut) = cut {
            block.truncate(cut.index(block.len()));
        }
        let mut files = vec![
            jpeg_with_iptc(&block, Digest::Current),
            tiff_with_iptc(Order::Little, &block),
        ];
        // Noise where the resources should be, and a real resource whose
        // header is damaged.
        files.push(silverfish_fixtures::iptc::jpeg_with_photoshop(&noise));
        let mut resource = b"8BIM\x04\x04\x00\x00".to_vec();
        resource.extend(noise.iter().take(4));
        resource.extend(&block);
        files.push(silverfish_fixtures::iptc::jpeg_with_photoshop(&resource));
        for file in files {
            let Ok(doc) = read(&file) else { continue };
            let Ok(op) = parse_assignment(&doc, "IPTC:City=Basel") else { continue };
            if let Ok(out) = edit(&file, &[op]) {
                let after = read(&out.bytes).unwrap();
                prop_assert_eq!(after.entry("IPTC", "City").map(|e| e.display.as_str()), Some("Basel"));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any bytes as an XMP packet, and the fixture packet damaged, read
    /// without a panic in every format: a bad packet is a problem on its
    /// own section, never on the file.
    #[test]
    fn any_xmp_packet_reads_safely(
        noise in "\\PC{0,300}",
        edits in prop::collection::vec((any::<prop::sample::Index>(), "[<>&;\"'=/a-z:#x ]"), 0..8),
        kind in prop::sample::select(Kind::ALL.to_vec()),
    ) {
        use silverfish_fixtures::xmp::{with_xmp, PACKET};
        let mut packet: Vec<char> = PACKET.chars().collect();
        for (at, c) in edits {
            let i = at.index(packet.len());
            packet[i] = c.chars().next().unwrap();
        }
        let packet: String = packet.into_iter().collect();
        for p in [noise.as_str(), packet.as_str()] {
            let doc = read(&with_xmp(kind, p, false)).unwrap();
            prop_assert!(doc.problems.is_empty(), "{:?}", doc.problems);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// XMP edits in any order and number, each on the last one's output, in
    /// any format, starting with a packet or without one: every result reads
    /// cleanly and holds what was set.
    #[test]
    fn any_chain_of_xmp_edits_stays_readable_and_exact(
        kind in prop::sample::select(Kind::ALL.to_vec()),
        with_packet in any::<bool>(),
        steps in prop::collection::vec(
            prop_oneof![
                ("[ -~]{1,60}", prop::sample::select(vec![
                    "XMP-dc:title", "XMP-photoshop:City", "XMP-xmp:CreatorTool", "XMP-photoshop:Headline",
                ])).prop_map(|(v, t)| (t, Some(v))),
                prop::sample::select(vec![
                    "XMP-dc:title", "XMP-photoshop:City", "XMP-xmp:CreatorTool", "XMP-xmpMM:History", "XMP-dc:subject",
                ]).prop_map(|t| (t, None)),
            ],
            1..10,
        ),
    ) {
        use silverfish_fixtures::xmp::{with_xmp, PACKET};
        let mut bytes = if with_packet { with_xmp(kind, PACKET, false) } else { with_exif(kind, Order::Little) };
        for (tag, value) in steps {
            let doc = read(&bytes).unwrap();
            let op = match &value {
                Some(v) => parse_assignment(&doc, &format!("{tag}={v}")).unwrap(),
                None => {
                    let (section, path) = tag.split_once(':').unwrap();
                    let present = doc.sections.iter().filter(|s| s.name == section).flat_map(|s| &s.entries)
                        .any(|e| e.name == path || e.name.starts_with(&format!("{path}[")));
                    if !present {
                        continue;
                    }
                    silverfish_core::edit::parse_removal(&doc, tag).unwrap()
                }
            };
            let out = edit(&bytes, &[op]).map_err(|e| TestCaseError::fail(format!("{tag} {value:?}: {e}")))?;
            let after = read(&out.bytes).unwrap();
            prop_assert!(after.problems.is_empty(), "{:?}", after.problems);
            let (section, path) = tag.split_once(':').unwrap();
            let shown = after.entry(section, path).map(|e| e.display.clone());
            prop_assert_eq!(shown, value.clone());
            bytes = out.bytes;
        }
    }

    /// An XMP edit of a damaged packet never panics; when it is made, the
    /// value reads back.
    #[test]
    fn an_xmp_edit_of_a_damaged_packet_never_panics(
        edits in prop::collection::vec((any::<prop::sample::Index>(), "[<>&;\"'=/a-z:# ]"), 0..6),
        kind in prop::sample::select(Kind::ALL.to_vec()),
    ) {
        use silverfish_fixtures::xmp::{with_xmp, PACKET};
        let mut packet: Vec<char> = PACKET.chars().collect();
        for (at, c) in edits {
            let i = at.index(packet.len());
            packet[i] = c.chars().next().unwrap();
        }
        let packet: String = packet.into_iter().collect();
        let bytes = with_xmp(kind, &packet, false);
        let doc = read(&bytes).unwrap();
        for text in ["XMP-photoshop:City=Bern", "XMP-dc:title=Night"] {
            let Ok(op) = parse_assignment(&doc, text) else { continue };
            if let Ok(out) = edit(&bytes, &[op]) {
                let (tag, value) = text.split_once('=').unwrap();
                let (section, path) = tag.split_once(':').unwrap();
                let after = read(&out.bytes).unwrap();
                prop_assert_eq!(after.entry(section, path).map(|e| e.display.as_str()), Some(value));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// A damaged image never panics the preview: it decodes, or it is an
    /// error.
    #[test]
    fn a_damaged_image_never_panics_the_preview(data in damaged()) {
        let _ = silverfish_core::preview::picture(&data, None);
    }
}
