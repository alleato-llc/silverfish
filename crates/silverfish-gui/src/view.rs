//! Drawing the [`App`]: a pure function of its state, built from rime's
//! components. Only file names are shown, never the folder a file is in,
//! which also keeps the headless renders the same from one run to the next.

use iced::widget::{center, column, container, row, scrollable, text, Space};
use iced::{Element, Font, Length};
use rime::theme::{self, Palette};
use rime::widgets::{
    button, caption, card, dialog, image_view, modal_sized, section, segmented, settings,
    status_bar, table, text_field, toggle, Scaling, TableColumn,
};
use silverfish_core::report::{change_line, printable};
use silverfish_core::Preset;

use crate::app::{App, Appearance, Confirm, Group, Message, Modal, Row, Tone};

/// The ids of the text inputs, for focusing them and for the tests to
/// find them.
pub const FILTER: &str = "filter";
/// The edit form's value.
pub const VALUE: &str = "value";
/// The add form's `TAG=VALUE`.
pub const ASSIGNMENT: &str = "assignment";

fn id(name: &'static str) -> iced::advanced::widget::Id {
    iced::advanced::widget::Id::new(name)
}

/// The width of the file list and of the detail pane.
const FILES_WIDTH: f32 = 220.0;
const DETAIL_WIDTH: f32 = 360.0;
/// The most of a value, and of its bytes, the detail pane shows.
const MAX_BYTES: usize = 512;

/// The whole window.
pub fn view(app: &App) -> Element<'_, Message> {
    let p = app.palette();
    let _scope = theme::enter(p);

    let body: Element<'_, Message> = if app.files().is_empty() {
        empty(&p)
    } else {
        row![files(app), tags(app), detail(app, &p)]
            .spacing(12)
            .height(Length::Fill)
            .into()
    };
    let mut page = column![toolbar(app)].spacing(10).padding(14);
    if let Some((tone, lines)) = app.notice() {
        page = page.push(notice(tone, lines, &p));
    }
    page = page.push(body).push(status(app));
    let base: Element<'_, Message> = container(page)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::background(p.bg))
        .into();
    overlay(app, base)
}

fn toolbar(app: &App) -> Element<'_, Message> {
    let open = app.current().is_some();
    let pending = app.current().is_some_and(|f| !f.pending.is_empty());
    let mut bar = row![button::secondary("Open…", Message::Open)].spacing(8);
    if open {
        bar = bar
            .push(button::secondary("Add tag…", Message::Add))
            .push(button::secondary("Strip…", Message::StripMenu));
    }
    bar = bar.push(Space::new().width(Length::Fill));
    if app.current().is_some_and(|f| f.has_backup) {
        bar = bar.push(button::bordered("Restore original…", Message::Restore));
    }
    bar = bar.push(button::ghost("Settings", Message::Settings));
    if open {
        bar = bar.push(
            button::primary("Save", Message::Save).on_press_maybe(pending.then_some(Message::Save)),
        );
    }
    bar.into()
}

fn notice<'a>(tone: Tone, lines: &[String], p: &Palette) -> Element<'a, Message> {
    let color = match tone {
        Tone::Info => p.ink,
        Tone::Error => p.danger,
    };
    let lines: Vec<Element<'a, Message>> = lines
        .iter()
        .map(|l| text(printable(l)).size(13).color(color).into())
        .collect();
    let surface = p.surface;
    container(
        row![
            column(lines).spacing(2).width(Length::Fill),
            button::ghost_compact("Dismiss", Message::DismissNotice),
        ]
        .spacing(8),
    )
    .padding([8, 12])
    .width(Length::Fill)
    .style(move |_| container::background(surface))
    .into()
}

fn empty<'a>(p: &Palette) -> Element<'a, Message> {
    center(
        column![
            text("silverfish").size(28).color(p.ink),
            text("Open an image to see and edit its metadata: EXIF, IPTC and XMP.")
                .size(14)
                .color(p.muted),
            button::primary("Open…", Message::Open),
            caption("JPEG, PNG, WebP or TIFF. You can also drop files on the window."),
        ]
        .spacing(14)
        .align_x(iced::Alignment::Center),
    )
    .into()
}

