//! What to tell the user, in words.
//!
//! Every frontend reports the same facts, so the sentences live here: the
//! CLI prints these lines, and the TUI and GUI will show them.
//!
//! Text that came out of a file (a camera's model name, a comment, a chunk
//! name) is shown through [`printable`]: a file can hold control characters,
//! and a terminal obeys them.

use std::path::Path;

use crate::doc::MetadataDoc;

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
