//! Drawing the [`App`] into a frame. Nothing here changes state.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use silverfish_core::report::printable;

use crate::app::{App, Modal, Pane, Row, Tone};

/// The longest value or hex dump the detail pane shows.
const MAX_BYTES: usize = 512;

/// Draw the whole interface.
pub fn render(app: &App, frame: &mut Frame) {
    let [title, body, status, keys] = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(4),
            Constraint::Length(1),
        ])
        .areas(frame.area());
    let backup = if app.backup() { "on" } else { "off" };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("silverfish", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(format!("  backups: {backup}")),
        ])),
        title,
    );
    let [files, tags, detail] = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(22),
            Constraint::Percentage(43),
            Constraint::Percentage(35),
        ])
        .areas(body);
    render_files(app, frame, files);
    render_tags(app, frame, tags);
    render_detail(app, frame, detail);

    let (lines, tone) = app.status();
    let style = match tone {
        Tone::Info => Style::default(),
        Tone::Error => Style::default().fg(Color::Red),
    };
    frame.render_widget(
        Paragraph::new(
            lines
                .iter()
                .map(|l| Line::from(printable(l)))
                .collect::<Vec<_>>(),
        )
        .style(style)
        .wrap(Wrap { trim: false })
        .block(Block::default().borders(Borders::TOP)),
        status,
    );
    frame.render_widget(Paragraph::new(key_hint(app)), keys);

    if let Some(modal) = app.modal() {
        render_modal(modal, frame);
    }
}

fn focused(app: &App, pane: Pane) -> Style {
    if app.pane() == pane && app.modal().is_none() {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default()
    }
}

fn render_files(app: &App, frame: &mut Frame, area: Rect) {
    let items: Vec<ListItem> = app
        .files()
        .iter()
        .map(|f| {
            let name = f.path.file_name().map_or_else(
                || f.path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let mut marks = vec![printable(&name)];
            if !f.pending.is_empty() {
                marks.push("*".into());
            }
            if f.has_backup {
                marks.push(".bak".into());
            }
            ListItem::new(marks.join(" "))
        })
        .collect();
    let mut state = ListState::default().with_selected(Some(app.selected_file()));
    frame.render_stateful_widget(
        List::new(items)
            .block(
                Block::default()
                    .title("Files")
                    .borders(Borders::ALL)
                    .border_style(focused(app, Pane::Files)),
            )
            .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
        area,
        &mut state,
    );
}

fn render_tags(app: &App, frame: &mut Frame, area: Rect) {
    let block = |title: String| {
        Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(focused(app, Pane::Tags))
    };
    let (filter, typing) = app.filter();
    let title = match (filter.is_empty(), typing) {
        (_, true) => format!("Tags  /{filter}_"),
        (false, false) => format!("Tags  /{filter}"),
        (true, false) => "Tags".to_string(),
    };
    let Some(file) = app.current() else {
        frame.render_widget(Paragraph::new("").block(block(title)), area);
        return;
    };
    let Some(doc) = file.shown() else {
        let why = file.doc.as_ref().err().cloned().unwrap_or_default();
        frame.render_widget(
            Paragraph::new(printable(&why))
                .style(Style::default().fg(Color::Red))
                .wrap(Wrap { trim: false })
                .block(block(title)),
            area,
        );
        return;
    };
    let items: Vec<ListItem> = app
        .rows()
        .iter()
        .map(|row| match *row {
            Row::Section(s) => {
                let section = &doc.sections[s];
                let mut line = format!("{} ({})", section.name, section.entries.len());
                if !section.problems.is_empty() {
                    line.push_str("  ! problems");
                }
                ListItem::new(line).style(Style::default().add_modifier(Modifier::BOLD))
            }
            Row::Entry(s, e) => {
                let section = &doc.sections[s];
                let entry = &section.entries[e];
                let changed = app.is_changed(section, entry);
                let mark = if changed { "*" } else { " " };
                let line = format!(
                    "{mark} {:<28} {}",
                    printable(&entry.name),
                    printable(&entry.display)
                );
                let style = if changed {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                };
                ListItem::new(line).style(style)
            }
        })
        .collect();
    let mut state = ListState::default().with_selected(Some(app.row()));
    frame.render_stateful_widget(
        List::new(items)
            .block(block(title))
            .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
        area,
        &mut state,
    );
}

fn render_detail(app: &App, frame: &mut Frame, area: Rect) {
    let mut lines: Vec<Line> = Vec::new();
    if let Some(file) = app.current() {
        if let Some((section, entry)) = app.selected() {
            lines.push(Line::from(Span::styled(
                format!("{}:{}", section.name, printable(&entry.name)),
                Style::default().add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(format!(
                "type {}, count {}",
                entry.type_name, entry.count
            )));
            // XMP is text in a packet: it has a source, not an offset.
            lines.push(Line::from(
                if section.ifd == silverfish_core::IfdKind::Xmp {
                    format!("from {}", section.source)
                } else {
                    format!("from {}, offset {}", section.source, entry.offset)
                },
            ));
            lines.push(Line::from(""));
            let value: String = printable(&entry.display).chars().take(MAX_BYTES).collect();
            lines.push(Line::from(value));
            if !entry.raw.is_empty() {
                lines.push(Line::from(""));
                let inner = usize::from(area.width.saturating_sub(2));
                lines.extend(hex(&entry.raw, inner).into_iter().map(Line::from));
            }
        } else if let Some(doc) = file.shown() {
            lines.push(Line::from(Span::styled(
                printable(&file.path.display().to_string()),
                Style::default().add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(format!(
                "{}, {} bytes",
                doc.format, doc.file_bytes
            )));
            for item in &doc.container {
                let holds = item.holds.as_deref().unwrap_or("");
                lines.push(Line::from(format!(
                    "  {:<6} {:>8}  {holds}",
                    item.name, item.bytes
                )));
            }
            for p in &doc.problems {
                lines.push(Line::from(Span::styled(
                    format!("! {}", printable(p)),
                    Style::default().fg(Color::Red),
                )));
            }
        }
        if !file.changes().is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Pending",
                Style::default().add_modifier(Modifier::BOLD),
            )));
            lines.extend(
                file.changes()
                    .iter()
                    .map(|c| Line::from(silverfish_core::report::change_line(c))),
            );
        }
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(Block::default().title("Detail").borders(Borders::ALL)),
        area,
    );
}

/// As many bytes a line as fit in `width` (16, 8 or 4), offset first; cut
/// at [`MAX_BYTES`].
fn hex(bytes: &[u8], width: usize) -> Vec<String> {
    // A line of n bytes: 4 of offset, 2 spaces, 3n - 1 of hex, 2, n of text.
    let per = [16, 8, 4]
        .into_iter()
        .find(|n| 4 + 2 + 3 * n - 1 + 2 + n <= width)
        .unwrap_or(4);
    let mut out: Vec<String> = bytes
        .chunks(per)
        .take(MAX_BYTES / per)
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
            format!(
                "{:04x}  {:<w$}  {text}",
                i * per,
                hex.join(" "),
                w = 3 * per - 1
            )
        })
        .collect();
    if bytes.len() > MAX_BYTES {
        out.push(format!("… {} more bytes", bytes.len() - MAX_BYTES));
    }
    out
}

