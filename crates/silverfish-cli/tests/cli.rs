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

// --- editing ------------------------------------------------------------------

/// Run with the settings kept in `dir`, never the user's own.
fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_silverfish"))
        .current_dir(dir)
        .env("SILVERFISH_SETTINGS", dir.join("settings"))
        .args(args)
        .output()
        .unwrap()
}

fn ok(out: &Output) -> String {
    assert!(out.status.success(), "{}", text(&out.stderr));
    text(&out.stdout)
}

#[test]
fn set_get_and_restore_by_running_the_binary() {
    let dir = workdir();
    let d = dir.path();
    let original = std::fs::read(d.join("photo.jpg")).unwrap();

    let out = ok(&run_in(
        d,
        &[
            "set",
            "photo.jpg",
            "Artist=Ana Ruiz",
            "Exif:DateTimeOriginal=2020:02:20 20:20:20",
        ],
    ));
    assert!(out.contains("+ TIFF:Artist = Ana Ruiz"), "{out}");
    assert!(out.contains("kept as photo.jpg.bak"), "{out}");
    assert_eq!(std::fs::read(d.join("photo.jpg.bak")).unwrap(), original);
    assert_eq!(
        ok(&run_in(d, &["get", "photo.jpg", "Artist"])),
        "Ana Ruiz\n"
    );
    // The image is still a JPEG an independent decoder reads, pixels intact.
    assert_eq!(
        image::open(d.join("photo.jpg")).unwrap().to_rgb8(),
        image::load_from_memory(&original).unwrap().to_rgb8()
    );

    let out = ok(&run_in(d, &["set", "photo.jpg", "Artist=Someone Else"]));
    assert!(out.contains("still holds the original"), "{out}");

    let out = ok(&run_in(d, &["diff", "photo.jpg.bak", "photo.jpg"]));
    assert!(out.starts_with("2 differences"), "{out}");

    let out = ok(&run_in(d, &["restore", "photo.jpg"]));
    assert!(out.starts_with("Restored photo.jpg"), "{out}");
    assert_eq!(std::fs::read(d.join("photo.jpg")).unwrap(), original);
    assert!(!d.join("photo.jpg.bak").exists());
}

