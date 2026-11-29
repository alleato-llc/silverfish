//! `set`, `rm`, `strip` and `restore`: arguments to an `EditRequest`, the
//! shared service, the report.

use silverfish_core::files::{self, EditRequest, EditSpec};
use silverfish_core::{report, settings};

use crate::args::{RestoreArgs, RmArgs, SaveArgs, SetArgs, StripArgs};

pub fn set(args: SetArgs) -> Result<(), String> {
    let specs = args.assignments.into_iter().map(EditSpec::Set).collect();
    run(args.file, specs, &args.save)
}

pub fn rm(args: RmArgs) -> Result<(), String> {
    let specs = args.tags.into_iter().map(EditSpec::Remove).collect();
    run(args.file, specs, &args.save)
}

pub fn strip(args: StripArgs) -> Result<(), String> {
    run(args.file, vec![EditSpec::Strip(args.preset)], &args.save)
}

pub fn restore(args: RestoreArgs) -> Result<(), String> {
    let backup = files::restore_file(&args.file).map_err(|e| e.to_string())?;
    println!("{}", report::restore_line(&args.file, &backup));
    Ok(())
}

fn run(file: std::path::PathBuf, specs: Vec<EditSpec>, save: &SaveArgs) -> Result<(), String> {
    let request = EditRequest {
        path: file,
        specs,
        out: save.out.clone(),
        dry_run: save.dry_run,
        backup: backup(save)?,
        force: save.force,
    };
    let edited = files::edit_file(&request).map_err(|e| e.to_string())?;
    for line in report::edit_lines(&edited, &request.path) {
        println!("{line}");
    }
    Ok(())
}

/// Whether to keep a .bak: a flag for this run, else the setting.
fn backup(save: &SaveArgs) -> Result<bool, String> {
    if save.backup || save.no_backup {
        return Ok(save.backup);
    }
    match settings::default_path() {
        Some(path) => settings::load(&path)
            .map(|s| s.backup)
            .map_err(|e| e.to_string()),
        None => Ok(settings::Settings::default().backup),
    }
}
