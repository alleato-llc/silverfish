//! Rendering the window headless: iced's simulator with its software
//! renderer (tiny-skia), no window, no GPU, no screen-recording permission.
//! Shared by the golden test and the review capture (`examples/shot.rs`).

use std::path::Path;

use iced::Size;
use iced_test::Simulator;
use silverfish_gui::{view, App, Dialogs};

/// A Dialogs that never opens anything: a render needs none.
pub struct NoDialogs;

impl Dialogs for NoDialogs {
    fn open(&self) -> Vec<std::path::PathBuf> {
        Vec::new()
    }
}

/// The window's pixels (RGBA), and their width and height, as `app` draws
/// at `size` logical pixels.
pub fn render(app: &App, size: Size) -> (Vec<u8>, u32, u32) {
    let settings = iced::Settings {
        fonts: vec![rime::icons::FONT_BYTES.into()],
        ..iced::Settings::default()
    };
    let theme = app.palette().surface_theme("silverfish");
    // The software renderer, always: iced would take the GPU when it can,
    // and a render that depends on a graphics driver is not reproducible.
    std::env::set_var("ICED_TEST_BACKEND", "tiny-skia");
    let mut ui = Simulator::with_size(settings, size, view::view(app));
    let snapshot = ui.snapshot(&theme).expect("the window renders");
    // A snapshot only offers "compare with a file, writing it if absent":
    // have it write a scratch PNG and read the pixels back from that.
    let scratch = std::env::temp_dir().join(format!(
        "silverfish-render-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let written = scratch.with_file_name(format!(
        "{}-tiny-skia.png",
        scratch.file_name().unwrap().to_string_lossy()
    ));
    let _ = std::fs::remove_file(&written);
    snapshot
        .matches_image(&scratch)
        .expect("the snapshot is written");
    assert!(
        written.exists(),
        "expected the software renderer (tiny-skia) to have written {}",
        written.display()
    );
    let pixels = read_png(&written);
    let _ = std::fs::remove_file(&written);
    pixels
}

static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A PNG's RGBA pixels, width and height.
pub fn read_png(path: &Path) -> (Vec<u8>, u32, u32) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    buf.truncate(info.buffer_size());
    (buf, info.width, info.height)
}

/// Write RGBA pixels as a PNG.
pub fn write_png(path: &Path, (pixels, width, height): &(Vec<u8>, u32, u32)) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), *width, *height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(pixels)
        .unwrap();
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
