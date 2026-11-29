//! A review capture of the window, rendered headless (iced's simulator and
//! software renderer): no window opens, and nothing needs a display or a
//! screen-recording permission.
//!
//! ```sh
//! SILVERFISH_SHOT=/tmp/x.png cargo run -p silverfish-gui --example shot -- photo.jpg
//! ```
//!
//! - `SILVERFISH_SHOT=<path>`: where the PNG goes (required).
//! - `SILVERFISH_SHOT_THEME=light|dark`: the appearance (light).
//! - `SILVERFISH_SHOT_SIZE=<w>x<h>`: the window size (1280x820).
//! - `SILVERFISH_SHOT_TAB=exif|iptc|xmp|container`: the tab shown.
//! - `SILVERFISH_SHOT_ROW=<n>`: select the n-th row of the table.
//! - `SILVERFISH_SHOT_SET=TAG=VALUE`: add an unsaved edit (shows it pending).
//! - `SILVERFISH_SHOT_MODAL=edit|add|strip|settings`: open a form over it.
//!
//! Files given as arguments are opened; the settings file is not read, so a
//! capture never depends on, or changes, the user's settings.

#[path = "../tests/support/headless.rs"]
mod headless;

use std::path::PathBuf;

use silverfish_gui::{App, Appearance, Group, Message};

fn main() {
    let out = std::env::var_os("SILVERFISH_SHOT").expect("set SILVERFISH_SHOT to the PNG to write");
    let var = |name: &str| std::env::var(name).ok();
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let mut app = App::new(Box::new(headless::NoDialogs), None, paths);
    let decodes = app.decodes();
    headless::settle(&mut app, decodes);
    app.step(Message::Appearance(
        match var("SILVERFISH_SHOT_THEME").as_deref() {
            Some("dark") => Appearance::Dark,
            _ => Appearance::Light,
        },
    ));
    if let Some(tab) = var("SILVERFISH_SHOT_TAB") {
        let group = match tab.as_str() {
            "iptc" => Group::Iptc,
            "xmp" => Group::Xmp,
            "container" => Group::Container,
            _ => Group::Exif,
        };
        app.step(Message::Group(group));
    }
    if let Some(set) = var("SILVERFISH_SHOT_SET") {
        app.step(Message::Add);
        app.step(Message::Input(set));
        app.step(Message::Apply);
    }
    if let Some(row) = var("SILVERFISH_SHOT_ROW").and_then(|r| r.parse().ok()) {
        app.step(Message::SelectRow(row));
    }
    match var("SILVERFISH_SHOT_MODAL").as_deref() {
        Some("edit") => drop(app.step(Message::Edit)),
        Some("add") => drop(app.step(Message::Add)),
        Some("strip") => drop(app.step(Message::StripMenu)),
        Some("settings") => drop(app.step(Message::Settings)),
        _ => {}
    }
    let size = var("SILVERFISH_SHOT_SIZE")
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some(iced::Size::new(w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or(iced::Size::new(1280.0, 820.0));
    let pixels = headless::render(&app, size);
    headless::write_png(std::path::Path::new(&out), &pixels);
    println!("{}", std::path::Path::new(&out).display());
}
