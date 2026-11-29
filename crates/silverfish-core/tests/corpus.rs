//! The real-world corpus: files from real cameras, phones and editors.
//!
//! Every intact file must read with nothing unaccounted for and write back
//! byte for byte. A file in the `broken` group must never panic, and a
//! rewrite of it must be refused rather than quietly shortened. Without a
//! corpus (CI, or a machine without `../silverfish-corpus`) this says so and
//! does nothing.

use silverfish_core::{read, write_unchanged};
use silverfish_fixtures::corpus::CorpusLoader;

#[test]
fn every_corpus_file_reads_and_writes_back_unchanged() {
    let Some(corpus) = CorpusLoader::from_env() else {
        eprintln!("no corpus; see PLAN.md for where it lives");
        return;
    };
    let corpus = corpus.unwrap_or_else(|e| panic!("the corpus: {e}"));
    let mut failures = Vec::new();
    for entry in corpus.entries() {
        let bytes = corpus.load(entry).unwrap_or_else(|e| panic!("{e}"));
        let key = &entry.key;
        if entry.group == "broken" {
            // Reading may fail; it must not panic. A rewrite is the input or
            // a refusal.
            let _ = read(&bytes);
            if let Ok(out) = write_unchanged(&bytes) {
                if out != bytes {
                    failures.push(format!("{key}: a rewrite changed a broken file"));
                }
            }
            continue;
        }
        match read(&bytes) {
            Err(e) => failures.push(format!("{key}: {e}")),
            Ok(doc) => {
                if doc.sections.is_empty() {
                    failures.push(format!("{key}: no EXIF read"));
                }
                for problem in &doc.problems {
                    failures.push(format!("{key}: {problem}"));
                }
            }
        }
        match write_unchanged(&bytes) {
            Ok(out) if out == bytes => {}
            Ok(_) => failures.push(format!("{key}: the no-op write changed it")),
            Err(e) => failures.push(format!("{key}: the no-op write refused: {e}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} corpus files failed:\n{}",
        failures.len(),
        corpus.entries().len(),
        failures.join("\n")
    );
}
