//! The silverfish window: open images, see their EXIF, IPTC and XMP, edit
//! them, and save with a `.bak` of the original.
//!
//! Built on iced through `rime`. The split that matters is in [`app`]:
//! [`App::step`](app::App::step) is the whole behaviour as a pure state
//! transition that returns the work to do ([`Effect`](app::Effect)), so the
//! tests run whole sessions with no window and no file dialog. `main.rs` is
//! the adapter to iced. Everything is checked headless, through iced's
//! simulator and its software renderer, and the window draws everything
//! itself (no native chrome), so a headless render is what a user sees.

#![forbid(unsafe_code)]

pub mod app;
pub mod view;

pub use app::{App, Appearance, Confirm, Dialogs, Effect, Group, Message, Modal, Row, Shown, Tone};
