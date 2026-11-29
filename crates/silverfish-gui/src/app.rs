//! The window's state and behaviour: [`App::step`] takes a [`Message`] and
//! returns the [`Effect`]s to run, and does nothing else. No window, no
//! executor and no file dialog is needed to drive it, so the tests run whole
//! sessions through it.
//!
//! As in the TUI, every rule is `silverfish-core`'s: pending edits are shown
//! through `files::preview_with` (the core's verified edit, in memory), tags
//! are named for editing by `edit::reference`, saves go through
//! `files::edit_with`, and every sentence comes from `report`.

use std::path::{Path, PathBuf};

use rime::theme::{Palette, MACOS_DARK, MACOS_LIGHT};
use rime::widgets::{Rgba, Texture};
use silverfish_core::edit::{edit_text, reference};
use silverfish_core::files::{self, EditRequest, EditSpec, Preview};
use silverfish_core::preview::Picture;
use silverfish_core::storage::Disk;
use silverfish_core::{
    report, settings, Change, ContainerItem, Entry, IfdKind, MetadataDoc, Preset, Section,
};

/// The Open dialog, which a real run answers with a native dialog and the
/// tests answer from a script.
pub trait Dialogs {
    /// The files the user picked; none if they cancelled.
    fn open(&self) -> Vec<PathBuf>;
}

/// The tabs over a file's metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// The EXIF IFDs, and a maker's MakerNote.
    Exif,
    /// The IPTC datasets.
    Iptc,
    /// The XMP namespaces.
    Xmp,
    /// The segments or chunks the file is made of.
    Container,
}

impl Group {
    /// Every tab, in order.
    pub const ALL: [Group; 4] = [Group::Exif, Group::Iptc, Group::Xmp, Group::Container];

    /// The tab's name.
    pub fn label(self) -> &'static str {
        match self {
            Group::Exif => "EXIF",
            Group::Iptc => "IPTC",
            Group::Xmp => "XMP",
            Group::Container => "Container",
        }
    }

    /// Whether a section is shown under this tab.
    pub fn holds(self, ifd: IfdKind) -> bool {
        match self {
            Group::Exif => !matches!(ifd, IfdKind::Iptc | IfdKind::Xmp),
            Group::Iptc => ifd == IfdKind::Iptc,
            Group::Xmp => ifd == IfdKind::Xmp,
            Group::Container => false,
        }
    }
}

/// Light, dark, or as the system is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    /// Follow the system.
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// A form or a choice over the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modal {
    /// Edit a tag's value; `reference` names it as `set` does.
    Edit { reference: String, input: String },
    /// Add a tag: `TAG=VALUE`.
    Add { input: String },
    /// Choose what to strip.
    Strip,
}

/// A question that needs a yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// Put the `.bak` back over the file.
    Restore,
    /// Drop the file's unsaved edits.
    Discard,
}

/// How a notice reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// What happened.
    Info,
    /// What went wrong.
    Error,
}

/// Everything the window can be told.
#[derive(Clone, Debug)]
pub enum Message {
    /// Show the Open dialog.
    Open,
    /// A file was dropped on the window.
    Dropped(PathBuf),
    /// Show this file.
    SelectFile(usize),
    /// Show this tab.
    Group(Group),
    /// The tag filter changed.
    Filter(String),
    /// A row of the table was clicked.
    SelectRow(usize),
    /// The table was scrolled to this offset.
    Scroll(f32),
    /// Edit the selected tag.
    Edit,
    /// Add a tag.
    Add,
    /// The open form's text changed.
    Input(String),
    /// Apply the open form.
    Apply,
    /// Close the open form, the question, or the settings.
    Cancel,
    /// Remove the selected tag.
    Remove,
    /// Choose what to strip.
    StripMenu,
    /// Strip this.
    Strip(Preset),
    /// Undo the last unsaved edit.
    Undo,
    /// Ask to drop every unsaved edit.
    Discard,
    /// Save the unsaved edits.
    Save,
    /// Ask to restore the `.bak`.
    Restore,
    /// Yes to the open question.
    Confirmed,
    /// Hide the notice.
    DismissNotice,
    /// Show the settings.
    Settings,
    /// Show this page of the settings.
    SettingsPage(usize),
    /// Turn backups on or off (and save the setting).
    Backup(bool),
    /// Choose the appearance.
    Appearance(Appearance),
    /// The system's appearance, dark or not.
    SystemAppearance(bool),
    /// Copy the selected tag's value.
    Copy,
    /// A file's preview was decoded, or could not be.
    Decoded(PathBuf, Result<Picture, String>),
}

