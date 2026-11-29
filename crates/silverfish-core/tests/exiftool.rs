//! ExifTool as the oracle for reading: every EXIF value ExifTool reports,
//! silverfish must read, and read the same.
//!
//! Values are matched by IFD and tag number (ExifTool's `-D` ids), never by
//! name: ExifTool's names differ from the specification's. With `-n`
//! ExifTool gives numbers as numbers, rationals as decimals and GPS
//! coordinates as decimal degrees, so values are compared numerically.
//!
//! It runs on every fixture and, when the corpus is present, every corpus
//! file. Without ExifTool installed (CI) it says so and does nothing.

use std::path::Path;
use std::process::Command;

use serde_json::Value as Json;
use silverfish_core::{read, Entry, IfdKind, MetadataDoc, Value};
use silverfish_fixtures::corpus::CorpusLoader;
use silverfish_fixtures::{plain, with_exif, Kind, Order};

fn exiftool_available() -> bool {
    Command::new("exiftool")
        .arg("-ver")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// ExifTool's EXIF tags for `bytes`: (IFD, tag id, value).
fn exiftool_tags(bytes: &[u8], dir: &Path) -> Vec<(IfdKind, u16, Json)> {
    let path = dir.join("input");
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new("exiftool")
        .args(["-j", "-D", "-n", "-G1", "-a", "-u"])
        .arg(&path)
        .output()
        .unwrap();
    let json: Json = serde_json::from_slice(&out.stdout).unwrap();
    let object = json[0].as_object().unwrap();
    object
        .iter()
        .filter_map(|(key, v)| {
            let ifd = match key.split(':').next()? {
                "IFD0" => IfdKind::Ifd0,
                "IFD1" => IfdKind::Ifd1,
                "ExifIFD" => IfdKind::Exif,
                "GPS" => IfdKind::Gps,
                "InteropIFD" => IfdKind::Interop,
                _ => return None,
            };
            let id = u16::try_from(v["id"].as_u64()?).ok()?;
            Some((ifd, id, v["val"].clone()))
        })
        .collect()
}

fn numbers(value: &Value) -> Option<Vec<f64>> {
    let ratio = |n: f64, d: f64| if d == 0.0 { f64::NAN } else { n / d };
    Some(match value {
        Value::Byte(v) | Value::Undefined(v) => v.iter().map(|&x| f64::from(x)).collect(),
        Value::Short(v) => v.iter().map(|&x| f64::from(x)).collect(),
        Value::Long(v) => v.iter().map(|&x| f64::from(x)).collect(),
        Value::SByte(v) => v.iter().map(|&x| f64::from(x)).collect(),
        Value::SShort(v) => v.iter().map(|&x| f64::from(x)).collect(),
        Value::SLong(v) => v.iter().map(|&x| f64::from(x)).collect(),
        Value::Float(v) => v.iter().map(|&x| f64::from(x)).collect(),
        Value::Double(v) => v.clone(),
        Value::Rational(v) => v.iter().map(|&(n, d)| ratio(n.into(), d.into())).collect(),
        Value::SRational(v) => v.iter().map(|&(n, d)| ratio(n.into(), d.into())).collect(),
        Value::Ascii(_) | Value::Unknown { .. } => return None,
    })
}

fn close(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

/// ExifTool's own conversions, which `-n` does not turn off: where ExifTool
/// reports a value converted from what is stored, compare silverfish's
/// stored value converted the same way. `None` when no conversion applies.
///
/// Each case is ExifTool documented behaviour, not a tolerance: the stored
/// value is silverfish's, and it must convert to exactly what ExifTool says.
fn through_exiftools_conversion(
    ifd: IfdKind,
    entry: &Entry,
    theirs: &Json,
    block_start: Option<u64>,
) -> Option<bool> {
    let their_number = || {
        theirs
            .as_f64()
            .or_else(|| theirs.as_str().and_then(|s| s.trim().parse().ok()))
    };
    let ours = numbers(&entry.value);
    match (ifd, entry.tag) {
        // APEX units: ApertureValue and MaxApertureValue become an f-number,
        // 2^(v/2); ShutterSpeedValue becomes seconds, 2^-v.
        (IfdKind::Exif, 0x9202 | 0x9205) => {
            let v = *ours?.first()?;
            Some(close(2f64.powf(v / 2.0), their_number()?))
        }
        (IfdKind::Exif, 0x9201) => {
            let v = *ours?.first()?;
            Some(close(2f64.powf(-v), their_number()?))
        }
        // GPSTimeStamp becomes "h:m:s", an undefined (0/0) part as 0.
        (IfdKind::Gps, 0x07) => {
            let theirs: Option<Vec<f64>> = theirs
                .as_str()?
                .split(':')
                .map(|x| x.parse().ok())
                .collect();
            let ours: Vec<f64> = ours?
                .into_iter()
                .map(|x| if x.is_nan() { 0.0 } else { x })
                .collect();
            let theirs = theirs?;
            Some(ours.len() == theirs.len() && ours.iter().zip(&theirs).all(|(a, b)| close(*a, *b)))
        }
        // The thumbnail's offset is reported from the start of the file;
        // silverfish keeps it as stored, from the start of the EXIF block.
        (IfdKind::Ifd1, 0x0201) => {
            let v = *ours?.first()?;
            Some(close(v + block_start? as f64, their_number()?))
        }
        // CFAPattern: two 16-bit dimensions, then the pattern, shown as
        // numbers. ExifTool guesses the dimensions' byte order.
        (IfdKind::Exif, 0xA302) => {
            let Value::Undefined(raw) = &entry.value else {
                return None;
            };
            let (head, pattern) = raw.split_at_checked(4)?;
            let dims = |le: bool| {
                let w = if le {
                    u16::from_le_bytes([head[0], head[1]])
                } else {
                    u16::from_be_bytes([head[0], head[1]])
                };
                let h = if le {
                    u16::from_le_bytes([head[2], head[3]])
                } else {
                    u16::from_be_bytes([head[2], head[3]])
                };
                let mut all = vec![w.to_string(), h.to_string()];
                all.extend(pattern.iter().map(u8::to_string));
                all.join(" ")
            };
            let theirs = theirs.as_str()?;
            Some(theirs == dims(true) || theirs == dims(false))
        }
        // UserComment: an 8-byte character-set code, then the text.
        (IfdKind::Exif, 0x9286) => {
            let Value::Undefined(raw) = &entry.value else {
                return None;
            };
            let text = String::from_utf8_lossy(raw.get(8..)?);
            Some(text.trim_end_matches(['\0', ' ']) == theirs.as_str()?.trim_end())
        }
        _ => None,
    }
}

/// Whether silverfish's `entry` holds what ExifTool reports as `theirs`.
fn agrees(ifd: IfdKind, entry: &Entry, theirs: &Json, block_start: Option<u64>) -> bool {
    if let Some(verdict) = through_exiftools_conversion(ifd, entry, theirs, block_start) {
        return verdict;
    }
    // A rational with a zero denominator is "undef" to ExifTool, among
    // other values.
    if let (Value::Rational(v), Some(s)) = (&entry.value, theirs.as_str()) {
        if s.split(' ').any(|t| t == "undef") {
            return s.split(' ').zip(v).all(|(t, &(n, d))| {
                if d == 0 {
                    t == "undef"
                } else {
                    t.parse::<f64>()
                        .is_ok_and(|x| close(x, f64::from(n) / f64::from(d)))
                }
            }) && s.split(' ').count() == v.len();
        }
    }
    // GPS latitude and longitude: ExifTool combines degrees, minutes and
    // seconds into decimal degrees.
    if ifd == IfdKind::Gps && matches!(entry.tag, 0x02 | 0x04 | 0x14 | 0x16) {
        if let (Some(dms), Some(t)) = (numbers(&entry.value), theirs.as_f64()) {
            if dms.len() == 3 {
                return close(dms[0] + dms[1] / 60.0 + dms[2] / 3600.0, t);
            }
        }
    }
    match theirs {
        // "(Binary data N bytes, use -b option to extract)"
        // "(Binary data N bytes, use -b option to extract)": the stored
        // bytes, or ExifTool's summary of a long list of numbers, where N is
        // the length of that list as text.
        Json::String(s) if s.starts_with("(Binary data ") => {
            let n: usize = s["(Binary data ".len()..]
                .split(' ')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(usize::MAX);
            let as_text = numbers(&entry.value).map(|v| {
                v.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
                    .len()
            });
            n == entry.raw.len() || as_text == Some(n)
        }
        Json::Number(n) => {
            let t = n.as_f64().unwrap();
            numbers(&entry.value).is_some_and(|v| v.len() == 1 && close(v[0], t))
                || text(entry).is_some_and(|s| s.trim().parse::<f64>().is_ok_and(|x| close(x, t)))
        }
        Json::String(s) => {
            let s = s.trim_end();
            if text(entry).is_some_and(|ours| ours.trim_end() == s) {
                return true;
            }
            // Text that is not valid UTF-8: ExifTool and silverfish replace
            // the invalid bytes differently, so compare the valid text, in
            // order.
            if let Value::Ascii(_) | Value::Undefined(_) = entry.value {
                if std::str::from_utf8(&entry.raw).is_err() {
                    let ours = String::from_utf8_lossy(&entry.raw);
                    let mut rest = s;
                    return ours
                        .split('\u{FFFD}')
                        .filter(|p| !p.is_empty())
                        .all(|piece| {
                            let piece = piece.trim_end_matches('\0');
                            match rest.find(piece) {
                                Some(at) => {
                                    rest = &rest[at + piece.len()..];
                                    true
                                }
                                None => false,
                            }
                        });
                }
            }
            // Several numbers, space-separated: the stored numbers, or the
            // stored bytes of a value whose type says ASCII.
            let theirs: Option<Vec<f64>> = s.split(' ').map(|x| x.parse().ok()).collect();
            if let (Value::Ascii(_), Some(theirs)) = (&entry.value, &theirs) {
                return entry.raw.len() == theirs.len()
                    && entry
                        .raw
                        .iter()
                        .zip(theirs)
                        .all(|(a, b)| close(f64::from(*a), *b));
            }
            match (numbers(&entry.value), theirs) {
                (Some(ours), Some(theirs)) => {
                    ours.len() == theirs.len()
                        && ours.iter().zip(&theirs).all(|(a, b)| close(*a, *b))
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// The entry as text, where it has a text reading: ASCII, or UNDEFINED bytes
/// that are printable (a version like `0232`).
fn text(entry: &Entry) -> Option<String> {
    match &entry.value {
        Value::Ascii(parts) => Some(parts.join(" ")),
        Value::Undefined(bytes) => std::str::from_utf8(bytes)
            .ok()
            .map(|s| s.trim_end_matches('\0').to_string()),
        _ => None,
    }
}

fn find(doc: &MetadataDoc, ifd: IfdKind, tag: u16) -> Option<&Entry> {
    doc.sections
        .iter()
        .filter(|s| s.ifd == ifd)
        .flat_map(|s| &s.entries)
        .find(|e| e.tag == tag)
}

/// Where the EXIF block starts in the file, for the offsets ExifTool reports
/// from the start of the file: after JPEG's `Exif\0\0`, or at the data of
/// WebP's `EXIF` chunk. Found here by walking the file independently of
/// silverfish.
fn exif_block_start(bytes: &[u8]) -> Option<u64> {
    let skip_header = |at: usize| {
        if bytes.get(at..at + 6) == Some(b"Exif\0\0") {
            at + 6
        } else {
            at
        }
    };
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let at = bytes.windows(6).position(|w| w == b"Exif\0\0")?;
        return Some(at as u64 + 6);
    }
    // ExifTool reports a PNG's EXIF offsets from the start of the block, as
    // stored, unlike JPEG's and WebP's.
    if bytes.starts_with(b"\x89PNG") {
        return Some(0);
    }
    if bytes.starts_with(b"RIFF") {
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
            if &bytes[at..at + 4] == b"EXIF" {
                return Some(skip_header(at + 8) as u64);
            }
            at += 8 + len + len % 2;
        }
        return None;
    }
    // A TIFF file is its own block.
    Some(0)
}

/// Every disagreement between ExifTool and silverfish on `bytes`, and how
/// many of ExifTool's values were compared.
fn disagreements(name: &str, bytes: &[u8], dir: &Path) -> (Vec<String>, usize) {
    let doc = read(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    let block_start = exif_block_start(bytes);
    let mut found = Vec::new();
    let tags = exiftool_tags(bytes, dir);
    let compared = tags.len();
    for (ifd, tag, theirs) in tags {
        match find(&doc, ifd, tag) {
            None => found.push(format!(
                "{name}: {ifd:?} 0x{tag:04X} = {theirs}: silverfish lacks it"
            )),
            Some(entry) if !agrees(ifd, entry, &theirs, block_start) => found.push(format!(
                "{name}: {ifd:?} {} (0x{tag:04X}): ExifTool {theirs}, silverfish {:?}",
                entry.name, entry.value
            )),
            Some(_) => {}
        }
    }
    (found, compared)
}

#[test]
fn exiftool_and_silverfish_read_the_same_exif() {
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping the oracle comparison");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    for kind in Kind::ALL {
        for order in Order::ALL {
            let name = format!("fixture {kind:?} {order:?}");
            let (mismatches, compared) = disagreements(&name, &with_exif(kind, order), dir.path());
            // 12 known values, not counting the IFD pointers: a run that
            // compared fewer read ExifTool's output wrong.
            assert!(compared >= 12, "{name}: only {compared} values compared");
            found.extend(mismatches);
        }
        found.extend(disagreements(&format!("fixture {kind:?} plain"), &plain(kind), dir.path()).0);
    }
    match CorpusLoader::from_env() {
        None => eprintln!("no corpus; compared the fixtures only"),
        Some(corpus) => {
            let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
            for entry in corpus.entries().iter().filter(|e| e.group != "broken") {
                let bytes = corpus.load(entry).unwrap_or_else(|e| panic!("{e}"));
                let (mismatches, compared) = disagreements(&entry.key, &bytes, dir.path());
                eprintln!("{}: {compared} values compared", entry.key);
                found.extend(mismatches);
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} disagreements:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// ExifTool's tags for a file, by `group:name`, values as numbers (`-n`).
fn exiftool_all(path: &Path) -> serde_json::Map<String, Json> {
    let out = Command::new("exiftool")
        .args(["-j", "-G1", "-a", "-u", "-n"])
        .arg(path)
        .output()
        .unwrap();
    let json: Json = serde_json::from_slice(&out.stdout).unwrap();
    json[0].as_object().unwrap().clone()
}

/// The MakerNote groups ExifTool decodes for the makers in the corpus.
const MAKERNOTE_GROUPS: [&str; 10] = [
    "Canon",
    "CanonCustom",
    "Sony",
    "Nikon",
    "NikonSettings",
    "Google",
    "Samsung",
    "FujiFilm",
    "Olympus",
    "Panasonic",
];

#[test]
fn exiftool_reads_every_edit_without_new_warnings_or_a_changed_makernote() {
    use silverfish_core::edit::parse_assignment;
    use silverfish_core::{edit, Op, Preset};
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let Some(corpus) = CorpusLoader::from_env() else {
        eprintln!("no corpus; skipping");
        return;
    };
    let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    let mut edited = 0;
    for entry in corpus.entries().iter().filter(|e| e.group != "broken") {
        let bytes = corpus.load(entry).unwrap();
        let doc = read(&bytes).unwrap();
        // Make and Model are left alone: tools decode a MakerNote by them.
        let mut ops = vec![
            parse_assignment(
                &doc,
                "Artist=Ana Ruiz, with a name long enough to be appended",
            )
            .unwrap(),
            Op::Strip(Preset::Gps),
            Op::Strip(Preset::Serials),
        ];
        if doc.entry("Exif", "DateTimeOriginal").is_some() {
            ops.push(parse_assignment(&doc, "Exif:DateTimeOriginal=2020:02:20 20:20:20").unwrap());
        }
        let out = edit(&bytes, &ops).unwrap_or_else(|e| panic!("{}: {e}", entry.key));
        let ext = entry.key.rsplit('.').next().unwrap();
        let (before, after) = (
            dir.path().join(format!("before.{ext}")),
            dir.path().join(format!("after.{ext}")),
        );
        std::fs::write(&before, &bytes).unwrap();
        std::fs::write(&after, &out.bytes).unwrap();
        let (a, b) = (exiftool_all(&before), exiftool_all(&after));
        let key = &entry.key;

        let warnings = |m: &serde_json::Map<String, Json>| -> Vec<String> {
            m.iter()
                .filter(|(k, _)| k.ends_with(":Warning"))
                .map(|(_, v)| v.to_string())
                .collect()
        };
        for w in warnings(&b) {
            if !warnings(&a).contains(&w) {
                found.push(format!("{key}: a new ExifTool warning: {w}"));
            }
        }
        if b.get("IFD0:Artist").and_then(Json::as_str)
            != Some("Ana Ruiz, with a name long enough to be appended")
        {
            found.push(format!("{key}: ExifTool does not read the new Artist"));
        }
        if b.keys().any(|k| k.starts_with("GPS:")) {
            found.push(format!("{key}: GPS is still there"));
        }
        for (k, v) in &a {
            let group = k.split(':').next().unwrap_or("");
            if MAKERNOTE_GROUPS.contains(&group) && b.get(k) != Some(v) {
                found.push(format!("{key}: MakerNote {k} was {v}, is {:?}", b.get(k)));
            }
        }
        edited += 1;
    }
    eprintln!("{edited} corpus files edited and read back by ExifTool");
    assert!(edited > 0, "the corpus has nothing to edit");
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Every Canon value silverfish reads, by ExifTool's name, against
/// ExifTool's own: both ways, so a value either reader misses shows.
fn canon_disagreements(name: &str, bytes: &[u8], dir: &Path) -> (Vec<String>, usize) {
    let doc = read(bytes).unwrap();
    let path = dir.join("canon.jpg");
    std::fs::write(&path, bytes).unwrap();
    let theirs = exiftool_all(&path);
    let ours: Vec<&Entry> = doc
        .sections
        .iter()
        .filter(|s| s.ifd == IfdKind::MakerNote)
        .flat_map(|s| &s.entries)
        .collect();
    let mut found = Vec::new();
    for entry in &ours {
        match theirs.get(&format!("Canon:{}", entry.name)) {
            None => found.push(format!("{name}: ExifTool has no Canon:{}", entry.name)),
            Some(t) if !agrees(IfdKind::MakerNote, entry, t, None) => found.push(format!(
                "{name}: Canon:{}: ExifTool {t}, silverfish {:?}",
                entry.name, entry.value
            )),
            Some(_) => {}
        }
    }
    (found, ours.len())
}

#[test]
fn exiftool_and_silverfish_read_the_same_canon_makernote() {
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    let mut compared = 0;
    if let Some(corpus) = CorpusLoader::from_env() {
        let corpus = corpus.unwrap();
        for entry in corpus.entries().iter().filter(|e| e.group != "broken") {
            let bytes = corpus.load(entry).unwrap();
            let (mismatches, n) = canon_disagreements(&entry.key, &bytes, dir.path());
            found.extend(mismatches);
            compared += n;
        }
    }
    eprintln!("{compared} Canon values compared");
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn exiftool_reads_the_canon_fixture_as_silverfish_does() {
    // The fixture is checked by ExifTool, not just by silverfish: what it
    // builds is a Canon MakerNote as ExifTool understands one.
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for order in Order::ALL {
        let name = format!("Canon fixture {order:?}");
        let (found, compared) = canon_disagreements(
            &name,
            &silverfish_fixtures::with_canon_makernote(order),
            dir.path(),
        );
        assert_eq!(compared, 7 + 18, "{name}: every value in the table");
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
}

#[test]
fn exiftool_accepts_exif_added_to_a_file_that_had_none() {
    use silverfish_core::edit;
    use silverfish_core::edit::parse_assignment;
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in [
        ("simple.webp", plain(Kind::WebP)),
        ("alpha.webp", silverfish_fixtures::webp_with_alpha()),
        ("plain.png", plain(Kind::Png)),
        ("plain.jpg", plain(Kind::Jpeg)),
    ] {
        let doc = read(&bytes).unwrap();
        let out = edit(
            &bytes,
            &[parse_assignment(&doc, "Artist=Ana Ruiz").unwrap()],
        )
        .unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, &out.bytes).unwrap();
        let tags = exiftool_all(&path);
        let warnings: Vec<_> = tags
            .iter()
            .filter(|(k, _)| k.ends_with(":Warning"))
            .collect();
        assert!(warnings.is_empty(), "{name}: {warnings:?}");
        assert_eq!(
            tags.get("IFD0:Artist").and_then(Json::as_str),
            Some("Ana Ruiz"),
            "{name}"
        );
    }
}

/// ExifTool's validation warnings for a file, as text.
fn exiftool_validation(path: &Path) -> Vec<String> {
    let out = Command::new("exiftool")
        .args(["-validate", "-warning", "-a", "-s"])
        .arg(path)
        .output()
        .unwrap();
    // The warnings themselves, not the `Validate` line that counts them.
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("Warning"))
        .map(str::to_string)
        .collect()
}

/// Where ExifTool says the image data is: every IFD's strip and tile
/// offsets and byte counts.
fn exiftool_data_layout(path: &Path) -> Json {
    let out = Command::new("exiftool")
        .args(["-j", "-n", "-b", "-a", "-G1"])
        .args([
            "-StripOffsets",
            "-StripByteCounts",
            "-TileOffsets",
            "-TileByteCounts",
        ])
        .arg(path)
        .output()
        .unwrap();
    let mut json: Json = serde_json::from_slice(&out.stdout).unwrap();
    json[0].as_object_mut().unwrap().remove("SourceFile");
    json[0].take()
}

#[test]
fn exiftool_validates_every_tiff_edit_and_finds_the_image_where_it_was() {
    use silverfish_core::edit::parse_assignment;
    use silverfish_core::{edit, Op, Preset};
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let mut files: Vec<(String, Vec<u8>)> = Order::ALL
        .iter()
        .flat_map(|&order| {
            [
                (format!("strips-{order:?}"), with_exif(Kind::Tiff, order)),
                (
                    format!("tiles-{order:?}"),
                    silverfish_fixtures::tiled_tiff(order),
                ),
            ]
        })
        .collect();
    if let Some(corpus) = CorpusLoader::from_env() {
        let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
        for entry in corpus.entries().iter().filter(|e| e.key.ends_with(".tiff")) {
            files.push((entry.key.replace('/', "-"), corpus.load(entry).unwrap()));
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    let mut edits = 0;
    for (name, bytes) in &files {
        let doc = read(bytes).unwrap();
        let artist = || {
            parse_assignment(
                &doc,
                "Artist=Ana Ruiz, with a name long enough to be appended",
            )
            .unwrap()
        };
        let before = dir.path().join(format!("{name}.tiff"));
        std::fs::write(&before, bytes).unwrap();
        let (warnings, layout) = (exiftool_validation(&before), exiftool_data_layout(&before));
        let pixels = image::load_from_memory(bytes).unwrap().to_rgb8();
        for (i, ops) in [
            vec![artist(), Op::Strip(Preset::Gps), Op::Strip(Preset::Serials)],
            vec![parse_assignment(&doc, "TIFF:Model=X").unwrap()],
            vec![Op::Strip(Preset::All)],
            vec![Op::Strip(Preset::All), artist()],
        ]
        .into_iter()
        .enumerate()
        {
            let out = edit(bytes, &ops).unwrap_or_else(|e| panic!("{name} {ops:?}: {e}"));
            let after = dir.path().join(format!("{name}-{i}.tiff"));
            std::fs::write(&after, &out.bytes).unwrap();
            for w in exiftool_validation(&after) {
                if !warnings.contains(&w) {
                    found.push(format!("{name} {ops:?}: a new warning: {w}"));
                }
            }
            if exiftool_data_layout(&after) != layout {
                found.push(format!(
                    "{name} {ops:?}: ExifTool finds the image data elsewhere"
                ));
            }
            if image::load_from_memory(&out.bytes).unwrap().to_rgb8() != pixels {
                found.push(format!("{name} {ops:?}: the image decodes differently"));
            }
            edits += 1;
        }
    }
    eprintln!(
        "{edits} edits of {} TIFF files validated by ExifTool",
        files.len()
    );
    assert!(found.is_empty(), "{}", found.join("\n"));
}
