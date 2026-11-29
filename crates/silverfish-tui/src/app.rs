//! The TUI's state and behaviour, free of any terminal.
//!
//! Every rule lives in `silverfish-core`: what an edit means and whether it
//! can be made (`files::preview_with`, which verifies it in memory), how a
//! tag is named for editing (`edit::reference`), how a save is written and
//! backed up (`files::edit_with`), and every sentence shown after one
//! (`report`). This file only keeps track of what the user has done.

use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use silverfish_core::edit::{edit_text, reference};
use silverfish_core::files::{self, EditRequest, EditSpec, Preview};
use silverfish_core::storage::Disk;
use silverfish_core::{report, settings, Change, Entry, MetadataDoc, Preset, Section};

/// Which pane has the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    /// The list of files.
    Files,
    /// The selected file's sections and tags.
    Tags,
}

/// A question or a form on top of the panes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modal {
    /// Edit a tag's value; `reference` names it as `set` does.
    Edit { reference: String, input: String },
    /// Add a tag: `TAG=VALUE`.
    Add { input: String },
    /// Pick what to strip.
    Strip,
    /// Put the `.bak` back?
    ConfirmRestore,
    /// Drop the file's pending edits?
    ConfirmDiscard,
    /// Quit with edits pending?
    ConfirmQuit,
    /// The keys.
    Help,
}

/// How the status line reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// What happened.
    Info,
    /// What went wrong.
    Error,
}

/// One file and what is pending on it.
#[derive(Debug)]
pub struct File {
    /// Where it is.
    pub path: PathBuf,
    /// What it holds on disk, or why it cannot be read.
    pub doc: Result<MetadataDoc, String>,
    /// Edits not saved yet, in order.
    pub pending: Vec<EditSpec>,
    /// What the file would hold with them.
    pub preview: Option<Preview>,
    /// Whether it has a `.bak` to restore.
    pub has_backup: bool,
}

impl File {
    fn open(path: PathBuf) -> File {
        let doc = files::show_with(&Disk, &path).map_err(|e| e.to_string());
        let has_backup = files::has_backup_with(&Disk, &path);
        File {
            path,
            doc,
            pending: Vec::new(),
            preview: None,
            has_backup,
        }
    }

    /// The document shown: as it will be when edits are pending.
    pub fn shown(&self) -> Option<&MetadataDoc> {
        match &self.preview {
            Some(p) => Some(&p.doc),
            None => self.doc.as_ref().ok(),
        }
    }

    /// What the pending edits change.
    pub fn changes(&self) -> &[Change] {
        self.preview.as_ref().map_or(&[], |p| &p.changes)
    }
}

/// One row of the tags pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// A section's heading.
    Section(usize),
    /// An entry: section, entry.
    Entry(usize, usize),
}

/// The whole interface.
pub struct App {
    files: Vec<File>,
    file: usize,
    pane: Pane,
    row: usize,
    filter: String,
    filtering: bool,
    modal: Option<Modal>,
    status: Vec<String>,
    tone: Tone,
    backup: bool,
    settings_path: Option<PathBuf>,
    quit: bool,
}

impl App {
    /// The UI over `paths`, with the settings at `settings_path` (the
    /// `backup` setting is read from it and saved back to it).
    pub fn new(paths: Vec<PathBuf>, settings_path: Option<PathBuf>) -> App {
        let (backup, status, tone) = match settings_path.as_deref().map(settings::load) {
            Some(Err(e)) => (true, vec![format!("{e}; backups stay on")], Tone::Error),
            Some(Ok(s)) => (s.backup, Vec::new(), Tone::Info),
            None => (true, Vec::new(), Tone::Info),
        };
        let files: Vec<File> = paths.into_iter().map(File::open).collect();
        let status = if status.is_empty() && files.is_empty() {
            vec!["No images here. Give `silverfish tui` a file or a folder.".into()]
        } else if status.is_empty() {
            vec!["Press ? for the keys.".into()]
        } else {
            status
        };
        App {
            files,
            file: 0,
            pane: Pane::Files,
            row: 0,
            filter: String::new(),
            filtering: false,
            modal: None,
            status,
            tone,
            backup,
            settings_path,
            quit: false,
        }
    }

    /// The files, in order.
    pub fn files(&self) -> &[File] {
        &self.files
    }

    /// The selected file's index.
    pub fn selected_file(&self) -> usize {
        self.file
    }

