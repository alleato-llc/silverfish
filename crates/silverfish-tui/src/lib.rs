//! The silverfish terminal UI: a file list, each file's sections and tags,
//! a detail and hex pane, edits that wait until saved, and restore.
//!
//! [`App`] is the whole interface as plain state: keys go in through
//! [`App::handle_key`], a frame comes out through [`ui::render`]. Nothing in
//! it touches the terminal, which is what lets the tests drive it end to end
//! against an in-memory backend. [`run`] is the thin loop that connects it to
//! a real terminal.

#![forbid(unsafe_code)]

pub mod app;
pub mod ui;

use std::io;
use std::path::PathBuf;

use ratatui::crossterm::event::{self, Event, KeyEventKind};

pub use app::{App, Modal, Pane, Row, Tone};

/// Take over the terminal and run the UI over `paths` (files, or folders
/// of images; the current folder when empty) until the user quits.
pub fn run(paths: &[PathBuf]) -> io::Result<()> {
    let files = app::expand(paths)?;
    let mut app = App::new(files, silverfish_core::settings::default_path());
    let mut terminal = ratatui::init();
    let result = loop {
        if let Err(e) = terminal.draw(|frame| ui::render(&app, frame)) {
            break Err(e);
        }
        match event::read() {
            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => app.handle_key(key),
            Ok(_) => {}
            Err(e) => break Err(e),
        }
        if app.should_quit() {
            break Ok(());
        }
    };
    ratatui::restore();
    result
}