/// Work for the host: what a pure transition cannot do itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Put this text on the clipboard.
    Copy(String),
    /// Decode a preview of this file, off the window's thread
    /// (`files::picture_with`), and answer with [`Message::Decoded`].
    Decode(PathBuf),
}

/// A preview ready to draw: the texture is built once, when the pixels
/// arrive, as rime's `image_view` needs.
#[derive(Clone, Debug)]
pub struct Shown {
    /// The pixels, handed to the renderer.
    pub texture: Texture,
    /// The preview's width and height.
    pub width: u32,
    /// The preview's height.
    pub height: u32,
    /// The image's own size.
    pub size: (u32, u32),
}

/// One open file and what is pending on it.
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
    /// Its preview: `None` while it decodes, an error if it cannot.
    pub picture: Option<Result<Shown, String>>,
}

impl File {
    fn open(path: PathBuf) -> File {
        File {
            doc: files::show_with(&Disk, &path).map_err(|e| e.to_string()),
            has_backup: files::has_backup_with(&Disk, &path),
            path,
            pending: Vec::new(),
            preview: None,
            picture: None,
        }
    }

    /// The file read again after a save or a restore. The pixels are
    /// untouched by either, so the preview is kept.
    fn reopened(&self) -> File {
        let mut f = File::open(self.path.clone());
        f.picture = self.picture.clone();
        f
    }

    /// The file's name, for showing (never the folder it is in).
    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    /// The document shown: as it will be, when edits are pending.
    pub fn shown(&self) -> Option<&MetadataDoc> {
        match &self.preview {
            Some(p) => Some(&p.doc),
            None => self.doc.as_ref().ok(),
        }
    }

    /// What the unsaved edits change.
    pub fn changes(&self) -> &[Change] {
        self.preview.as_ref().map_or(&[], |p| &p.changes)
    }
}

/// One row of the table: a tag, or (on the Container tab) an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// Section, entry.
    Tag(usize, usize),
    /// A container item.
    Item(usize),
}

/// The whole window.
pub struct App {
    dialogs: Box<dyn Dialogs>,
    files: Vec<File>,
    file: Option<usize>,
    group: Group,
    /// The selected tag, by section and name, so it survives the preview
    /// being rebuilt.
    selected: Option<(String, String)>,
    filter: String,
    scroll: f32,
    modal: Option<Modal>,
    confirm: Option<Confirm>,
    notice: Option<(Tone, Vec<String>)>,
    backup: bool,
    settings_path: Option<PathBuf>,
    settings: Option<usize>,
    appearance: Appearance,
    system_dark: bool,
}

impl App {
    /// The window, with the settings at `settings_path` (the `backup`
    /// setting is read from it and saved back to it) and these files open.
    pub fn new(
        dialogs: Box<dyn Dialogs>,
        settings_path: Option<PathBuf>,
        paths: Vec<PathBuf>,
    ) -> App {
        let (backup, notice) = match settings_path.as_deref().map(settings::load) {
            Some(Err(e)) => (
                true,
                Some((Tone::Error, vec![format!("{e}; backups stay on")])),
            ),
            Some(Ok(s)) => (s.backup, None),
            None => (true, None),
        };
        let mut app = App {
            dialogs,
            files: Vec::new(),
            file: None,
            group: Group::Exif,
            selected: None,
            filter: String::new(),
            scroll: 0.0,
            modal: None,
            confirm: None,
            notice,
            backup,
            settings_path,
            settings: None,
            appearance: Appearance::System,
            system_dark: false,
        };
        // The previews are decoded when the host runs `decodes()`.
        let _ = app.open_paths(paths);
        app
    }

    /// The previews still to decode: what the host runs after [`App::new`].
    pub fn decodes(&self) -> Vec<Effect> {
        self.files
            .iter()
            .filter(|f| f.picture.is_none() && f.doc.is_ok())
            .map(|f| Effect::Decode(f.path.clone()))
            .collect()
    }