fn key_hint(app: &App) -> &'static str {
    match (app.modal(), app.filter().1, app.pane()) {
        (Some(_), _, _) => "Enter: confirm   Esc: cancel",
        (None, true, _) => "type to filter   Enter: keep   Esc: clear",
        (None, false, Pane::Files) => "↑↓ file   Enter: tags   a add   x strip   w save   r restore   b backups   ? keys   q quit",
        (None, false, Pane::Tags) => "↑↓ tag   e edit   d remove   a add   / filter   x strip   u undo   w save   ? keys   q quit",
    }
}

fn render_modal(modal: &Modal, frame: &mut Frame) {
    let (title, body): (&str, Vec<String>) = match modal {
        Modal::Edit { reference, input } => (
            "Edit",
            vec![reference.clone(), String::new(), format!("{input}_")],
        ),
        Modal::Add { input } => (
            "Add a tag",
            vec![
                "TAG=VALUE, as in Artist=Ana Ruiz, IPTC:Keywords=a, b or XMP-dc:title=Evening"
                    .into(),
                String::new(),
                format!("{input}_"),
            ],
        ),
        Modal::Strip => (
            "Strip",
            vec![
                "g  GPS: where it was taken, from EXIF and XMP".into(),
                "s  serial numbers and owner names".into(),
                "a  all metadata but what the image needs".into(),
            ],
        ),
        Modal::ConfirmRestore => (
            "Restore",
            vec!["Put the .bak back, undoing every save since the first? y / n".into()],
        ),
        Modal::ConfirmDiscard => (
            "Discard",
            vec!["Drop this file's unsaved edits? y / n".into()],
        ),
        Modal::ConfirmQuit => (
            "Quit",
            vec!["Some files have unsaved edits. Quit without saving them? y / n".into()],
        ),
        Modal::Help => (
            "Keys",
            vec![
                "Tab        files / tags".into(),
                "↑ ↓ j k    move      PgUp PgDn Home End".into(),
                "/          filter tags (Esc clears)".into(),
                "e Enter    edit the tag".into(),
                "a          add a tag (TAG=VALUE)".into(),
                "d          remove the tag".into(),
                "x          strip gps, serials or all".into(),
                "u / U      undo the last edit / discard all".into(),
                "w Ctrl-S   save (keeps a .bak the first time, if backups are on)".into(),
                "r          restore the .bak".into(),
                "b          backups on / off (saved as a setting)".into(),
                "q          quit".into(),
            ],
        ),
    };
    let area = frame.area();
    let width = area.width.saturating_sub(8).min(90);
    let height = (body.len() as u16 + 2).min(area.height);
    let rect = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(
            body.into_iter()
                .map(|l| Line::from(printable(&l)))
                .collect::<Vec<_>>(),
        )
        .wrap(Wrap { trim: false })
        .block(Block::default().title(title).borders(Borders::ALL)),
        rect,
    );
}
