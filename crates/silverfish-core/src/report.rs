//! What to tell the user, in words.
//!
//! Every frontend reports the same facts, so the sentences live here: the
//! CLI prints these lines, and the TUI and GUI will show them.
//!
//! Text that came out of a file (a camera's model name, a comment, a chunk
//! name) is shown through [`printable`]: a file can hold control characters,
//! and a terminal obeys them.

use std::path::Path;

use crate::compare::Change;
use crate::doc::{Entry, MetadataDoc};
use crate::files::{Backup, EditReport, Saved};

/// The longest value `show` prints on one line; the rest is elided. JSON
/// carries values whole.
const MAX_SHOWN: usize = 120;

/// The lines `show` prints for `doc`, read from `path`: the file, its
/// container item by item, then each metadata section, then anything that
/// could not be read.
pub fn show_lines(doc: &MetadataDoc, path: &Path) -> Vec<String> {
    let mut lines = vec![format!(
        "{}: {}, {} bytes, {} {}",
        printable(&path.display().to_string()),
        doc.format,
        doc.file_bytes,
        doc.container.len(),
        if doc.container.len() == 1 {
            "container item"
        } else {
            "container items"
        }
    )];
    let width = doc
        .container
        .iter()
        .map(|item| item.name.chars().count())
        .max()
        .unwrap_or(0);
    for item in &doc.container {
        let mut line = format!("  {:<width$}  {:>9} bytes", item.name, item.bytes);
        if let Some(holds) = &item.holds {
            line.push_str("  ");
            line.push_str(holds);
        }
        lines.push(line);
    }

    for section in &doc.sections {
        lines.push(String::new());
        lines.push(format!(
            "{} ({} {}, from {})",
            section.name,
            section.entries.len(),
            if section.entries.len() == 1 {
                "entry"
            } else {
                "entries"
            },
            section.source
        ));
        let width = section
            .entries
            .iter()
            .map(|e| e.name.chars().count())
            .max()
            .unwrap_or(0);
        for entry in &section.entries {
            lines.push(format!(
                "  {:<width$}  {}",
                entry.name,
                elide(&printable(&entry.display))
            ));
        }
        for problem in &section.problems {
            lines.push(format!("  (could not read: {})", printable(problem)));
        }
    }
    if doc.sections.is_empty() {
        lines.push(String::new());
        lines.push("No EXIF metadata.".to_string());
    }

    if !doc.problems.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "Could not read everything ({}):",
            doc.problems.len()
        ));
        for problem in &doc.problems {
            lines.push(format!("  {}", printable(problem)));
        }
    }
    lines
}

/// One change as a line: `+` added, `-` removed, `~` changed.
pub fn change_line(change: &Change) -> String {
    let what = format!("{}:{}", change.section, change.name);
    let show = |v: &str| elide(&printable(v));
    match (&change.before, &change.after) {
        (None, Some(after)) => format!("+ {what} = {}", show(after)),
        (Some(before), None) => format!("- {what} (was {})", show(before)),
        (Some(before), Some(after)) => format!("~ {what}: {} -> {}", show(before), show(after)),
        (None, None) => format!("~ {what}"),
    }
}

/// The lines an edit of `path` prints: each change, any notes, then where
/// the result went.
pub fn edit_lines(report: &EditReport, path: &Path) -> Vec<String> {
    let file = printable(&path.display().to_string());
    // Notes come first when nothing changed: they may say why (serials
    // that only the MakerNote holds).
    let notes = report.notes.iter().map(|n| format!("Note: {n}"));
    if report.changes.is_empty() {
        let mut lines: Vec<String> = notes.collect();
        lines.push(format!("Nothing to change in {file}; it was not written."));
        return lines;
    }
    let mut lines: Vec<String> = report.changes.iter().map(change_line).collect();
    lines.extend(notes);
    let n = report.changes.len();
    let changes = format!("{n} {}", if n == 1 { "change" } else { "changes" });
    lines.push(match &report.saved {
        Saved::DryRun => format!("Dry run: {changes} to {file}; nothing was written."),
        Saved::Unchanged => format!("Nothing to change in {file}; it was not written."),
        Saved::Copy(out) => format!(
            "Saved {changes} to {}; {file} is unchanged.",
            printable(&out.display().to_string())
        ),
        Saved::InPlace(Backup::Made(bak)) => format!(
            "Saved {changes} to {file}; the original is kept as {}. `silverfish restore` puts it back.",
            printable(&bak.display().to_string())
        ),
        Saved::InPlace(Backup::Kept(bak)) => format!(
            "Saved {changes} to {file}; {} still holds the original from before the first save.",
            printable(&bak.display().to_string())
        ),
        Saved::InPlace(Backup::Off) => {
            format!("Saved {changes} to {file}; backups are off, so no copy of the original was kept.")
        }
    });
    lines
}

/// The line `restore` prints.
pub fn restore_line(path: &Path, backup: &Path) -> String {
    format!(
        "Restored {} from {}; every change since the first save is undone.",
        printable(&path.display().to_string()),
        printable(&backup.display().to_string())
    )
}

/// The line `get` prints: the value as it reads.
pub fn get_line(entry: &Entry) -> String {
    printable(&entry.display)
}

/// The lines `diff` prints for `a` against `b`.
pub fn diff_lines(a: &Path, b: &Path, changes: &[Change]) -> Vec<String> {
    let (a, b) = (
        printable(&a.display().to_string()),
        printable(&b.display().to_string()),
    );
    if changes.is_empty() {
        return vec![format!("{a} and {b} carry the same metadata.")];
    }
    let n = changes.len();
    let mut lines = vec![format!(
        "{n} {} from {a} to {b}:",
        if n == 1 { "difference" } else { "differences" }
    )];
    lines.extend(changes.iter().map(change_line));
    lines
}

/// Text from a file made safe to show: control characters, and the
/// bidirectional overrides that make text read in another order than it is
/// stored, are shown as escapes (`\u{1b}`) rather than obeyed.
pub fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || is_bidi_control(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn elide(text: &str) -> String {
    if text.chars().count() <= MAX_SHOWN {
        return text.to_string();
    }
    let kept: String = text.chars().take(MAX_SHOWN).collect();
    format!("{kept}... ({} characters)", text.chars().count())
}
