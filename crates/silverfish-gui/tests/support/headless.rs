//! Rendering the window headless: iced's simulator with its software
//! renderer (tiny-skia), no window, no GPU, no screen-recording permission.
//! Shared by the golden test and the review capture (`examples/shot.rs`).

use iced::Size;
use silverfish_gui::{view, App, Dialogs};

/// A Dialogs that never opens anything: a render needs none.
pub struct NoDialogs;

impl Dialogs for NoDialogs {
    fn open(&self) -> Vec<std::path::PathBuf> {
        Vec::new()
    }
}

#[allow(unused_imports)]
pub use rime::testing::{write_png, Image};

/// The window as `app` draws it at `size` logical pixels.
pub fn render(app: &App, size: Size) -> Image {
    let theme = app.palette().surface_theme("silverfish");
    rime::testing::render(view::view(app), &theme, size)
}

/// Run `effects` the way the host does, on this thread, feeding the results
/// back: decodes are decoded, and what they answer is stepped in.
pub fn settle(app: &mut App, effects: Vec<silverfish_gui::Effect>) {
    let mut queue: std::collections::VecDeque<_> = effects.into();
    while let Some(effect) = queue.pop_front() {
        if let silverfish_gui::Effect::Decode(path) = effect {
            let result =
                silverfish_core::files::picture_with(&silverfish_core::storage::Disk, &path)
                    .map_err(|e| e.to_string());
            queue.extend(app.step(silverfish_gui::Message::Decoded(path, result)));
        }
    }
}
