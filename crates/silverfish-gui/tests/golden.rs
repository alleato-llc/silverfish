//! Golden images: the window rendered headless (iced's simulator and its
//! software renderer, tiny-skia) in four states and compared, pixel for
//! pixel, with `golden/*.png`.
//!
//! ```sh
//! cargo test -p silverfish-gui --test golden                           # compare
//! SILVERFISH_UPDATE_GOLDENS=1 cargo test -p silverfish-gui --test golden  # accept
//! ```
//!
//! On a mismatch the test writes `<name>.actual.png` beside the golden (git
//! ignores it) and says how many pixels differ and where: look at it before
//! accepting it. Like rime's goldens it runs on macOS only, where they were
//! drawn: a few glyphs fall back to system fonts, which differ elsewhere.

#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

mod support;

use std::path::{Path, PathBuf};

use silverfish_fixtures::{with_exif, Kind, Order};
use silverfish_gui::{App, Appearance, Group, Message, Row};
use support::headless::{read_png, render, settle, write_png, NoDialogs};

const SIZE: iced::Size = iced::Size::new(1280.0, 820.0);

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("golden")
}

/// A window over the fixture JPEG, in a folder whose name never shows.
fn with_jpeg(dir: &Path, appearance: Appearance) -> App {
    let path = dir.join("photo.jpg");
    std::fs::write(&path, with_exif(Kind::Jpeg, Order::Little)).unwrap();
    let mut app = App::new(Box::new(NoDialogs), None, vec![path]);
    let decodes = app.decodes();
    settle(&mut app, decodes);
    app.step(Message::Appearance(appearance));
    app
}

fn select(app: &mut App, section: &str, name: &str) {
    let doc = app.current().unwrap().shown().unwrap().clone();
    let at = app
        .rows()
        .iter()
        .position(|r| matches!(*r, Row::Tag(s, e) if doc.sections[s].name == section && doc.sections[s].entries[e].name == name))
        .unwrap();
    app.step(Message::SelectRow(at));
}

/// The states pinned, each built afresh.
fn cases(dir: &Path) -> Vec<(&'static str, App)> {
    let empty = {
        let mut app = App::new(Box::new(NoDialogs), None, Vec::new());
        app.step(Message::Appearance(Appearance::Light));
        app
    };
    let tags = {
        let mut app = with_jpeg(dir, Appearance::Light);
        select(&mut app, "GPS", "GPSLatitude");
        app
    };
    let pending = {
        let mut app = with_jpeg(dir, Appearance::Dark);
        app.step(Message::Add);
        app.step(Message::Input("IPTC:Keywords=dusk, boats".into()));
        app.step(Message::Apply);
        app.step(Message::Group(Group::Iptc));
        app.step(Message::SelectRow(1));
        app.step(Message::Edit);
        app
    };
    let preview = with_jpeg(dir, Appearance::Light);
    let settings = {
        let mut app = with_jpeg(dir, Appearance::Dark);
        app.step(Message::Settings);
        app
    };
    vec![
        ("empty-light", empty),
        ("tags-light", tags),
        ("preview-light", preview),
        ("pending-dark", pending),
        ("settings-dark", settings),
    ]
}

#[test]
#[cfg(target_os = "macos")]
fn the_window_looks_as_it_did() {
    let dir = tempfile::tempdir().unwrap();
    let update = std::env::var_os("SILVERFISH_UPDATE_GOLDENS").is_some();
    let mut failures = Vec::new();
    for (name, app) in cases(dir.path()) {
        let actual = render(&app, SIZE);
        let golden = golden_dir().join(format!("{name}.png"));
        let mismatch = golden_dir().join(format!("{name}.actual.png"));
        if update {
            write_png(&golden, &actual);
            let _ = std::fs::remove_file(&mismatch);
            continue;
        }
        if !golden.exists() {
            failures.push(format!(
                "{name}: no golden; run with SILVERFISH_UPDATE_GOLDENS=1 and look at it"
            ));
            continue;
        }
        let expected = read_png(&golden);
        if (expected.1, expected.2) != (actual.1, actual.2) {
            write_png(&mismatch, &actual);
            failures.push(format!(
                "{name}: {}x{} now, {}x{} in the golden",
                actual.1, actual.2, expected.1, expected.2
            ));
            continue;
        }
        let width = actual.1 as usize;
        let differing: Vec<usize> = (0..actual.0.len() / 4)
            .filter(|&i| actual.0[i * 4..i * 4 + 4] != expected.0[i * 4..i * 4 + 4])
            .collect();
        if differing.is_empty() {
            let _ = std::fs::remove_file(&mismatch);
            continue;
        }
        write_png(&mismatch, &actual);
        let (xs, ys): (Vec<usize>, Vec<usize>) =
            differing.iter().map(|i| (i % width, i / width)).unzip();
        failures.push(format!(
            "{name}: {} pixels differ, in x {}..{} y {}..{}; see {}",
            differing.len(),
            xs.iter().min().unwrap(),
            xs.iter().max().unwrap(),
            ys.iter().min().unwrap(),
            ys.iter().max().unwrap(),
            mismatch.display()
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
