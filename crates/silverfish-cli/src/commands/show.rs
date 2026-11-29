//! `silverfish show`: read a file through the shared service and print what
//! it holds.

use serde::Serialize;
use silverfish_core::{files, report, MetadataDoc};

use crate::args::ShowArgs;

/// The JSON shape: the file's path beside its document.
#[derive(Serialize)]
struct Shown<'a> {
    file: String,
    #[serde(flatten)]
    doc: &'a MetadataDoc,
}

pub fn run(args: ShowArgs) -> Result<(), String> {
    let doc = files::show_file(&args.file).map_err(|e| e.to_string())?;
    if args.json {
        let shown = Shown {
            file: args.file.display().to_string(),
            doc: &doc,
        };
        println!(
            "{}",
            serde_json::to_string(&shown).map_err(|e| e.to_string())?
        );
    } else {
        for line in report::show_lines(&doc, &args.file) {
            println!("{line}");
        }
    }
    Ok(())
}
