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
