//! What to tell the user, in words.
//!
//! Every frontend reports the same facts, so the sentences live here: the
//! CLI prints these lines, and the TUI and GUI will show them.

use std::path::Path;

use crate::doc::MetadataDoc;

/// The lines `show` prints for `doc`, read from `path`: the file, then one
/// line per container item.
pub fn show_lines(doc: &MetadataDoc, path: &Path) -> Vec<String> {
    let mut lines = vec![format!(
        "{}: {}, {} bytes, {} {}",
        path.display(),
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
    lines
}
