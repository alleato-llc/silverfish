//! ExifTool as the oracle for IPTC: every IPTC dataset ExifTool reports,
//! silverfish must read, and read the same, on the fixtures and the corpus.
//!
//! Datasets are matched by name: ExifTool's `-D` ids leave out the record,
//! and silverfish uses ExifTool's names. Without ExifTool installed (CI)
//! the test says so and does nothing.

use std::path::Path;
use std::process::Command;

use serde_json::Value as Json;
use silverfish_core::{read, IfdKind, MetadataDoc, Value};
use silverfish_fixtures::corpus::CorpusLoader;

fn exiftool_available() -> bool {
    Command::new("exiftool")
        .arg("-ver")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// ExifTool's IPTC values for the file at `path`, by name.
fn exiftool_iptc(path: &Path) -> serde_json::Map<String, Json> {
    let out = Command::new("exiftool")
        .args(["-j", "-n", "-b", "-a", "-G1", "-IPTC:all"])
        .arg(path)
        .output()
        .unwrap();
    let json: Json = serde_json::from_slice(&out.stdout).unwrap();
    json[0]
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(k, v)| Some((k.strip_prefix("IPTC:")?.to_string(), v.clone())))
        .collect()
}

/// silverfish's value as ExifTool's JSON gives it: text as text (a list as
/// an array), numbers as numbers, binary as base64, dates and times
/// formatted as ExifTool formats them.
fn as_exiftool(display: &str, value: &Value) -> Json {
    match value {
        Value::Ascii(items) if items.len() == 1 => {
            // ExifTool formats dates and times, which silverfish's display
            // does the same way; other text is as stored.
            let item = &items[0];
            if display != item && display != "UTF8" && !display.contains(", ") {
                Json::from(display)
            } else {
                Json::from(item.as_str())
            }
        }
        Value::Ascii(items) => Json::from(items.clone()),
        Value::Short(v) if v.len() == 1 => Json::from(v[0]),
        Value::Undefined(bytes) => {
            // ExifTool's base64 for binary data.
            let mut out = String::from("base64:");
            const T: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            for chunk in bytes.chunks(3) {
                let n = chunk
                    .iter()
                    .enumerate()
                    .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
                for i in 0..4 {
                    if i <= chunk.len() {
                        out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
                    } else {
                        out.push('=');
                    }
                }
            }
            Json::from(out)
        }
        other => Json::from(other.display()),
    }
}

/// ExifTool's own readings of text: text that is a number comes back as a
/// number, and a control-character-free string otherwise.
fn same(ours: &Json, theirs: &Json) -> bool {
    if ours == theirs {
        return true;
    }
    match (ours, theirs) {
        (Json::String(a), Json::Number(b)) => a.trim().parse::<f64>().ok() == b.as_f64(),
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
        }
        // A one-item list: ExifTool gives the item.
        (Json::Array(a), b) if a.len() == 1 => same(&a[0], b),
        _ => false,
    }
}

