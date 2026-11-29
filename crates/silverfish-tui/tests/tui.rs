//! The TUI, driven by key presses and read back off an in-memory terminal:
//! what it shows, and what it leaves on disk.

use std::path::PathBuf;

use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use silverfish_fixtures::xmp::{with_xmp, PACKET};
use silverfish_fixtures::{with_exif, Kind, Order, KNOWN};
use silverfish_tui::app::expand;
use silverfish_tui::{ui, App, Modal, Pane, Row, Tone};

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn ctrl(app: &mut App, c: char) {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn type_keys(app: &mut App, s: &str) {
    for c in s.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// The frame as text, one line per row.
fn screen(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| ui::render(app, f)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A folder with a JPEG, a PNG with XMP, and a WebP, plus a settings path.
fn workdir() -> (tempfile::TempDir, Vec<PathBuf>, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(d.join("a.jpg"), with_exif(Kind::Jpeg, Order::Little)).unwrap();
    std::fs::write(d.join("b.png"), with_xmp(Kind::Png, PACKET, false)).unwrap();
    std::fs::write(d.join("c.webp"), with_exif(Kind::WebP, Order::Big)).unwrap();
    std::fs::write(d.join("notes.txt"), b"not an image").unwrap();
    let files = expand(&[d.to_path_buf()]).unwrap();
    let settings = d.join("settings");
    (dir, files, settings)
}

/// Move the cursor to the tag whose section and name are these.
fn go_to(app: &mut App, section: &str, name: &str) {
    if app.pane() == Pane::Files {
        press(app, KeyCode::Tab);
    }
    press(app, KeyCode::Home);
    for _ in 0..200 {
        if let Some((s, e)) = app.selected() {
            if s.name == section && e.name == name {
                return;
            }
        }
        press(app, KeyCode::Down);
    }
    panic!("{section}:{name} is not in the tags pane");
}

fn status(app: &App) -> String {
    app.status().0.join("\n")
}

#[test]
fn a_folder_lists_its_images_and_shows_each_ones_tags() {
    let (_dir, files, settings) = workdir();
    let names: Vec<_> = files
        .iter()
        .map(|p| p.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["a.jpg", "b.png", "c.webp"]);
    let mut app = App::new(files, Some(settings));
    let s = screen(&app);
    assert!(
        s.contains("a.jpg") && s.contains("b.png") && s.contains("c.webp"),
        "{s}"
    );
    assert!(s.contains("backups: on"), "{s}");
    assert!(s.contains("TIFF (") && s.contains(KNOWN.make), "{s}");

    // The second file's XMP, by namespace.
    press(&mut app, KeyCode::Down);
    let s = screen(&app);
    assert!(s.contains("XMP-dc") && s.contains("Evening"), "{s}");

    // The detail pane shows a tag's type, place and bytes.
    go_to(&mut app, "XMP-photoshop", "City");
    let s = screen(&app);
    assert!(
        s.contains("XMP-photoshop:City") && s.contains("from iTXt"),
        "{s}"
    );
    assert!(s.contains("0000  47 65 6e"), "the hex dump: {s}");
}

#[test]
fn the_filter_narrows_the_tags_and_esc_clears_it() {
    let (_dir, files, settings) = workdir();
    let mut app = App::new(files, Some(settings));
    press(&mut app, KeyCode::Tab);
    let all = app.rows().len();
    press(&mut app, KeyCode::Char('/'));
    type_keys(&mut app, "gpslat");
    let rows = app.rows();
    let entries: Vec<_> = rows
        .iter()
        .filter(|r| matches!(r, Row::Entry(..)))
        .collect();
    assert_eq!(entries.len(), 2, "GPSLatitudeRef and GPSLatitude: {rows:?}");
    assert!(screen(&app).contains("/gpslat_"));
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.rows().len(), all);
}

#[test]
fn an_edit_waits_until_saved_then_keeps_a_backup_and_can_be_restored() {
    let (dir, files, settings) = workdir();
    let jpg = dir.path().join("a.jpg");
    let original = std::fs::read(&jpg).unwrap();
    let mut app = App::new(files, Some(settings));

    go_to(&mut app, "TIFF", "Model");
    press(&mut app, KeyCode::Char('e'));
    assert!(
        matches!(app.modal(), Some(Modal::Edit { reference, .. }) if reference == "TIFF:Model")
    );
    ctrl(&mut app, 'u');
    type_keys(&mut app, "EOS R");
    press(&mut app, KeyCode::Enter);

    // Pending: shown, marked, not written.
    let s = screen(&app);
    assert!(s.contains("~ TIFF:Model: Canon EOS R6 -> EOS R"), "{s}");
    assert!(s.contains("a.jpg *"), "the file is marked: {s}");
    assert_eq!(
        std::fs::read(&jpg).unwrap(),
        original,
        "nothing is written yet"
    );

    // A new tag and a removed one join it.
    press(&mut app, KeyCode::Char('a'));
    type_keys(&mut app, "IPTC:Keywords=dusk, boats");
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "Exif", "FNumber");
    press(&mut app, KeyCode::Char('d'));
    let pending = status(&app);
    for line in [
        "- Exif:FNumber",
        "+ IPTC:Keywords = dusk, boats",
        "changes pending",
    ] {
        assert!(pending.contains(line), "{pending}");
    }

    press(&mut app, KeyCode::Char('w'));
    assert!(status(&app).contains("Saved 5 changes"), "{}", status(&app));
    assert!(status(&app).contains("kept as"), "{}", status(&app));
    assert_eq!(
        std::fs::read(dir.path().join("a.jpg.bak")).unwrap(),
        original
    );
    let doc = silverfish_core::read(&std::fs::read(&jpg).unwrap()).unwrap();
    assert_eq!(doc.entry("TIFF", "Model").unwrap().display, "EOS R");
    assert_eq!(
        doc.entry("IPTC", "Keywords").unwrap().display,
        "dusk, boats"
    );
    assert!(doc.entry("Exif", "FNumber").is_none());
    // The image is still the image.
    assert_eq!(
        image::load_from_memory(&std::fs::read(&jpg).unwrap())
            .unwrap()
            .to_rgb8(),
        image::load_from_memory(&original).unwrap().to_rgb8()
    );
    assert!(screen(&app).contains("a.jpg .bak"));

    // Restore asks first, then puts the original back.
    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.modal(), Some(&Modal::ConfirmRestore));
    press(&mut app, KeyCode::Char('y'));
    assert!(status(&app).starts_with("Restored"), "{}", status(&app));
    assert_eq!(std::fs::read(&jpg).unwrap(), original);
    assert!(!dir.path().join("a.jpg.bak").exists());
}