fn files(app: &App) -> Element<'_, Message> {
    let mut list = column![section("Files")].spacing(4);
    for (i, f) in app.files().iter().enumerate() {
        let mut label = printable(&f.name());
        if !f.pending.is_empty() {
            label.push_str("  ●");
        }
        let b = if app.selected_file() == Some(i) {
            button::secondary(&label, Message::SelectFile(i))
        } else {
            button::ghost(&label, Message::SelectFile(i))
        };
        list = list.push(b.width(Length::Fill));
        if f.has_backup {
            list = list.push(caption("   has a .bak"));
        }
    }
    container(scrollable(list)).width(FILES_WIDTH).into()
}

fn tags(app: &App) -> Element<'_, Message> {
    let labels: Vec<String> = Group::ALL
        .iter()
        .map(|&g| {
            let dirty = if app.group_changed(g) { " ●" } else { "" };
            format!("{} {}{dirty}", g.label(), app.count(g))
        })
        .collect();
    let options: Vec<(&str, Group)> = labels.iter().map(String::as_str).zip(Group::ALL).collect();
    let tabs = segmented(&options, app.group(), Message::Group);
    let filter = text_field("Filter tags", app.filter(), Message::Filter).id(id(FILTER));

    let Some(file) = app.current() else {
        return column![tabs].into();
    };
    let Some(doc) = file.shown() else {
        let why = file.doc.as_ref().err().cloned().unwrap_or_default();
        return column![
            tabs,
            text(printable(&why)).size(13).color(app.palette().danger)
        ]
        .spacing(10)
        .width(Length::Fill)
        .into();
    };
    let rows = app.rows();
    let cells: Vec<[String; 3]> = rows
        .iter()
        .map(|r| match *r {
            Row::Tag(s, e) => {
                let section = &doc.sections[s];
                let entry = &section.entries[e];
                let mark = if app.is_changed(section, entry) {
                    "● "
                } else {
                    ""
                };
                [
                    printable(&section.name),
                    format!("{mark}{}", printable(&entry.name)),
                    printable(&entry.display),
                ]
            }
            Row::Item(i) => {
                let item = &doc.container[i];
                [
                    item.name.clone(),
                    item.bytes.to_string(),
                    item.holds.clone().unwrap_or_default(),
                ]
            }
        })
        .collect();
    let columns = if app.group() == Group::Container {
        vec![
            TableColumn::fixed("Item", 120.0),
            TableColumn::fixed("Bytes", 110.0),
            TableColumn::fill("Holds"),
        ]
    } else {
        vec![
            TableColumn::fixed("Section", 130.0),
            TableColumn::fixed("Tag", 230.0),
            TableColumn::fill("Value"),
        ]
    };
    let changed: Vec<bool> = cells.iter().map(|c| c[1].starts_with("● ")).collect();
    let accent = app.palette().accent;
    let grid = table(rows.len(), columns, move |r, c| cells[r][c].clone())
        .cell_color(move |r, _| changed[r].then_some(accent))
        .selected(app.selected_row())
        .offset(app.scroll())
        .on_scroll(Message::Scroll)
        .on_select(Message::SelectRow);
    let empty_note: Option<Element<'_, Message>> = rows.is_empty().then(|| {
        caption(if app.filter().is_empty() {
            "Nothing here in this file."
        } else {
            "No tag matches the filter."
        })
    });
    let mut out = column![tabs, filter].spacing(10).width(Length::Fill);
    out = match empty_note {
        Some(note) => out.push(note),
        None => out.push(grid),
    };
    out.into()
}

