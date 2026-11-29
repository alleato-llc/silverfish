//! `silverfish diff`: how two files' metadata differ.

use silverfish_core::{files, report};

use crate::args::DiffArgs;

pub fn run(args: DiffArgs) -> Result<(), String> {
    let changes = files::diff_files(&args.a, &args.b).map_err(|e| e.to_string())?;
    if args.json {
        println!(
            "{}",
            serde_json::to_string(&changes).map_err(|e| e.to_string())?
        );
    } else {
        for line in report::diff_lines(&args.a, &args.b, &changes) {
            println!("{line}");
        }
    }
    Ok(())
}