fn disagreements(name: &str, bytes: &[u8], dir: &Path) -> (Vec<String>, usize) {
    let doc: MetadataDoc = read(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    let path = dir.join("input");
    std::fs::write(&path, bytes).unwrap();
    let theirs = exiftool_iptc(&path);
    let ours: Vec<_> = doc
        .sections
        .iter()
        .filter(|s| s.ifd == IfdKind::Iptc)
        .flat_map(|s| &s.entries)
        .collect();
    let mut found = Vec::new();
    for (key, value) in &theirs {
        match ours.iter().find(|e| e.name == *key) {
            None => found.push(format!("{name}: IPTC:{key} = {value}: silverfish lacks it")),
            Some(e) => {
                let mine = as_exiftool(&e.display, &e.value);
                if !same(&mine, value) {
                    found.push(format!(
                        "{name}: IPTC:{key}: ExifTool {value}, silverfish {mine}"
                    ));
                }
            }
        }
    }
    for e in &ours {
        if !theirs.contains_key(&e.name) {
            found.push(format!("{name}: IPTC:{}: ExifTool lacks it", e.name));
        }
    }
    (found, theirs.len())
}

#[test]
fn exiftool_and_silverfish_read_the_same_iptc() {
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    let mut compared = 0;
    {
        use silverfish_fixtures::iptc::{jpeg_with_iptc, known_block, tiff_with_iptc, Digest};
        use silverfish_fixtures::Order;
        for utf8 in [true, false] {
            let mut files = vec![(
                format!("JPEG utf8={utf8}"),
                jpeg_with_iptc(&known_block(utf8), Digest::Current),
            )];
            for order in Order::ALL {
                files.push((
                    format!("TIFF utf8={utf8} {order:?}"),
                    tiff_with_iptc(order, &known_block(utf8)),
                ));
            }
            for (name, bytes) in files {
                let (mismatches, n) = disagreements(&name, &bytes, dir.path());
                assert!(n >= 6, "{name}: only {n} values compared");
                compared += n;
                found.extend(mismatches);
            }
        }
    }
    let Some(corpus) = CorpusLoader::from_env() else {
        eprintln!("no corpus; compared the fixtures only");
        assert!(found.is_empty(), "{}", found.join("\n"));
        return;
    };
    let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
    for entry in corpus.entries().iter().filter(|e| e.group != "broken") {
        let bytes = corpus.load(entry).unwrap();
        let (mismatches, n) = disagreements(&entry.key, &bytes, dir.path());
        if n > 0 {
            eprintln!("{}: {n} IPTC values compared", entry.key);
        }
        compared += n;
        found.extend(mismatches);
    }
    eprintln!("{compared} IPTC values compared");
    assert!(
        found.is_empty(),
        "{} disagreements:\n{}",
        found.len(),
        found.join("\n")
    );
}

/// ExifTool's warnings for a file, with `-validate`.
fn exiftool_warnings(path: &Path) -> Vec<String> {
    let out = Command::new("exiftool")
        .args(["-validate", "-warning", "-a", "-s"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("Warning"))
        .map(str::to_string)
        .collect()
}

#[test]
fn exiftool_reads_every_iptc_edit_without_new_warnings() {
    use silverfish_core::edit;
    use silverfish_core::edit::parse_assignment;
    use silverfish_fixtures::iptc::{jpeg_with_iptc, known_block, tiff_with_iptc, Digest};
    use silverfish_fixtures::{plain, with_exif, Kind, Order};
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("plain.jpg".into(), plain(Kind::Jpeg)),
        ("exif.tiff".into(), with_exif(Kind::Tiff, Order::Little)),
        (
            "latin.jpg".into(),
            jpeg_with_iptc(&known_block(false), Digest::Current),
        ),
        (
            "utf8.jpg".into(),
            jpeg_with_iptc(&known_block(true), Digest::Current),
        ),
        (
            "iptc-be.tiff".into(),
            tiff_with_iptc(Order::Big, &known_block(true)),
        ),
    ];
    if let Some(corpus) = CorpusLoader::from_env() {
        let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
        for entry in corpus.entries().iter().filter(|e| e.group != "broken") {
            let bytes = corpus.load(entry).unwrap();
            let has_iptc = read(&bytes)
                .unwrap()
                .sections
                .iter()
                .any(|s| s.ifd == IfdKind::Iptc);
            if has_iptc {
                files.push((entry.key.replace('/', "-"), bytes));
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    for (name, bytes) in &files {
        let doc = read(bytes).unwrap();
        let ops: Vec<_> = [
            "IPTC:Keywords=dusk, boats, Genève",
            "IPTC:City=Genève",
            "IPTC:Headline=Evening light over the lake",
            "IPTC:DateCreated=2020:02:20",
            "IPTC:TimeCreated=20:20:20+01:00",
        ]
        .iter()
        .map(|a| parse_assignment(&doc, a).unwrap())
        .collect();
        let out = edit(bytes, &ops).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (before, after) = (
            dir.path().join(name),
            dir.path().join(format!("edited-{name}")),
        );
        std::fs::write(&before, bytes).unwrap();
        std::fs::write(&after, &out.bytes).unwrap();
        let old = exiftool_warnings(&before);
        for w in exiftool_warnings(&after) {
            if !old.contains(&w) {
                found.push(format!("{name}: a new warning: {w}"));
            }
        }
        let (a, b) = (exiftool_iptc(&before), exiftool_iptc(&after));
        let expect = [
            ("Keywords", serde_json::json!(["dusk", "boats", "Genève"])),
            ("City", serde_json::json!("Genève")),
            ("Headline", serde_json::json!("Evening light over the lake")),
            ("DateCreated", serde_json::json!("2020:02:20")),
            ("TimeCreated", serde_json::json!("20:20:20+01:00")),
        ];
        for (key, want) in &expect {
            if b.get(*key) != Some(want) {
                found.push(format!("{name}: ExifTool reads {key} as {:?}", b.get(*key)));
            }
        }
        for (key, value) in &a {
            if !expect.iter().any(|(k, _)| k == key) && b.get(key) != Some(value) {
                found.push(format!("{name}: {key} was {value}, is {:?}", b.get(key)));
            }
        }
    }
    eprintln!(
        "{} files' IPTC edited and read back by ExifTool",
        files.len()
    );
    assert!(found.is_empty(), "{}", found.join("\n"));
}