fn detail<'a>(app: &'a App, p: &Palette) -> Element<'a, Message> {
    let mut content = column![].spacing(10);
    if let Some((sec, entry)) = app.selected() {
        let read_only = silverfish_core::edit::reference(sec, entry).is_none();
        let mut actions = row![].spacing(8);
        if read_only {
            actions = actions.push(caption("Read only: the MakerNote is kept byte for byte."));
        } else {
            actions = actions
                .push(button::secondary("Edit…", Message::Edit))
                .push(button::bordered("Remove", Message::Remove));
        }
        actions = actions.push(button::ghost("Copy", Message::Copy));
        let value: String = printable(&entry.display).chars().take(MAX_BYTES).collect();
        let mut card_body = column![
            section(&format!("{}:{}", sec.name, printable(&entry.name))),
            caption(&format!(
                "{}, {} {}",
                entry.type_name,
                entry.count,
                if entry.count == 1 { "item" } else { "items" }
            )),
            // XMP is text in a packet: it has a source, not an offset.
            caption(&if sec.ifd == silverfish_core::IfdKind::Xmp {
                format!("in {}", sec.source)
            } else {
                format!("in {}, at offset {}", sec.source, entry.offset)
            }),
            text(value).size(14).color(p.ink),
            actions,
        ]
        .spacing(8);
        if !entry.raw.is_empty() {
            card_body = card_body.push(caption("Bytes")).push(
                text(hex(&entry.raw))
                    .font(Font::MONOSPACE)
                    .size(11)
                    .color(p.muted),
            );
        }
        content = content.push(card(card_body));
    } else if let Some(file) = app.current() {
        let mut card_body = column![section(&printable(&file.name()))].spacing(6);
        card_body = card_body.push(picture(file, p));
        match file.shown() {
            Some(doc) => {
                card_body = card_body.push(caption(&format!(
                    "{}, {} bytes",
                    doc.format,
                    grouped(doc.file_bytes)
                )));
                for problem in &doc.problems {
                    card_body = card_body.push(text(printable(problem)).size(13).color(p.danger));
                }
                card_body =
                    card_body.push(caption("Select a tag to see it, edit it or remove it."));
            }
            None => card_body = card_body.push(caption("This file cannot be read.")),
        }
        content = content.push(card(card_body));
    }
    if let Some(file) = app.current().filter(|f| !f.changes().is_empty()) {
        let changes = file.changes();
        let mut card_body = column![section(&format!(
            "Unsaved: {} {}",
            changes.len(),
            if changes.len() == 1 {
                "change"
            } else {
                "changes"
            }
        ))]
        .spacing(4);
        for c in changes {
            card_body = card_body.push(text(change_line(c)).size(12).color(p.ink));
        }
        card_body = card_body.push(
            row![
                button::primary("Save", Message::Save),
                button::secondary("Undo", Message::Undo),
                button::ghost("Discard…", Message::Discard),
            ]
            .spacing(8),
        );
        content = content.push(card(card_body));
    }
    container(scrollable(content)).width(DETAIL_WIDTH).into()
}

/// The file's preview, fitted inside `PICTURE_MAX`, or why there is none.
fn picture<'a>(file: &'a crate::app::File, p: &Palette) -> Element<'a, Message> {
    match &file.picture {
        Some(Ok(shown)) => {
            // The exact size it is drawn at: fitted inside the pane's
            // `PICTURE_MAX` box, keeping its shape, and never past 8x its own
            // pixels, so a tiny image is not stretched into a smear.
            let (w, h) = (shown.width as f32, shown.height as f32);
            let scale = (PICTURE_MAX.0 / w).min(PICTURE_MAX.1 / h).min(8.0);
            let (w, h) = ((w * scale).round(), (h * scale).round());
            column![
                container(
                    container(image_view(&shown.texture, Scaling::Smooth))
                        .width(w)
                        .height(h)
                        .clip(true),
                )
                .width(Length::Fill)
                .center_x(Length::Fill),
                caption(&format!(
                    "{} × {} pixels",
                    grouped(shown.size.0.into()),
                    grouped(shown.size.1.into())
                )),
            ]
            .spacing(6)
            .into()
        }
        Some(Err(why)) => text(format!("No preview: {}", printable(why)))
            .size(12)
            .color(p.muted)
            .into(),
        None => caption("Decoding the preview…"),
    }
}

/// The box the preview is fitted inside: the detail card's inner width, and
/// a height that leaves room for the rest of the card.
const PICTURE_MAX: (f32, f32) = (288.0, 240.0);

fn status(app: &App) -> Element<'_, Message> {
    let left = match app.current() {
        Some(f) => match f.shown() {
            Some(doc) => format!(
                "{} · {} · {} bytes",
                printable(&f.name()),
                doc.format,
                grouped(doc.file_bytes)
            ),
            None => printable(&f.name()),
        },
        None => String::new(),
    };
    let right = if app.backup() {
        "Backups on: the first save keeps the original as .bak"
    } else {
        "Backups off"
    };
    status_bar(&left, right)
}