#[test]
fn an_edit_that_cannot_be_made_says_why_and_is_not_kept() {
    let (_dir, files, settings) = workdir();
    let mut app = App::new(files, Some(settings));
    go_to(&mut app, "Exif", "DateTimeOriginal");
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 'u');
    type_keys(&mut app, "yesterday");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.status().1, Tone::Error);
    assert!(status(&app).contains("YYYY:MM:DD"), "{}", status(&app));
    assert!(app.current().unwrap().pending.is_empty());

    // PNG has no place for IPTC.
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('a'));
    type_keys(&mut app, "IPTC:City=Basel");
    press(&mut app, KeyCode::Enter);
    assert!(
        status(&app).contains("no standard place for IPTC"),
        "{}",
        status(&app)
    );
}

#[test]
fn strip_undo_and_discard() {
    let (dir, files, settings) = workdir();
    let mut app = App::new(files, Some(settings));
    press(&mut app, KeyCode::Char('x'));
    assert_eq!(app.modal(), Some(&Modal::Strip));
    press(&mut app, KeyCode::Char('g'));
    assert!(
        status(&app).contains("- GPS:GPSLatitude"),
        "{}",
        status(&app)
    );
    assert!(app.rows().iter().all(|r| match r {
        Row::Section(s) => app.current().unwrap().shown().unwrap().sections[*s].name != "GPS",
        _ => true,
    }));
    press(&mut app, KeyCode::Char('u'));
    assert!(app.current().unwrap().pending.is_empty());

    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Char('U'));
    assert_eq!(app.modal(), Some(&Modal::ConfirmDiscard));
    press(&mut app, KeyCode::Char('y'));
    assert!(app.current().unwrap().pending.is_empty());
    assert!(!dir.path().join("a.jpg.bak").exists());
}

#[test]
fn the_backup_setting_is_toggled_and_saved() {
    let (dir, files, settings) = workdir();
    let mut app = App::new(files.clone(), Some(settings.clone()));
    press(&mut app, KeyCode::Char('b'));
    assert!(!app.backup());
    assert!(screen(&app).contains("backups: off"));
    assert!(std::fs::read_to_string(&settings)
        .unwrap()
        .contains("backup = off"));

    // A save keeps no .bak now, and a new session starts with it off.
    press(&mut app, KeyCode::Char('a'));
    type_keys(&mut app, "Artist=Ana Ruiz");
    press(&mut app, KeyCode::Enter);
    ctrl(&mut app, 's');
    assert!(status(&app).contains("backups are off"), "{}", status(&app));
    assert!(!dir.path().join("a.jpg.bak").exists());
    assert!(!App::new(files, Some(settings)).backup());
}

#[test]
fn quitting_with_edits_pending_asks_first() {
    let (_dir, files, settings) = workdir();
    let mut app = App::new(files, Some(settings));
    press(&mut app, KeyCode::Char('a'));
    type_keys(&mut app, "Artist=Ana");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('q'));
    assert_eq!(app.modal(), Some(&Modal::ConfirmQuit));
    press(&mut app, KeyCode::Char('n'));
    assert!(!app.should_quit());
    press(&mut app, KeyCode::Char('q'));
    press(&mut app, KeyCode::Char('y'));
    assert!(app.should_quit());

    let mut clean = App::new(vec![], None);
    assert!(screen(&clean).contains("No images here"));
    press(&mut clean, KeyCode::Char('q'));
    assert!(clean.should_quit());
}

#[test]
fn maker_values_are_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("canon.jpg");
    std::fs::write(
        &path,
        silverfish_fixtures::with_canon_makernote(Order::Little),
    )
    .unwrap();
    let mut app = App::new(vec![path], None);
    go_to(&mut app, "Canon", "LensModel");
    press(&mut app, KeyCode::Char('e'));
    assert!(app.modal().is_none());
    assert!(status(&app).contains("read only"), "{}", status(&app));
}
