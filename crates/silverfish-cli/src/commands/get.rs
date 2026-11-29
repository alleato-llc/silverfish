//! `silverfish get`: one tag's value.

use silverfish_core::{files, report};

use crate::args::GetArgs;

pub fn run(args: GetArgs) -> Result<(), String> {
    let (tag, entry) = files::get_file(&args.file, &args.tag).map_err(|e| e.to_string())?;
    if args.json {
        let json = serde_json::json!({
            "tag": report::tag_label(tag),
            "entry": entry,
        });
        println!("{json}");
    } else {
        println!("{}", report::get_line(&entry));
    }
    Ok(())
}