fn overlay<'a>(app: &'a App, base: Element<'a, Message>) -> Element<'a, Message> {
    if let Some(page) = app.settings_page() {
        let content: Element<'a, Message> = match page {
            0 => column![
                section("Saving"),
                toggle(
                    "Keep the original as <name>.bak the first time a file is saved",
                    app.backup(),
                    Message::Backup(!app.backup()),
                ),
                caption("A later save never replaces the .bak, and Restore original puts it back. Shared with the command line and the terminal UI."),
            ]
            .spacing(12)
            .into(),
            _ => column![
                section("Appearance"),
                segmented(
                    &[
                        ("System", Appearance::System),
                        ("Light", Appearance::Light),
                        ("Dark", Appearance::Dark),
                    ],
                    app.appearance(),
                    Message::Appearance,
                ),
            ]
            .spacing(12)
            .into(),
        };
        return settings(
            base,
            &["Saving", "Appearance"],
            page,
            Message::SettingsPage,
            content,
            None,
            Message::Cancel,
        );
    }
    if let Some(confirm) = app.confirm() {
        let (title, message, action) = match confirm {
            Confirm::Restore => (
                "Restore the original?",
                "The .bak goes back over the file, undoing every save since the first. The .bak is used up.",
                button::danger("Restore", Message::Confirmed),
            ),
            Confirm::Discard => (
                "Discard the unsaved edits?",
                "The file stays as it is on disk.",
                button::danger("Discard", Message::Confirmed),
            ),
        };
        return dialog(
            base,
            title,
            message,
            vec![
                button::secondary("Cancel", Message::Cancel).into(),
                action.into(),
            ],
            Message::Cancel,
        );
    }
    let Some(form) = app.modal() else {
        return base;
    };
    let actions = |apply: &str| {
        row![
            Space::new().width(Length::Fill),
            button::secondary("Cancel", Message::Cancel),
            button::primary(apply, Message::Apply),
        ]
        .spacing(8)
    };
    let body: Element<'a, Message> = match form {
        Modal::Edit { reference, input } => column![
            section("Edit"),
            caption(reference),
            text_field("Value", input, Message::Input)
                .id(id(VALUE))
                .on_submit(Message::Apply),
            actions("Apply"),
        ]
        .spacing(12)
        .into(),
        Modal::Add { input } => column![
            section("Add a tag"),
            caption("TAG=VALUE, as in Artist=Ana Ruiz, IPTC:Keywords=dusk, boats or XMP-dc:title=Evening"),
            text_field("TAG=VALUE", input, Message::Input)
                .id(id(ASSIGNMENT))
                .on_submit(Message::Apply),
            actions("Add"),
        ]
        .spacing(12)
        .into(),
        Modal::Strip => column![
            section("Strip"),
            strip_choice("GPS", "Where it was taken, from the EXIF and the XMP.", Preset::Gps),
            strip_choice("Serials", "Serial numbers and owner names.", Preset::Serials),
            strip_choice("All", "Every tag but what the image needs to look the same.", Preset::All),
            row![Space::new().width(Length::Fill), button::secondary("Cancel", Message::Cancel)],
        ]
        .spacing(12)
        .into(),
    };
    modal_sized(base, body, Message::Cancel, 520.0)
}

fn strip_choice<'a>(label: &str, what: &str, preset: Preset) -> Element<'a, Message> {
    row![
        button::secondary(label, Message::Strip(preset)).width(110),
        caption(what),
    ]
    .spacing(12)
    .align_y(iced::Alignment::Center)
    .into()
}

/// Eight bytes a line, offset first; cut at [`MAX_BYTES`].
pub fn hex(bytes: &[u8]) -> String {
    let mut lines: Vec<String> = bytes
        .chunks(8)
        .take(MAX_BYTES / 8)
        .enumerate()
        .map(|(i, chunk)| {
            let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
            let text: String = chunk
                .iter()
                .map(|&b| {
                    if b.is_ascii_graphic() || b == b' ' {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            format!("{:04x}  {:<23}  {text}", i * 8, hex.join(" "))
        })
        .collect();
    if bytes.len() > MAX_BYTES {
        lines.push(format!("… {} more bytes", bytes.len() - MAX_BYTES));
    }
    lines.join("\n")
}

/// `1234567` as `1,234,567`.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