    // --- what the view reads -------------------------------------------

    /// The open files.
    pub fn files(&self) -> &[File] {
        &self.files
    }

    /// The shown file's index.
    pub fn selected_file(&self) -> Option<usize> {
        self.file
    }

    /// The shown file.
    pub fn current(&self) -> Option<&File> {
        self.files.get(self.file?)
    }

    /// The shown tab.
    pub fn group(&self) -> Group {
        self.group
    }

    /// The tag filter.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// The table's scroll offset.
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// The open form.
    pub fn modal(&self) -> Option<&Modal> {
        self.modal.as_ref()
    }

    /// The open question.
    pub fn confirm(&self) -> Option<Confirm> {
        self.confirm
    }

    /// The notice, if one is showing.
    pub fn notice(&self) -> Option<(Tone, &[String])> {
        self.notice.as_ref().map(|(t, l)| (*t, l.as_slice()))
    }

    /// Whether saves keep a `.bak`.
    pub fn backup(&self) -> bool {
        self.backup
    }

    /// The settings page showing, if the settings are open.
    pub fn settings_page(&self) -> Option<usize> {
        self.settings
    }

    /// The chosen appearance.
    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// The palette the window is drawn with.
    pub fn palette(&self) -> Palette {
        match self.appearance {
            Appearance::Light => MACOS_LIGHT,
            Appearance::Dark => MACOS_DARK,
            Appearance::System if self.system_dark => MACOS_DARK,
            Appearance::System => MACOS_LIGHT,
        }
    }

    /// The rows of the shown tab, filtered.
    pub fn rows(&self) -> Vec<Row> {
        let Some(doc) = self.current().and_then(File::shown) else {
            return Vec::new();
        };
        let needle = self.filter.to_lowercase();
        let matches = |text: String| needle.is_empty() || text.to_lowercase().contains(&needle);
        if self.group == Group::Container {
            return (0..doc.container.len())
                .filter(|&i| {
                    let item = &doc.container[i];
                    matches(format!(
                        "{} {}",
                        item.name,
                        item.holds.as_deref().unwrap_or("")
                    ))
                })
                .map(Row::Item)
                .collect();
        }
        let mut rows = Vec::new();
        for (s, section) in doc.sections.iter().enumerate() {
            if !self.group.holds(section.ifd) {
                continue;
            }
            for (e, entry) in section.entries.iter().enumerate() {
                if matches(format!("{}:{} {}", section.name, entry.name, entry.display)) {
                    rows.push(Row::Tag(s, e));
                }
            }
        }
        rows
    }

    /// How many tags each tab holds in the shown file.
    pub fn count(&self, group: Group) -> usize {
        let Some(doc) = self.current().and_then(File::shown) else {
            return 0;
        };
        match group {
            Group::Container => doc.container.len(),
            g => doc
                .sections
                .iter()
                .filter(|s| g.holds(s.ifd))
                .map(|s| s.entries.len())
                .sum(),
        }
    }

    /// The selected tag.
    pub fn selected(&self) -> Option<(&Section, &Entry)> {
        let (section, name) = self.selected.as_ref()?;
        let doc = self.current()?.shown()?;
        let s = doc.sections.iter().find(|s| s.name == *section)?;
        let e = s.entries.iter().find(|e| e.name == *name)?;
        Some((s, e))
    }

    /// The selected row's index in [`App::rows`].
    pub fn selected_row(&self) -> Option<usize> {
        let (section, name) = self.selected.as_ref()?;
        let doc = self.current()?.shown()?;
        self.rows().iter().position(|r| match r {
            Row::Tag(s, e) => {
                doc.sections[*s].name == *section && doc.sections[*s].entries[*e].name == *name
            }
            Row::Item(_) => false,
        })
    }

    /// A container item of the shown file.
    pub fn item(&self, i: usize) -> Option<&ContainerItem> {
        self.current()?.shown()?.container.get(i)
    }

    /// Whether the unsaved edits change this tag.
    pub fn is_changed(&self, section: &Section, entry: &Entry) -> bool {
        self.current().is_some_and(|f| {
            f.changes().iter().any(|c| {
                c.name == entry.name
                    && (c.section == section.name
                        || c.section == silverfish_core::edit::section_label(section.ifd))
            })
        })
    }

