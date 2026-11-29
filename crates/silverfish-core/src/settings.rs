//! The settings every frontend shares, kept in one small file.
//!
//! katydid persists nothing; silverfish keeps one choice that has to
//! outlive a run: whether a save keeps a `.bak` of the original. It is read
//! and written here, so the CLI, TUI and GUI agree; each passes the path
//! (usually [`default_path`]), as rime's theme persistence does.
//!
//! The file is lines of `name = value`; `#` starts a comment. Unknown names
//! are an error rather than ignored, so a typo does not silently leave a
//! setting at its default.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// The variable that names the settings file, for tests and for people who
/// keep it elsewhere.
pub const SETTINGS_ENV: &str = "SILVERFISH_SETTINGS";

/// Every setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Whether a save keeps the original as `<name>.bak` the first time the
    /// file is changed. On unless the user turns it off.
    pub backup: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { backup: true }
    }
}

/// Where the settings live: `SILVERFISH_SETTINGS`, else
/// `$XDG_CONFIG_HOME/silverfish/settings`, else
/// `~/.config/silverfish/settings`.
pub fn default_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(SETTINGS_ENV) {
        return Some(PathBuf::from(path));
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("silverfish").join("settings"))
}

/// The settings in `path`; the defaults when there is no file.
pub fn load(path: &Path) -> Result<Settings> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(Error::Io(e)),
    };
    let mut settings = Settings::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let bad =
            |why: String| Error::InvalidEdit(format!("{} line {}: {why}", path.display(), n + 1));
        let (name, value) = line
            .split_once('=')
            .ok_or_else(|| bad(format!("{line:?} is not name = value")))?;
        match name.trim() {
            "backup" => settings.backup = parse_switch(value.trim()).map_err(bad)?,
            other => return Err(bad(format!("{other:?} is not a setting"))),
        }
    }
    Ok(settings)
}

/// Write `settings` to `path`, creating its directory.
pub fn save(path: &Path, settings: &Settings) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = format!(
        "# silverfish settings\n# backup: keep the original as <name>.bak the first time a file is saved\nbackup = {}\n",
        if settings.backup { "on" } else { "off" }
    );
    std::fs::write(path, text)?;
    Ok(())
}

/// `on`/`off` (and their usual spellings) as a switch.
pub fn parse_switch(value: &str) -> std::result::Result<bool, String> {
    match value.to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Ok(true),
        "off" | "false" | "no" | "0" => Ok(false),
        other => Err(format!("{other:?} is not on or off")),
    }
}
