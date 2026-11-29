//! ExifTool as the oracle for XMP: every XMP value ExifTool reports,
//! silverfish must read, and read the same, on the fixtures and the corpus.
//!
//! ExifTool's `-struct` JSON is flattened into silverfish's paths
//! (`History[2]/When`), and compared by group and path without regard to
//! case. silverfish shows values as stored; this adapter applies the
//! conversions ExifTool makes even with `-n` (ISO dates to EXIF's form,
//! rationals to numbers, `True` to true, GPS coordinates to degrees), and
//! the few names ExifTool gives differently from the property's. Without
//! ExifTool installed (CI) the test says so and does nothing.

use std::path::Path;
use std::process::Command;

use serde_json::Value as Json;
use silverfish_core::{read, IfdKind, Value};
use silverfish_fixtures::corpus::CorpusLoader;

fn exiftool_available() -> bool {
    Command::new("exiftool")
        .arg("-ver")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// ExifTool's XMP for the file at `path`: (group, path, value), flattened.
fn exiftool_xmp(path: &Path) -> Vec<(String, String, Json)> {
    let out = Command::new("exiftool")
        .args(["-j", "-n", "-b", "-a", "-G1", "-struct", "-XMP:all"])
        .arg(path)
        .output()
        .unwrap();
    let json: Json = serde_json::from_slice(&out.stdout).unwrap();
    let mut flat = Vec::new();
    for (key, value) in json[0].as_object().unwrap() {
        let Some((group, name)) = key.split_once(':') else {
            continue;
        };
        if !group.starts_with("XMP-") {
            continue;
        }
        flatten(group, name, value, &mut flat);
    }
    flat
}

fn flatten(group: &str, path: &str, value: &Json, out: &mut Vec<(String, String, Json)>) {
    match value {
        Json::Object(fields) => {
            for (k, v) in fields {
                flatten(group, &format!("{path}/{k}"), v, out);
            }
        }
        Json::Array(items) if items.iter().any(|i| i.is_object() || i.is_array()) => {
            for (i, item) in items.iter().enumerate() {
                flatten(group, &format!("{path}[{}]", i + 1), item, out);
            }
        }
        _ => out.push((group.to_string(), path.to_string(), value.clone())),
    }
}

/// Names ExifTool gives differently from the property's own, by group:
/// (ExifTool's, the property's).
const RENAMED: &[(&str, &str, &str)] = &[
    ("XMP-exif", "ISO", "ISOSpeedRatings"),
    ("XMP-exif", "FocalLenIn35mmFilm", "FocalLengthIn35mmFilm"),
    ("XMP-exif", "ExifImageWidth", "PixelXDimension"),
    ("XMP-exif", "ExifImageHeight", "PixelYDimension"),
    ("XMP-exif", "GPSDateTime", "GPSTimeStamp"),
    ("XMP-tiff", "ImageHeight", "ImageLength"),
    ("XMP-photoshop", "ICCProfileName", "ICCProfile"),
    ("XMP-exif", "ExposureCompensation", "ExposureBiasValue"),
    ("XMP-crs", "ColorTemperature", "Temperature"),
    ("XMP-GCamera", "HDRPMakerNote", "hdrp_makernote"),
    ("XMP-GCamera", "ShotLogData", "shot_log_data"),
];

/// The paths a property ExifTool names `path` may have in the packet: its
/// own name, and (when ExifTool renames it) the property's. A packet
/// ExifTool wrote may use ExifTool's name.
fn property_paths(group: &str, path: &str) -> Vec<String> {
    let (head, rest) = match path.find(['/', '[', '-']) {
        Some(i) => (&path[..i], &path[i..]),
        None => (path, ""),
    };
    let mut out = vec![path.to_string()];
    out.extend(
        RENAMED
            .iter()
            .filter(|(g, theirs, _)| *g == group && theirs.eq_ignore_ascii_case(head))
            .map(|(_, _, ours)| format!("{ours}{rest}")),
    );
    out
}

/// A value of silverfish's as ExifTool would give it: `name` is the
/// property's, for the APEX values ExifTool turns into an f-number and an
/// exposure time even in XMP.
fn convert(name: &str, text: &str) -> Json {
    let t = text.trim();
    if let Some(Some(v)) = rational(t)
        .or_else(|| t.parse::<f64>().ok().map(Some))
        .filter(|_| {
            matches!(
                name,
                "ApertureValue" | "MaxApertureValue" | "ShutterSpeedValue"
            )
        })
    {
        return Json::from(if name == "ShutterSpeedValue" {
            2f64.powf(-v)
        } else {
            2f64.powf(v / 2.0)
        });
    }
    if let Some(b) = match t {
        "True" | "true" => Some(true),
        "False" | "false" => Some(false),
        _ => None,
    } {
        return Json::Bool(b);
    }
    // n/d rationals, and space-separated lists of them (LensInfo).
    let parts: Vec<&str> = t.split(' ').filter(|p| !p.is_empty()).collect();
    if !parts.is_empty()
        && parts
            .iter()
            .all(|p| p.contains('/') && rational(p).is_some())
    {
        let converted: Vec<String> = parts
            .iter()
            .map(|p| match rational(p).unwrap() {
                None => "undef".to_string(),
                Some(x) => trim_float(x),
            })
            .collect();
        return if converted.len() == 1 {
            converted[0]
                .parse::<f64>()
                .map(Json::from)
                .unwrap_or(Json::from(converted[0].clone()))
        } else {
            Json::from(converted.join(" "))
        };
    }
    // ISO 8601 dates: 2020-02-20T20:20:20+01:00 as 2020:02:20 20:20:20+01:00.
    let b = t.as_bytes();
    if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && b[..4].iter().all(u8::is_ascii_digit) {
        let mut s = format!("{}:{}:{}", &t[..4], &t[5..7], &t[8..10]);
        if let Some(time) = t[10..].strip_prefix('T') {
            s.push(' ');
            s.push_str(time);
        }
        return Json::from(s);
    }
    // GPS coordinates: DDD,MM.mmk or DDD,MM,SSk.
    if let Some(deg) = gps(t) {
        return Json::from(deg);
    }
    Json::from(text)
}

fn rational(p: &str) -> Option<Option<f64>> {
    let (n, d) = p.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    Some((d != 0.0).then_some(n / d))
}

fn trim_float(x: f64) -> String {
    format!("{x}")
}

fn gps(t: &str) -> Option<f64> {
    let last = t.chars().last()?;
    let sign = match last {
        'N' | 'E' => 1.0,
        'S' | 'W' => -1.0,
        _ => return None,
    };
    let body = &t[..t.len() - 1];
    let parts: Vec<f64> = body
        .split(',')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let deg = match parts[..] {
        [d, m] => d + m / 60.0,
        [d, m, s] => d + m / 60.0 + s / 3600.0,
        _ => return None,
    };
    Some(sign * deg)
}

fn same(ours: &Json, theirs: &Json) -> bool {
    if ours == theirs {
        return true;
    }
    match (ours, theirs) {
        (Json::String(a), Json::Number(b)) => a
            .trim()
            .parse::<f64>()
            .ok()
            .zip(b.as_f64())
            .is_some_and(|(a, b)| close(a, b)),
        (Json::Number(a), Json::Number(b)) => {
            a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| close(a, b))
        }
        (Json::Number(a), Json::String(b)) => b
            .trim()
            .parse::<f64>()
            .ok()
            .zip(a.as_f64())
            .is_some_and(|(b, a)| close(a, b)),
        (Json::String(a), Json::String(b)) => {
            // Binary as ExifTool re-encodes it; text ExifTool trims.
            let b64 = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
            b.strip_prefix("base64:").is_some_and(|b| b64(a) == b64(b)) || a.trim() == b.trim()
        }
        (Json::Array(a), Json::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
        }
        (Json::Array(a), b) if a.len() == 1 => same(&a[0], b),
        (a, Json::Array(b)) if b.len() == 1 => same(a, &b[0]),
        _ => false,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

fn disagreements(name: &str, bytes: &[u8], dir: &Path) -> (Vec<String>, usize) {
    let doc = read(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    let path = dir.join("input");
    std::fs::write(&path, bytes).unwrap();
    let theirs = exiftool_xmp(&path);
    let mut found = Vec::new();
    for section in doc.sections.iter().filter(|s| s.ifd == IfdKind::Xmp) {
        for p in &section.problems {
            found.push(format!("{name}: {}: {p}", section.name));
        }
    }
    for (group, path, value) in &theirs {
        let wants = property_paths(group, path);
        let entry = doc
            .sections
            .iter()
            .filter(|s| s.ifd == IfdKind::Xmp && s.name == *group)
            .flat_map(|s| &s.entries)
            .find(|e| wants.iter().any(|w| e.name.eq_ignore_ascii_case(w)));
        let Some(entry) = entry else {
            found.push(format!(
                "{name}: {group}:{path} = {value}: silverfish lacks it"
            ));
            continue;
        };
        let Value::Ascii(items) = &entry.value else {
            unreachable!("XMP values are text")
        };
        let ours = if items.len() == 1 && !matches!(entry.type_name, "Seq" | "Bag" | "Alt") {
            convert(&entry.name, &items[0])
        } else {
            Json::Array(items.iter().map(|i| convert(&entry.name, i)).collect())
        };
        if !same(&ours, value) {
            found.push(format!(
                "{name}: {group}:{path}: ExifTool {value}, silverfish {ours}"
            ));
        }
    }
    (found, theirs.len())
}

#[test]
fn exiftool_and_silverfish_read_the_same_xmp() {
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    let mut compared = 0;
    {
        use silverfish_fixtures::xmp::{jpeg_with_extended_xmp, with_xmp, PACKET};
        use silverfish_fixtures::Kind;
        let mut files: Vec<(String, Vec<u8>)> = Kind::ALL
            .iter()
            .map(|&k| (format!("fixture {k:?}"), with_xmp(k, PACKET, false)))
            .collect();
        files.push((
            "fixture PNG compressed".into(),
            with_xmp(Kind::Png, PACKET, true),
        ));
        files.push((
            "fixture Extended XMP".into(),
            jpeg_with_extended_xmp(50, false),
        ));
        for (name, bytes) in files {
            let (mismatches, n) = disagreements(&name, &bytes, dir.path());
            assert!(n >= 3, "{name}: only {n} values compared");
            compared += n;
            found.extend(mismatches);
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
            eprintln!("{}: {n} XMP values compared", entry.key);
        }
        compared += n;
        found.extend(mismatches);
    }
    eprintln!("{compared} XMP values compared");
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
fn exiftool_reads_every_xmp_edit_without_new_warnings() {
    use silverfish_core::edit::parse_assignment;
    use silverfish_core::{edit, Op, Preset};
    use silverfish_fixtures::xmp::{with_xmp, PACKET};
    use silverfish_fixtures::{with_exif, Kind, Order};
    if !exiftool_available() {
        eprintln!("ExifTool is not installed; skipping");
        return;
    }
    let mut files: Vec<(String, Vec<u8>)> = Kind::ALL
        .iter()
        .flat_map(|&k| {
            [
                (format!("xmp.{k:?}"), with_xmp(k, PACKET, false)),
                (format!("none.{k:?}"), with_exif(k, Order::Little)),
            ]
        })
        .collect();
    if let Some(corpus) = CorpusLoader::from_env() {
        let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
        for entry in corpus.entries().iter().filter(|e| e.group != "broken") {
            files.push((entry.key.replace('/', "-"), corpus.load(entry).unwrap()));
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut found = Vec::new();
    for (name, bytes) in &files {
        let doc = read(bytes).unwrap();
        let mut ops: Vec<Op> = [
            "XMP-dc:title=Evening on the lake",
            "XMP-dc:subject=lake, boats",
            "XMP-xmp:Rating=4",
            "XMP-photoshop:City=Genève",
        ]
        .iter()
        .map(|a| parse_assignment(&doc, a).unwrap())
        .collect();
        ops.push(Op::Strip(Preset::Gps));
        ops.push(Op::Strip(Preset::Serials));
        let out = match edit(bytes, &ops) {
            Ok(out) => out,
            // A packet continued in Extended XMP can hold what a strip
            // reaches, which silverfish refuses to touch rather than leave.
            Err(silverfish_core::Error::InvalidEdit(why)) if why.contains("Extended XMP") => {
                continue
            }
            Err(e) => panic!("{name}: {e}"),
        };
        let ext = name.rsplit('.').next().unwrap().to_ascii_lowercase();
        let ext = match ext.as_str() {
            "jpeg" => "jpg".to_string(),
            other => other.to_string(),
        };
        let (before, after) = (
            dir.path().join(format!("before.{ext}")),
            dir.path().join(format!("after.{ext}")),
        );
        std::fs::write(&before, bytes).unwrap();
        std::fs::write(&after, &out.bytes).unwrap();
        let old = exiftool_warnings(&before);
        for w in exiftool_warnings(&after) {
            if !old.contains(&w) {
                found.push(format!("{name}: a new warning: {w}"));
            }
        }
        let theirs = exiftool_xmp(&after);
        let get = |g: &str, p: &str| {
            theirs
                .iter()
                .find(|(tg, tp, _)| tg == g && tp == p)
                .map(|t| t.2.clone())
        };
        for (g, p, want) in [
            ("XMP-dc", "Title", serde_json::json!("Evening on the lake")),
            ("XMP-dc", "Subject", serde_json::json!(["lake", "boats"])),
            ("XMP-xmp", "Rating", serde_json::json!(4)),
            ("XMP-photoshop", "City", serde_json::json!("Genève")),
        ] {
            if get(g, p) != Some(want.clone()) {
                found.push(format!("{name}: ExifTool reads {g}:{p} as {:?}", get(g, p)));
            }
        }
        if theirs
            .iter()
            .any(|(g, p, _)| g == "XMP-exif" && p.starts_with("GPS") && p != "GPSVersionID")
        {
            found.push(format!("{name}: GPS is still in the XMP"));
        }
    }
    eprintln!(
        "{} files' XMP edited and read back by ExifTool",
        files.len()
    );
    assert!(found.is_empty(), "{}", found.join("\n"));
}