    /// Whether a tab has unsaved changes in the shown file.
    pub fn group_changed(&self, group: Group) -> bool {
        let Some(f) = self.current() else {
            return false;
        };
        f.changes().iter().any(|c| match group {
            Group::Iptc => c.section == "IPTC",
            Group::Xmp => c.section.starts_with("XMP"),
            Group::Container => c.section == "Container",
            Group::Exif => {
                !(c.section == "IPTC" || c.section.starts_with("XMP") || c.section == "Container")
            }
        })
    }

    // --- what it does --------------------------------------------------

    /// Apply `message`, and return the work for the host.
    pub fn step(&mut self, message: Message) -> Vec<Effect> {
        match message {
            Message::Open => {
                let paths = self.dialogs.open();
                return self.open_paths(paths);
            }
            Message::Dropped(path) => return self.open_paths(vec![path]),
            Message::Decoded(path, result) => {
                if let Some(f) = self.files.iter_mut().find(|f| f.path == path) {
                    f.picture = Some(result.and_then(|p| {
                        let rgba = Rgba::new(p.width, p.height, &p.rgba).ok_or_else(|| {
                            "the preview's pixels do not fit its size".to_string()
                        })?;
                        Ok(Shown {
                            texture: Texture::new(rgba),
                            width: p.width,
                            height: p.height,
                            size: p.size,
                        })
                    }));
                }
            }
            Message::SelectFile(i) if i < self.files.len() => {
                self.file = Some(i);
                self.selected = None;
                self.scroll = 0.0;
            }
            Message::SelectFile(_) => {}
            Message::Group(g) => {
                self.group = g;
                self.selected = None;
                self.scroll = 0.0;
            }
            Message::Filter(f) => {
                self.filter = f;
                self.scroll = 0.0;
            }
            Message::SelectRow(i) => {
                let rows = self.rows();
                let picked = match (rows.get(i), self.current().and_then(File::shown)) {
                    (Some(Row::Tag(s, e)), Some(doc)) => {
                        let section = &doc.sections[*s];
                        Some((section.name.clone(), section.entries[*e].name.clone()))
                    }
                    _ => None,
                };
                self.selected = picked;
            }
            Message::Scroll(offset) => self.scroll = offset,
            Message::Edit => self.begin_edit(),
            Message::Add if self.current().is_some() => {
                self.modal = Some(Modal::Add {
                    input: String::new(),
                });
            }
            Message::Add => {}
            Message::Input(text) => {
                if let Some(Modal::Edit { input, .. } | Modal::Add { input }) = &mut self.modal {
                    *input = text;
                }
            }
            Message::Apply => match self.modal.take() {
                Some(Modal::Edit { reference, input }) => {
                    self.add_spec(EditSpec::Set(format!("{reference}={input}")));
                }
                Some(Modal::Add { input }) if input.contains('=') => {
                    self.add_spec(EditSpec::Set(input));
                }
                Some(Modal::Add { input }) => {
                    self.modal = Some(Modal::Add {
                        input: input.clone(),
                    });
                    self.say(
                        Tone::Error,
                        vec![format!("{input:?} is not TAG=VALUE, as in Artist=Ana Ruiz")],
                    );
                }
                other => self.modal = other,
            },
            Message::Cancel => {
                self.modal = None;
                self.confirm = None;
                self.settings = None;
            }
            Message::Remove => self.remove_selected(),
            Message::StripMenu if self.current().is_some() => self.modal = Some(Modal::Strip),
            Message::StripMenu => {}
            Message::Strip(preset) => {
                self.modal = None;
                self.add_spec(EditSpec::Strip(preset));
            }
            Message::Undo => self.undo(),
            Message::Discard => {
                if self.current().is_some_and(|f| !f.pending.is_empty()) {
                    self.confirm = Some(Confirm::Discard);
                }
            }
            Message::Save => self.save(),
            Message::Restore => {
                if self.current().is_some_and(|f| f.has_backup) {
                    self.confirm = Some(Confirm::Restore);
                }
            }
            Message::Confirmed => match self.confirm.take() {
                Some(Confirm::Restore) => self.restore(),
                Some(Confirm::Discard) => {
                    if let Some(f) = self.file.and_then(|i| self.files.get_mut(i)) {
                        f.pending.clear();
                        f.preview = None;
                    }
                    self.say(Tone::Info, vec!["The unsaved edits were discarded.".into()]);
                }
                None => {}
            },
            Message::DismissNotice => self.notice = None,
            Message::Settings => self.settings = Some(0),
            Message::SettingsPage(i) => self.settings = Some(i),
            Message::Backup(on) => self.set_backup(on),
            Message::Appearance(a) => self.appearance = a,
            Message::SystemAppearance(dark) => self.system_dark = dark,
            Message::Copy => {
                if let Some((_, entry)) = self.selected() {
                    return vec![Effect::Copy(entry.display.clone())];
                }
            }
        }
        Vec::new()
    }

