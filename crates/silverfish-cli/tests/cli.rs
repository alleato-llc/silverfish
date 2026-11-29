//! The command line, by running the binary.

use std::path::Path;
use std::process::{Command, Output};

use silverfish_fixtures::{with_exif, Kind, Order};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_silverfish"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn workdir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, kind) in [
        ("photo.jpg", Kind::Jpeg),
        ("photo.png", Kind::Png),
        ("photo.webp", Kind::WebP),
        ("photo.tiff", Kind::Tiff),
    ] {
        std::fs::write(dir.path().join(name), with_exif(kind, Order::Little)).unwrap();
    }
    std::fs::write(dir.path().join("notes.txt"), b"not an image").unwrap();
    dir
}

#[test]
fn show_lists_the_container_on_stdout() {
    let dir = workdir();
    for (name, label, carrier) in [
        ("photo.jpg", "JPEG", "APP1"),
        ("photo.png", "PNG", "eXIf"),
        ("photo.webp", "WebP", "EXIF"),
        ("photo.tiff", "TIFF", "header"),
    ] {
        let out = run(dir.path(), &["show", name]);
        assert!(out.status.success(), "{name}: {}", text(&out.stderr));
        assert!(out.stderr.is_empty(), "{name}: {}", text(&out.stderr));
        let stdout = text(&out.stdout);
        let first = stdout.lines().next().unwrap();
        assert!(first.starts_with(&format!("{name}: {label}, ")), "{first}");
        assert!(
            stdout.lines().any(|l| l.trim_start().starts_with(carrier)),
            "{name}: {stdout}"
        );
    }
}

#[test]
fn show_json_is_one_document_naming_the_file() {
    let dir = workdir();
    let out = run(dir.path(), &["show", "photo.webp", "--json"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["file"], "photo.webp");
    assert_eq!(json["format"], "webp");
    assert_eq!(
        json["file_bytes"],
        std::fs::metadata(dir.path().join("photo.webp"))
            .unwrap()
            .len()
    );
    let items = json["container"].as_array().unwrap();
    assert_eq!(items[0]["name"], "VP8X");
    assert!(items
        .iter()
        .any(|i| i["name"] == "EXIF" && i["holds"] == "Exif"));
    // `holds` is left out, not null, where there is nothing to say.
    assert!(items.iter().any(|i| i.get("holds").is_none()));
}

#[test]
fn failures_are_one_line_on_stderr_with_status_1() {
    let dir = workdir();
    for (args, needle) in [
        (&["show", "missing.jpg"][..], "missing.jpg"),
        (
            &["show", "notes.txt"][..],
            "notes.txt: not a JPEG, PNG, WebP or TIFF file",
        ),
    ] {
        let out = run(dir.path(), args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err = text(&out.stderr);
        assert!(err.starts_with("silverfish: "), "{err}");
        assert!(err.contains(needle), "{err}");
        assert_eq!(err.lines().count(), 1, "{err}");
    }
}

#[test]
fn a_usage_error_is_status_2() {
    let dir = workdir();
    assert_eq!(run(dir.path(), &["show"]).status.code(), Some(2));
    assert_eq!(run(dir.path(), &["frobnicate"]).status.code(), Some(2));
    let help = run(dir.path(), &["--help"]);
    assert!(help.status.success());
    assert!(text(&help.stdout).contains("show"));
}

#[test]
fn show_prints_the_exif_by_section() {
    let dir = workdir();
    let out = run(dir.path(), &["show", "photo.jpg"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    for expected in [
        "TIFF (5 entries, from APP1)",
        "Exif (4 entries, from APP1)",
        "GPS (5 entries, from APP1)",
    ] {
        assert!(
            stdout.lines().any(|l| l == expected),
            "{expected}\n{stdout}"
        );
    }
    let make = stdout
        .lines()
        .find(|l| l.trim_start().starts_with("Make "))
        .unwrap();
    assert!(make.ends_with("Canon"), "{make}");
}

#[test]
fn show_json_carries_typed_values_and_their_offsets() {
    let dir = workdir();
    let out = run(dir.path(), &["show", "photo.tiff", "--json"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let sections = json["sections"].as_array().unwrap();
    assert_eq!(sections[0]["name"], "TIFF");
    assert_eq!(sections[0]["source"], "file");
    let gps = sections.iter().find(|s| s["name"] == "GPS").unwrap();
    let latitude = gps["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "GPSLatitude")
        .unwrap();
    assert_eq!(latitude["type"], "RATIONAL");
    assert_eq!(latitude["count"], 3);
    assert_eq!(latitude["value"]["type"], "rational");
    assert_eq!(latitude["value"]["values"][0], serde_json::json!([40, 1]));
    assert_eq!(latitude["display"], "40\u{b0} 44' 54.82\"");
    assert!(latitude["offset"].as_u64().unwrap() > 0);
    // A file with nothing wrong has no `problems` key at all.
    assert!(json.get("problems").is_none());
}
