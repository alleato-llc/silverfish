//! `silverfish config`: show or change the shared settings.

use silverfish_core::settings::{self, Settings};

use crate::args::ConfigArgs;

pub fn run(args: ConfigArgs) -> Result<(), String> {
    let path =
        settings::default_path().ok_or("no settings location: set SILVERFISH_SETTINGS or HOME")?;
    let mut current = settings::load(&path).map_err(|e| e.to_string())?;
    match (args.name.as_deref(), args.value.as_deref()) {
        (None, _) => {
            println!("backup = {}", switch(current.backup));
            eprintln!("(from {})", path.display());
        }
        (Some("backup"), None) => println!("{}", switch(current.backup)),
        (Some("backup"), Some(value)) => {
            current = Settings {
                backup: settings::parse_switch(value)?,
            };
            settings::save(&path, &current).map_err(|e| e.to_string())?;
            println!("backup = {}", switch(current.backup));
        }
        (Some(other), _) => {
            return Err(format!(
                "{other:?} is not a setting; the one setting is backup"
            ))
        }
    }
    Ok(())
}

fn switch(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}