    fn say(&mut self, tone: Tone, lines: Vec<String>) {
        self.notice = Some((tone, lines));
    }

    fn open_paths(&mut self, paths: Vec<PathBuf>) -> Vec<Effect> {
        let mut effects = Vec::new();
        for path in paths {
            // Opening a file that is open shows it.
            match self.files.iter().position(|f| f.path == path) {
                Some(i) => self.file = Some(i),
                None => {
                    let f = File::open(path);
                    if f.doc.is_ok() {
                        effects.push(Effect::Decode(f.path.clone()));
                    }
                    self.files.push(f);
                    self.file = Some(self.files.len() - 1);
                }
            }
            self.selected = None;
            self.scroll = 0.0;
        }
        if let Some(Err(why)) = self.current().map(|f| &f.doc) {
            let why = why.clone();
            self.say(Tone::Error, vec![why]);
        }
        effects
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
                self.say(Tone::Error, vec![line]);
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
                self.say(Tone::Error, vec![line]);
            }
        }
    }

    /// Add an edit to the shown file's unsaved ones, if it can be made: the
    /// preview is the core's verified edit, so a refusal is shown and the
    /// edit is not kept.
    fn add_spec(&mut self, spec: EditSpec) {
        let Some(i) = self.file else {
            return;
        };
        let f = &mut self.files[i];
        let mut specs = f.pending.clone();
        specs.push(spec);
        match files::preview_with(&Disk, &f.path, &specs) {
            Ok(preview) if preview.changes.is_empty() => {
                self.say(Tone::Info, vec!["That changes nothing.".into()]);
            }
            Ok(preview) => {
                let notes: Vec<String> =
                    preview.notes.iter().map(|n| format!("Note: {n}")).collect();
                f.pending = specs;
                f.preview = Some(preview);
                if notes.is_empty() {
                    self.notice = None;
                } else {
                    self.say(Tone::Info, notes);
                }
            }
            Err(e) => self.say(Tone::Error, vec![e.to_string()]),
        }
    }

    fn undo(&mut self) {
        let Some(f) = self.file.and_then(|i| self.files.get_mut(i)) else {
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
    }

    fn save(&mut self) {
        let backup = self.backup;
        let Some(f) = self.file.and_then(|i| self.files.get_mut(i)) else {
            return;
        };
        if f.pending.is_empty() {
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
                let line = report::edit_lines(&r, Path::new(&f.name()))
                    .pop()
                    .unwrap_or_default();
                *f = f.reopened();
                self.say(Tone::Info, vec![line]);
            }
            Err(e) => self.say(Tone::Error, vec![e.to_string()]),
        }
    }

    fn restore(&mut self) {
        let Some(f) = self.file.and_then(|i| self.files.get_mut(i)) else {
            return;
        };
        match files::restore_with(&Disk, &f.path) {
            Ok(bak) => {
                let name = f.name();
                let bak_name = bak
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                *f = f.reopened();
                self.say(
                    Tone::Info,
                    vec![report::restore_line(Path::new(&name), Path::new(&bak_name))],
                );
            }
            Err(e) => self.say(Tone::Error, vec![e.to_string()]),
        }
    }

    fn set_backup(&mut self, on: bool) {
        self.backup = on;
        if let Some(path) = &self.settings_path {
            if let Err(e) = settings::save(path, &settings::Settings { backup: on }) {
                let state = if on { "on" } else { "off" };
                self.say(
                    Tone::Error,
                    vec![format!("Backups are {state} for now, but: {e}")],
                );
            }
        }
    }
}