#[test]
fn the_backup_setting_and_its_flags() {
    let dir = workdir();
    let d = dir.path();
    assert_eq!(ok(&run_in(d, &["config", "backup"])), "on\n");
    ok(&run_in(d, &["config", "backup", "off"]));
    assert_eq!(ok(&run_in(d, &["config", "backup"])), "off\n");

    let out = ok(&run_in(d, &["strip", "photo.jpg", "gps"]));
    assert!(out.contains("backups are off"), "{out}");
    assert!(!d.join("photo.jpg.bak").exists());

    // A flag overrides the setting for one run.
    ok(&run_in(d, &["set", "photo.jpg", "Artist=A", "--backup"]));
    assert!(d.join("photo.jpg.bak").exists());
    let out = run_in(
        d,
        &["set", "photo.jpg", "Artist=B", "--backup", "--no-backup"],
    );
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn a_dry_run_and_out_leave_the_file_alone() {
    let dir = workdir();
    let d = dir.path();
    let original = std::fs::read(d.join("photo.jpg")).unwrap();
    let out = ok(&run_in(d, &["strip", "photo.jpg", "gps", "--dry-run"]));
    assert!(out.contains("Dry run: 5 changes"), "{out}");
    let out = ok(&run_in(
        d,
        &["rm", "photo.jpg", "Exif:FNumber", "--out", "copy.jpg"],
    ));
    assert!(
        out.contains("Saved 1 change to copy.jpg; photo.jpg is unchanged"),
        "{out}"
    );
    assert_eq!(std::fs::read(d.join("photo.jpg")).unwrap(), original);
    assert!(!d.join("photo.jpg.bak").exists());
}

#[test]
fn edits_that_cannot_be_made_say_why_and_change_nothing() {
    let dir = workdir();
    let d = dir.path();
    let original = std::fs::read(d.join("photo.jpg")).unwrap();
    for (args, needle) in [
        (
            &["set", "photo.jpg", "Exif:DateTimeOriginal=soon"][..],
            "YYYY:MM:DD",
        ),
        (
            &["rm", "photo.jpg", "Exif:LensModel"][..],
            "does not have it",
        ),
        (
            &["set", "photo.tiff", "TIFF:Compression=5"][..],
            "how this TIFF's image is decoded",
        ),
        (&["restore", "photo.jpg"][..], "no backup"),
        (&["config", "colour", "on"][..], "not a setting"),
    ] {
        let out = run_in(d, args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let err = text(&out.stderr);
        assert!(
            err.starts_with("silverfish: ") && err.contains(needle),
            "{args:?}: {err}"
        );
    }
    assert_eq!(std::fs::read(d.join("photo.jpg")).unwrap(), original);
    assert!(!d.join("photo.jpg.bak").exists());
    assert_eq!(
        run_in(d, &["strip", "photo.jpg", "everything"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn canon_values_are_shown_got_and_never_set() {
    let dir = workdir();
    let d = dir.path();
    std::fs::write(
        d.join("canon.jpg"),
        silverfish_fixtures::with_canon_makernote(Order::Little),
    )
    .unwrap();
    let shown = ok(&run_in(d, &["show", "canon.jpg"]));
    assert!(
        shown.lines().any(|l| l.starts_with("Canon (7 entries")),
        "{shown}"
    );
    assert!(
        shown
            .lines()
            .any(|l| l.starts_with("Canon camera settings (18 entries")),
        "{shown}"
    );
    assert_eq!(
        ok(&run_in(d, &["get", "canon.jpg", "Canon:LensModel"])),
        format!("{}\n", silverfish_fixtures::KNOWN_CANON.lens)
    );
    let json: serde_json::Value = serde_json::from_str(&ok(&run_in(
        d,
        &["get", "canon.jpg", "canon:serialnumber", "--json"],
    )))
    .unwrap();
    assert_eq!(json["tag"], "Canon:SerialNumber");
    assert_eq!(json["entry"]["value"]["values"][0], 123_456_789);

    let out = run_in(d, &["set", "canon.jpg", "Canon:OwnerName=x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("read only"));
    let out = ok(&run_in(d, &["strip", "canon.jpg", "serials", "--dry-run"]));
    assert!(
        out.contains("The MakerNote still holds Canon:OwnerName"),
        "{out}"
    );
}

#[test]
fn iptc_and_xmp_are_set_got_and_removed() {
    use silverfish_fixtures::xmp::{with_xmp, PACKET};
    let dir = workdir();
    let d = dir.path();
    for name in ["photo.jpg", "photo.tiff"] {
        let out = ok(&run_in(
            d,
            &["set", name, "IPTC:Keywords=dusk, boats", "IPTC:City=Genève"],
        ));
        assert!(
            out.contains("+ IPTC:Keywords = dusk, boats"),
            "{name}: {out}"
        );
        assert_eq!(ok(&run_in(d, &["get", name, "IPTC:City"])), "Genève\n");
        // A bare name finds the dataset too.
        assert_eq!(ok(&run_in(d, &["get", name, "Keywords"])), "dusk, boats\n");
        let out = ok(&run_in(d, &["rm", name, "IPTC:City"]));
        assert!(out.contains("- IPTC:City (was Genève)"), "{name}: {out}");
        let out = ok(&run_in(d, &["show", name]));
        assert!(out.contains("IPTC ("), "{name}: {out}");
    }
    let out = run_in(d, &["set", "photo.png", "IPTC:City=Basel"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("no standard place for IPTC"));

    std::fs::write(d.join("xmp.webp"), with_xmp(Kind::WebP, PACKET, false)).unwrap();
    assert_eq!(
        ok(&run_in(d, &["get", "xmp.webp", "XMP-dc:title"])),
        "Evening\n"
    );
    assert_eq!(
        ok(&run_in(
            d,
            &[
                "get",
                "xmp.webp",
                "XMP-iptcCore:CreatorContactInfo/CiAdrCity"
            ]
        )),
        "Basel\n"
    );
    let out = ok(&run_in(
        d,
        &[
            "set",
            "xmp.webp",
            "XMP-dc:title=Night",
            "XMP-dc:subject=a, b",
        ],
    ));
    assert!(out.contains("~ XMP-dc:title: Evening -> Night"), "{out}");
    assert_eq!(
        ok(&run_in(d, &["get", "xmp.webp", "XMP-dc:subject"])),
        "a, b\n"
    );
    let out = ok(&run_in(
        d,
        &["rm", "xmp.webp", "XMP-xmpRights:WebStatement"],
    ));
    assert!(out.contains("- XMP-xmpRights:WebStatement"), "{out}");
    let out = run_in(d, &["set", "xmp.webp", "XMP-xmp:Rating=9"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("-1 to 5"),
        "{}",
        text(&out.stderr)
    );
}
