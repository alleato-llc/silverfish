//! The window without a window: whole sessions through `App::step`, with
//! the Open dialog answered by a script, and the real widget tree clicked
//! and typed into through iced's headless simulator. Every test checks the
//! files on disk too.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

use iced::Size;
use iced_test::Simulator;
use silverfish_fixtures::xmp::{with_xmp, PACKET};
use silverfish_fixtures::{with_canon_makernote, with_exif, Kind, Order, KNOWN};
use silverfish_gui::{view, App, Confirm, Dialogs, Effect, Group, Message, Modal, Row, Tone};

/// Answers the Open dialog from a queue.
#[derive(Clone, Default)]
struct Script {
    answers: Rc<RefCell<VecDeque<Vec<PathBuf>>>>,
}

impl Dialogs for Script {
    fn open(&self) -> Vec<PathBuf> {
        self.answers
            .borrow_mut()
            .pop_front()
            .expect("an unexpected Open dialog")
    }
}

struct Session {
    app: App,
    dialogs: Script,
    dir: tempfile::TempDir,
    copied: Vec<String>,
}

impl Session {
    fn new() -> Session {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::write(d.join("a.jpg"), with_exif(Kind::Jpeg, Order::Little)).unwrap();
        std::fs::write(d.join("b.png"), with_xmp(Kind::Png, PACKET, false)).unwrap();
        std::fs::write(d.join("c.tiff"), with_exif(Kind::Tiff, Order::Big)).unwrap();
        let dialogs = Script::default();
        let app = App::new(
            Box::new(dialogs.clone()),
            Some(d.join("settings")),
            Vec::new(),
        );
        Session {
            app,
            dialogs,
            dir,
            copied: Vec::new(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Apply a message and what it leads to: decodes run inline and their
    /// results are fed back, as the host would.
    fn send(&mut self, message: Message) {
        let mut queue = VecDeque::from([message]);
        while let Some(message) = queue.pop_front() {
            for effect in self.app.step(message) {
                match effect {
                    Effect::Copy(text) => self.copied.push(text),
                    Effect::Decode(path) => queue.push_back(Message::Decoded(
                        path.clone(),
                        silverfish_core::files::picture_with(
                            &silverfish_core::storage::Disk,
                            &path,
                        )
                        .map_err(|e| e.to_string()),
                    )),
                }
            }
        }
    }

    /// Open files through the dialog, as a user would.
    fn open(&mut self, names: &[&str]) {
        let paths = names.iter().map(|n| self.path(n)).collect();
        self.dialogs.answers.borrow_mut().push_back(paths);
        click(self, "Open…");
    }

    /// Select the tag `section:name` on its tab.
    fn select(&mut self, group: Group, section: &str, name: &str) {
        self.send(Message::Group(group));
        let doc = self.app.current().unwrap().shown().unwrap();
        let at = self
            .app
            .rows()
            .iter()
            .position(|r| match *r {
                Row::Tag(s, e) => {
                    doc.sections[s].name == section && doc.sections[s].entries[e].name == name
                }
                Row::Item(_) => false,
            })
            .unwrap_or_else(|| panic!("no {section}:{name} on {group:?}"));
        self.send(Message::SelectRow(at));
        let (s, e) = self.app.selected().unwrap();
        assert_eq!((s.name.as_str(), e.name.as_str()), (section, name));
    }

    fn notice(&self) -> String {
        self.app
            .notice()
            .map(|(_, l)| l.join("\n"))
            .unwrap_or_default()
    }
}

// --- the real widget tree, headless ---------------------------------------

/// Tall and wide enough that every control is on screen.
const WINDOW: Size = Size::new(1280.0, 1000.0);

fn ui(app: &App) -> Simulator<'_, Message> {
    std::env::set_var("ICED_TEST_BACKEND", "tiny-skia");
    Simulator::with_size(iced::Settings::default(), WINDOW, view::view(app))
}

/// Click the widget showing `label` and apply what it emits.
fn click(s: &mut Session, label: &str) {
    let messages: Vec<Message> = {
        let mut ui = ui(&s.app);
        ui.click(label)
            .unwrap_or_else(|e| panic!("could not click {label:?}: {e:?}"));
        ui.into_messages().collect()
    };
    assert!(!messages.is_empty(), "{label:?} emitted nothing");
    for m in messages {
        s.send(m);
    }
}

fn shows(s: &Session, label: &str) -> bool {
    ui(&s.app).find(label).is_ok()
}

/// Type into the text input with this id, one key per rebuilt view, as the
/// real event loop does: a text input reports each edit as the whole new
/// value.
fn type_in(s: &mut Session, field: &'static str, text: &str) {
    for c in text.chars() {
        let messages: Vec<Message> = {
            let mut ui = ui(&s.app);
            ui.click(iced::advanced::widget::Id::new(field))
                .unwrap_or_else(|e| panic!("no field {field:?}: {e:?}"));
            ui.tap_key(iced::keyboard::key::Named::End);
            ui.typewrite(&c.to_string());
            ui.into_messages().collect()
        };
        assert!(!messages.is_empty(), "typing {c:?} did nothing");
        for m in messages {
            s.send(m);
        }
    }
}

// --- sessions -------------------------------------------------------------

#[test]
fn the_window_starts_empty_and_opens_files() {
    let mut s = Session::new();
    assert!(shows(
        &s,
        "Open an image to see and edit its metadata: EXIF, IPTC and XMP."
    ));
    s.open(&["a.jpg", "b.png"]);
    assert_eq!(s.app.files().len(), 2);
    assert_eq!(s.app.selected_file(), Some(1), "the last opened is shown");
    for label in ["a.jpg", "b.png", "EXIF 0", "XMP 16", "Filter tags", "Save"] {
        assert!(shows(&s, label), "{label:?} is not shown");
    }
    click(&mut s, "a.jpg");
    let exif = s.app.count(Group::Exif);
    assert!(exif > 10, "the JPEG's EXIF: {exif}");
    assert!(
        shows(&s, &format!("EXIF {exif}")),
        "the tab gives the count"
    );
    let bytes = s.app.current().unwrap().shown().unwrap().file_bytes;
    let status = format!("a.jpg · JPEG · {} bytes", view::grouped(bytes));
    assert!(shows(&s, &status), "the status bar: {status}");

    // A file dropped on the window opens too; opening one again shows it.
    s.send(Message::Dropped(s.path("c.tiff")));
    assert_eq!(s.app.current().unwrap().name(), "c.tiff");
    s.send(Message::Dropped(s.path("a.jpg")));
    assert_eq!(s.app.files().len(), 3);
    assert_eq!(s.app.current().unwrap().name(), "a.jpg");
}

#[test]
fn tabs_and_the_filter_choose_the_rows() {
    let mut s = Session::new();
    s.open(&["b.png"]);
    click(&mut s, "XMP 16");
    assert_eq!(s.app.group(), Group::Xmp);
    assert_eq!(s.app.rows().len(), 16);
    type_in(&mut s, view::FILTER, "history");
    assert_eq!(s.app.rows().len(), 4, "the history's four fields");
    s.send(Message::Filter(String::new()));
    click(&mut s, "Container 4");
    assert!(s.app.rows().iter().all(|r| matches!(r, Row::Item(_))));
}

#[test]
fn an_edit_waits_until_saved_then_keeps_a_backup_and_can_be_restored() {
    let mut s = Session::new();
    let jpg = s.path("a.jpg");
    let original = std::fs::read(&jpg).unwrap();
    s.open(&["a.jpg"]);

    // Edit the model: the form starts from the value, which is replaced.
    s.select(Group::Exif, "TIFF", "Model");
    click(&mut s, "Edit…");
    assert!(
        matches!(s.app.modal(), Some(Modal::Edit { reference, input }) if reference == "TIFF:Model" && input == KNOWN.model)
    );
    s.send(Message::Input(String::new()));
    type_in(&mut s, view::VALUE, "EOS R");
    click(&mut s, "Apply");
    assert!(
        shows(&s, "~ TIFF:Model: Canon EOS R6 -> EOS R"),
        "the unsaved change is listed"
    );
    assert!(shows(&s, "a.jpg  ●"), "the file is marked");
    assert_eq!(
        std::fs::read(&jpg).unwrap(),
        original,
        "nothing is written yet"
    );

    // Add a keyword list, and remove a tag.
    click(&mut s, "Add tag…");
    type_in(&mut s, view::ASSIGNMENT, "IPTC:Keywords=dusk, boats");
    click(&mut s, "Add");
    s.select(Group::Exif, "Exif", "FNumber");
    click(&mut s, "Remove");
    assert!(
        shows(&s, "Unsaved: 5 changes"),
        "model, keywords, record version, APP13, f-number"
    );

    s.send(Message::Save);
    assert!(
        s.notice().starts_with("Saved 5 changes to a.jpg"),
        "{}",
        s.notice()
    );
    assert_eq!(std::fs::read(s.path("a.jpg.bak")).unwrap(), original);
    let doc = silverfish_core::read(&std::fs::read(&jpg).unwrap()).unwrap();
    assert_eq!(doc.entry("TIFF", "Model").unwrap().display, "EOS R");
    assert_eq!(
        doc.entry("IPTC", "Keywords").unwrap().display,
        "dusk, boats"
    );
    assert!(doc.entry("Exif", "FNumber").is_none());
    assert!(shows(&s, "Restore original…"));

    // Restore asks first.
    click(&mut s, "Restore original…");
    assert_eq!(s.app.confirm(), Some(Confirm::Restore));
    click(&mut s, "Restore");
    assert!(s.notice().starts_with("Restored a.jpg"), "{}", s.notice());
    assert_eq!(std::fs::read(&jpg).unwrap(), original);
    assert!(!s.path("a.jpg.bak").exists());
    assert!(!shows(&s, "Restore original…"));
}

#[test]
fn an_edit_that_cannot_be_made_is_refused_in_the_core_s_words() {
    let mut s = Session::new();
    s.open(&["a.jpg"]);
    s.select(Group::Exif, "Exif", "DateTimeOriginal");
    s.send(Message::Edit);
    s.send(Message::Input("yesterday".into()));
    s.send(Message::Apply);
    let (tone, lines) = s.app.notice().unwrap();
    assert_eq!(tone, Tone::Error);
    assert!(lines[0].contains("YYYY:MM:DD"), "{lines:?}");
    assert!(s.app.current().unwrap().pending.is_empty());
    assert!(shows(&s, &lines[0].clone()), "the notice is on screen");
    click(&mut s, "Dismiss");
    assert!(s.app.notice().is_none());

    // Not TAG=VALUE: the form stays open with the text.
    s.send(Message::Add);
    s.send(Message::Input("Artist".into()));
    s.send(Message::Apply);
    assert!(matches!(s.app.modal(), Some(Modal::Add { input }) if input == "Artist"));
}

#[test]
fn strip_undo_and_discard() {
    let mut s = Session::new();
    s.open(&["a.jpg"]);
    click(&mut s, "Strip…");
    assert_eq!(s.app.modal(), Some(&Modal::Strip));
    click(&mut s, "GPS");
    assert!(shows(&s, "- GPS:GPSLatitude (was 40° 44' 54.82\")"));
    click(&mut s, "Undo");
    assert!(s.app.current().unwrap().pending.is_empty());

    s.send(Message::StripMenu);
    s.send(Message::Strip(silverfish_core::Preset::All));
    click(&mut s, "Discard…");
    assert_eq!(s.app.confirm(), Some(Confirm::Discard));
    click(&mut s, "Discard");
    assert!(s.app.current().unwrap().pending.is_empty());
    assert!(!s.path("a.jpg.bak").exists());
}

#[test]
fn the_backup_setting_is_in_the_settings_and_saved() {
    let mut s = Session::new();
    s.open(&["a.jpg"]);
    click(&mut s, "Settings");
    assert!(shows(
        &s,
        "Keep the original as <name>.bak the first time a file is saved"
    ));
    s.send(Message::Backup(false));
    assert!(!s.app.backup());
    let saved = std::fs::read_to_string(s.path("settings")).unwrap();
    assert!(saved.contains("backup = off"), "{saved}");
    click(&mut s, "Appearance");
    click(&mut s, "Dark");
    assert!(s.app.palette().is_dark());
    s.send(Message::Cancel);
    assert!(shows(&s, "Backups off"));

    // A save keeps no .bak now, and the next window starts with it off.
    s.send(Message::Add);
    s.send(Message::Input("Artist=Ana Ruiz".into()));
    s.send(Message::Apply);
    s.send(Message::Save);
    assert!(s.notice().contains("backups are off"), "{}", s.notice());
    assert!(!s.path("a.jpg.bak").exists());
    let again = App::new(
        Box::new(Script::default()),
        Some(s.path("settings")),
        Vec::new(),
    );
    assert!(!again.backup());
}

#[test]
fn a_value_is_copied_and_maker_values_are_read_only() {
    let mut s = Session::new();
    std::fs::write(s.path("canon.jpg"), with_canon_makernote(Order::Little)).unwrap();
    s.open(&["canon.jpg"]);
    s.select(Group::Exif, "Canon", "LensModel");
    assert!(shows(&s, "Read only: the MakerNote is kept byte for byte."));
    assert!(!shows(&s, "Edit…"));
    click(&mut s, "Copy");
    assert_eq!(s.copied, [silverfish_fixtures::KNOWN_CANON.lens]);
    s.send(Message::Edit);
    assert!(s.app.modal().is_none());
    assert!(s.notice().contains("read only"));
}

#[test]
fn a_file_that_does_not_read_says_why() {
    let mut s = Session::new();
    std::fs::write(s.path("notes.jpg"), b"not an image").unwrap();
    s.open(&["notes.jpg"]);
    let (tone, lines) = s.app.notice().unwrap();
    assert_eq!(tone, Tone::Error);
    assert!(
        lines[0].contains("not a JPEG, PNG, WebP or TIFF"),
        "{lines:?}"
    );
    assert!(shows(&s, "This file cannot be read."));
}

#[test]
fn every_file_shows_a_preview_or_says_why_not() {
    let mut s = Session::new();
    s.open(&["a.jpg", "b.png", "c.tiff"]);
    for (i, f) in s.app.files().iter().enumerate() {
        let shown = f
            .picture
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap_or_else(|e| panic!("{i}: {e}"));
        assert_eq!(shown.size, silverfish_fixtures::SIZE);
    }
    assert!(shows(&s, "32 × 24 pixels"));
    // Selecting a tag shows the tag instead; the preview is the file's.
    s.select(Group::Exif, "TIFF", "Make");
    assert!(!shows(&s, "32 × 24 pixels"));

    // Metadata that reads, pixels that do not: the tags show, and why.
    let mut broken = with_exif(Kind::Jpeg, Order::Little);
    // The frame marker says arithmetic coding (SOF9), which the decoder
    // does not do; the container, and so the metadata, is untouched.
    let sof = broken.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    broken[sof + 1] = 0xC9;
    std::fs::write(s.path("broken.jpg"), &broken).unwrap();
    s.open(&["broken.jpg"]);
    let f = s.app.current().unwrap();
    assert!(
        f.doc.is_ok(),
        "the metadata reads: {:?}",
        f.doc.as_ref().err()
    );
    {
        assert!(
            matches!(&f.picture, Some(Err(_))),
            "{:?}",
            f.picture.as_ref().map(|p| p.as_ref().map(|s| s.size))
        );
        assert!(ui(&s.app)
            .find(|c: iced_test::selector::Candidate<'_>| match c {
                iced_test::selector::Candidate::Text { content, .. }
                    if content.starts_with("No preview:") =>
                    Some(()),
                _ => None,
            })
            .is_ok());
    }
}