    /// The pane with the keys.
    pub fn pane(&self) -> Pane {
        self.pane
    }

    /// The open modal.
    pub fn modal(&self) -> Option<&Modal> {
        self.modal.as_ref()
    }

    /// The status lines, and how they read.
    pub fn status(&self) -> (&[String], Tone) {
        (&self.status, self.tone)
    }

    /// Whether saves keep a `.bak`.
    pub fn backup(&self) -> bool {
        self.backup
    }

    /// The tag filter, and whether it is being typed.
    pub fn filter(&self) -> (&str, bool) {
        (&self.filter, self.filtering)
    }

    /// Whether the user has quit.
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// The selected file.
    pub fn current(&self) -> Option<&File> {
        self.files.get(self.file)
    }

    /// The rows of the tags pane, filtered: a section heading is shown when
    /// any of its entries is.
    pub fn rows(&self) -> Vec<Row> {
        let Some(doc) = self.current().and_then(File::shown) else {
            return Vec::new();
        };
        let needle = self.filter.to_lowercase();
        let mut rows = Vec::new();
        for (s, section) in doc.sections.iter().enumerate() {
            let entries: Vec<usize> = (0..section.entries.len())
                .filter(|&e| {
                    let entry = &section.entries[e];
                    needle.is_empty()
                        || format!("{}:{} {}", section.name, entry.name, entry.display)
                            .to_lowercase()
                            .contains(&needle)
                })
                .collect();
            if !entries.is_empty() {
                rows.push(Row::Section(s));
                rows.extend(entries.into_iter().map(|e| Row::Entry(s, e)));
            }
        }
        rows
    }

    /// The cursor's row in [`App::rows`].
    pub fn row(&self) -> usize {
        self.row
    }

    /// The entry under the cursor.
    pub fn selected(&self) -> Option<(&Section, &Entry)> {
        let doc = self.current()?.shown()?;
        match self.rows().get(self.row)? {
            Row::Entry(s, e) => {
                let section = &doc.sections[*s];
                Some((section, &section.entries[*e]))
            }
            Row::Section(_) => None,
        }
    }

    /// Whether an entry is changed by the pending edits.
    pub fn is_changed(&self, section: &Section, entry: &Entry) -> bool {
        self.current().is_some_and(|f| {
            f.changes()
                .iter()
                .any(|c| c.name == entry.name && section_matches(&c.section, section))
        })
    }

    fn say(&mut self, lines: Vec<String>, tone: Tone) {
        self.status = lines;
        self.tone = tone;
    }

