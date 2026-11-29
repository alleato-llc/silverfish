//! `silverfish-gui`: the adapter between [`silverfish_gui::App`] and iced.
//!
//! Everything interesting is in the library. This file supplies what needs a
//! real machine: the native Open dialog, the clipboard, the system's
//! appearance, files dropped on the window, and the event loop.

use std::path::PathBuf;

use iced::{Subscription, Task, Theme};
use silverfish_gui::{view, App, Dialogs, Effect, Message};

struct NativeDialogs;

impl Dialogs for NativeDialogs {
    fn open(&self) -> Vec<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Open images")
            .add_filter("Images", &["jpg", "jpeg", "png", "webp", "tif", "tiff"])
            .pick_files()
            .unwrap_or_default()
    }
}

fn appearance(mode: iced::theme::Mode) -> Message {
    Message::SystemAppearance(mode == iced::theme::Mode::Dark)
}

fn boot() -> (App, Task<Message>) {
    // Files named on the command line open at launch.
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let app = App::new(
        Box::new(NativeDialogs),
        silverfish_core::settings::default_path(),
        paths,
    );
    let decodes = app.decodes();
    (
        app,
        Task::batch(
            std::iter::once(iced::system::theme().map(appearance))
                .chain(decodes.into_iter().map(run)),
        ),
    )
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    Task::batch(app.step(message).into_iter().map(run))
}

fn run(effect: Effect) -> Task<Message> {
    match effect {
        Effect::Copy(text) => iced::clipboard::write(text),
        Effect::Decode(path) => Task::perform(decode(path), |m| m),
    }
}

/// Decode a preview on a thread of its own, so the window never waits on
/// a decoder (which has its own deadline in the core).
async fn decode(path: PathBuf) -> Message {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    let for_thread = path.clone();
    std::thread::spawn(move || {
        let result =
            silverfish_core::files::picture_with(&silverfish_core::storage::Disk, &for_thread)
                .map_err(|e| e.to_string());
        let _ = tx.send(result);
    });
    let result = rx
        .await
        .unwrap_or_else(|_| Err("the preview stopped unexpectedly".into()));
    Message::Decoded(path, result)
}

fn theme(app: &App) -> Theme {
    app.palette().surface_theme("silverfish")
}

fn subscription(_app: &App) -> Subscription<Message> {
    Subscription::batch([
        iced::system::theme_changes().map(appearance),
        iced::event::listen_with(|event, _status, _window| match event {
            iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                Some(Message::Dropped(path))
            }
            _ => None,
        }),
    ])
}

fn main() -> iced::Result {
    iced::application(boot, update, view::view)
        .title("silverfish")
        .theme(theme)
        .subscription(subscription)
        // rime's icon glyphs render as boxes without their font.
        .font(rime::icons::FONT_BYTES)
        .window_size(iced::Size::new(1280.0, 820.0))
        .run()
}