    /// Handle one key.
    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if let Some(modal) = self.modal.clone() {
            self.modal_key(modal, key);
            return;
        }
        if self.filtering {
            match key.code {
                KeyCode::Esc => {
                    self.filter.clear();
                    self.filtering = false;
                }
                KeyCode::Enter => self.filtering = false,
                KeyCode::Backspace => {
                    self.filter.pop();
                }
                KeyCode::Char(c) => self.filter.push(c),
                _ => {}
            }
            self.row = 0;
            return;
        }
        let save = key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s');
        match key.code {
            _ if save => self.save(),
            KeyCode::Char('q') => {
                if self.files.iter().any(|f| !f.pending.is_empty()) {
                    self.modal = Some(Modal::ConfirmQuit);
                } else {
                    self.quit = true;
                }
            }
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Tab | KeyCode::BackTab => {
                self.pane = match self.pane {
                    Pane::Files => Pane::Tags,
                    Pane::Tags => Pane::Files,
                };
            }
            KeyCode::Char('b') => self.toggle_backup(),
            KeyCode::Char('w') => self.save(),
            KeyCode::Char('u') => self.undo(),
            KeyCode::Char('U') => {
                if self.current().is_some_and(|f| !f.pending.is_empty()) {
                    self.modal = Some(Modal::ConfirmDiscard);
                }
            }
            KeyCode::Char('r') => {
                if self.current().is_some_and(|f| f.has_backup) {
                    self.modal = Some(Modal::ConfirmRestore);
                } else {
                    self.say(
                        vec!["This file has no .bak to restore.".into()],
                        Tone::Error,
                    );
                }
            }
            KeyCode::Char('a') if self.current().is_some() => {
                self.modal = Some(Modal::Add {
                    input: String::new(),
                });
            }
            KeyCode::Char('x') if self.current().is_some() => self.modal = Some(Modal::Strip),
            _ => match self.pane {
                Pane::Files => self.files_key(key),
                Pane::Tags => self.tags_key(key),
            },
        }
    }

    fn files_key(&mut self, key: KeyEvent) {
        let n = self.files.len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') if self.file > 0 => self.select_file(self.file - 1),
            KeyCode::Down | KeyCode::Char('j') if self.file + 1 < n => {
                self.select_file(self.file + 1)
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => self.pane = Pane::Tags,
            _ => {}
        }
    }

    fn select_file(&mut self, i: usize) {
        self.file = i;
        self.row = 0;
    }

    fn tags_key(&mut self, key: KeyEvent) {
        let n = self.rows().len();
        let last = n.saturating_sub(1);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.row = self.row.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.row = (self.row + 1).min(last),
            KeyCode::PageUp => self.row = self.row.saturating_sub(10),
            KeyCode::PageDown => self.row = (self.row + 10).min(last),
            KeyCode::Home | KeyCode::Char('g') => self.row = 0,
            KeyCode::End | KeyCode::Char('G') => self.row = last,
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc => self.pane = Pane::Files,
            KeyCode::Char('/') => {
                self.filtering = true;
                self.filter.clear();
                self.row = 0;
            }
            KeyCode::Enter | KeyCode::Char('e') => self.begin_edit(),
            KeyCode::Char('d') | KeyCode::Delete => self.remove_selected(),
            _ => {}
        }
    }

    fn begin_edit(&mut self) {
        let Some((section, entry)) = self.selected() else {
            return;
        };
        match reference(section, entry) {
            Some(r) => {
                let input = edit_text(section, entry);
                self.modal = Some(Modal::Edit {
                    reference: r,
                    input,
                });
            }
            None => {
                let line = format!(
                    "{}:{} is read only: silverfish keeps a maker's MakerNote byte for byte.",
                    section.name, entry.name
                );
                self.say(vec![line], Tone::Error);
            }
        }
    }

    fn remove_selected(&mut self) {
        let Some((section, entry)) = self.selected() else {
            return;
        };
        match reference(section, entry) {
            Some(r) => self.add_spec(EditSpec::Remove(r)),
            None => {
                let line = format!("{}:{} is read only.", section.name, entry.name);
                self.say(vec![line], Tone::Error);
            }
        }
    }

    fn modal_key(&mut self, modal: Modal, key: KeyEvent) {
        let typing = |input: &mut String| match key.code {
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => input.clear(),
            KeyCode::Char(c) => input.push(c),
            KeyCode::Backspace => {
                input.pop();
            }
            _ => {}
        };
        match (modal, key.code) {
            (_, KeyCode::Esc) => self.modal = None,
            (Modal::Edit { reference, input }, KeyCode::Enter) => {
                self.modal = None;
                self.add_spec(EditSpec::Set(format!("{reference}={input}")));
            }
            (
                Modal::Edit {
                    reference,
                    mut input,
                },
                _,
            ) => {
                typing(&mut input);
                self.modal = Some(Modal::Edit { reference, input });
            }
            (Modal::Add { input }, KeyCode::Enter) => {
                self.modal = None;
                if !input.contains('=') {
                    self.say(
                        vec![format!("{input:?} is not TAG=VALUE, as in Artist=Ana Ruiz")],
                        Tone::Error,
                    );
                } else {
                    self.add_spec(EditSpec::Set(input));
                }
            }
            (Modal::Add { mut input }, _) => {
                typing(&mut input);
                self.modal = Some(Modal::Add { input });
            }
            (Modal::Strip, KeyCode::Char(c)) => {
                let preset = match c {
                    'g' => Some(Preset::Gps),
                    's' => Some(Preset::Serials),
                    'a' => Some(Preset::All),
                    _ => None,
                };
                if let Some(p) = preset {
                    self.modal = None;
                    self.add_spec(EditSpec::Strip(p));
                }
            }
            (Modal::ConfirmRestore, KeyCode::Char('y')) => {
                self.modal = None;
                self.restore();
            }
            (Modal::ConfirmDiscard, KeyCode::Char('y')) => {
                self.modal = None;
                if let Some(f) = self.files.get_mut(self.file) {
                    f.pending.clear();
                    f.preview = None;
                }
                self.say(vec!["The edits were discarded.".into()], Tone::Info);
            }
            (Modal::ConfirmQuit, KeyCode::Char('y')) => self.quit = true,
            (
                Modal::ConfirmRestore | Modal::ConfirmDiscard | Modal::ConfirmQuit,
                KeyCode::Char('n'),
            ) => self.modal = None,
            (Modal::Help, _) => self.modal = None,
            _ => {}
        }
    }

    /// Add an edit to the selected file's pending ones, if it can be made:
    /// the preview is the core's verified edit, so a refusal is shown, and
    /// the edit is not kept.
    fn add_spec(&mut self, spec: EditSpec) {
        let Some(f) = self.files.get_mut(self.file) else {
            return;
        };
        let mut specs = f.pending.clone();
        specs.push(spec);
        match files::preview_with(&Disk, &f.path, &specs) {
            Ok(preview) => {
                let lines: Vec<String> = if preview.changes.is_empty() {
                    vec!["That changes nothing.".into()]
                } else {
                    let mut l: Vec<String> =
                        preview.changes.iter().map(report::change_line).collect();
                    l.extend(preview.notes.iter().map(|n| format!("Note: {n}")));
                    l.push(format!(
                        "{} pending; w saves, u undoes the last edit.",
                        count(preview.changes.len(), "change")
                    ));
                    l
                };
                f.pending = specs;
                f.preview = Some(preview);
                let n = self.rows().len();
                self.row = self.row.min(n.saturating_sub(1));
                self.say(lines, Tone::Info);
            }
            Err(e) => self.say(vec![e.to_string()], Tone::Error),
        }
    }

    fn undo(&mut self) {
        let Some(f) = self.files.get_mut(self.file) else {
            return;
        };
        if f.pending.pop().is_none() {
            return;
        }
        f.preview = if f.pending.is_empty() {
            None
        } else {
            files::preview_with(&Disk, &f.path, &f.pending).ok()
        };
        self.say(vec!["The last edit was undone.".into()], Tone::Info);
    }

    fn save(&mut self) {
        let backup = self.backup;
        let Some(f) = self.files.get_mut(self.file) else {
            return;
        };
        if f.pending.is_empty() {
            self.say(vec!["Nothing to save.".into()], Tone::Info);
            return;
        }
        let req = EditRequest {
            path: f.path.clone(),
            specs: f.pending.clone(),
            out: None,
            dry_run: false,
            backup,
            force: false,
        };
        match files::edit_with(&Disk, &Disk, &req) {
            Ok(r) => {
                let lines = report::edit_lines(&r, &f.path);
                *f = File::open(f.path.clone());
                self.say(lines, Tone::Info);
            }
            Err(e) => self.say(vec![e.to_string()], Tone::Error),
        }
    }

    fn restore(&mut self) {
        let Some(f) = self.files.get_mut(self.file) else {
            return;
        };
        match files::restore_with(&Disk, &f.path) {
            Ok(bak) => {
                let line = report::restore_line(&f.path, &bak);
                *f = File::open(f.path.clone());
                self.say(vec![line], Tone::Info);
            }
            Err(e) => self.say(vec![e.to_string()], Tone::Error),
        }
    }

    fn toggle_backup(&mut self) {
        self.backup = !self.backup;
        let state = if self.backup { "on" } else { "off" };
        let saved = match &self.settings_path {
            Some(path) => settings::save(
                path,
                &settings::Settings {
                    backup: self.backup,
                },
            )
            .map(|()| {
                format!(
                    " and saved to {}",
                    report::printable(&path.display().to_string())
                )
            })
            .map_err(|e| e.to_string()),
            None => Ok(String::new()),
        };
        match saved {
            Ok(where_) => self.say(vec![format!("Backups are {state}{where_}.")], Tone::Info),
            Err(e) => self.say(
                vec![format!("Backups are {state} for now, but: {e}")],
                Tone::Error,
            ),
        }
    }
}

/// Whether a change's section label (`TIFF`, `Exif`, `IPTC`, `XMP-dc`)
/// names `section`.
fn section_matches(label: &str, section: &Section) -> bool {
    label == section.name || label == silverfish_core::edit::section_label(section.ifd)
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The files a list of paths means: each file as given, and the images in
/// each folder. None means the current folder.
pub fn expand(paths: &[PathBuf]) -> std::io::Result<Vec<PathBuf>> {
    if paths.is_empty() {
        return silverfish_core::storage::images_in(Path::new("."));
    }
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            out.extend(silverfish_core::storage::images_in(p)?);
        } else {
            out.push(p.clone());
        }
    }
    Ok(out)
}
