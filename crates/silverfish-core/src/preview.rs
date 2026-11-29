//! A picture of the image, for a frontend to show beside its metadata.
//!
//! Nothing else in silverfish decodes pixels: metadata is read and written
//! without them. A preview is decoded from untrusted bytes, so the decoder
//! is bounded twice: its dimensions and memory are capped before it starts,
//! and it runs on a thread of its own with a deadline. A thread cannot be
//! stopped from outside, so one that overruns is left behind, still
//! working, and the caller gets an error and carries on (katydid does the
//! same): the price of a window that never hangs on a damaged file.

use std::io::Cursor;
use std::time::Duration;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

use crate::error::{Error, Result};

/// The longest side of a preview, in pixels. The window shows it smaller;
/// the file is never changed by it.
pub const SIDE: u32 = 640;

/// How long decoding may take before it is abandoned.
pub const DEADLINE: Duration = Duration::from_secs(10);

/// The largest image decoded: past this many pixels a side, or this much
/// memory, it is refused before decoding.
const MAX_SIDE: u32 = 40_000;
const MAX_ALLOC: u64 = 1 << 30;

/// A preview: straight RGBA8 pixels at most [`SIDE`] a side, turned as the
/// file's orientation says, and the image's own size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// The preview's width.
    pub width: u32,
    /// The preview's height.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// The image's width and height as it is shown (after orientation).
    pub size: (u32, u32),
}

/// A preview of the image in `bytes`, given `deadline` (`None` waits as long
/// as it takes).
pub fn picture(bytes: &[u8], deadline: Option<Duration>) -> Result<Picture> {
    let Some(deadline) = deadline else {
        return decode(bytes);
    };
    let owned = bytes.to_vec();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("silverfish-preview".into())
        .spawn(move || {
            let _ = tx.send(decode(&owned));
        })
        .map_err(|e| Error::Malformed(format!("the preview could not start: {e}")))?;
    match rx.recv_timeout(deadline) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(Error::Malformed(format!(
            "the image took longer than {} seconds to decode and was abandoned; it may be damaged",
            deadline.as_secs()
        ))),
        // The decoder panicked: its bug, on someone else's bytes, and no
        // reason to take the program down.
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            Err(Error::Malformed("the image decoder failed".into()))
        }
    }
}

fn decode(bytes: &[u8]) -> Result<Picture> {
    let bad = |e: image::ImageError| Error::Malformed(format!("the image does not decode: {e}"));
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| Error::Malformed(format!("the image does not decode: {e}")))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(bad)?;
    let orientation = decoder.orientation().map_err(bad)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(bad)?;
    image.apply_orientation(orientation);
    let size = (image.width(), image.height());
    let small = if size.0 > SIDE || size.1 > SIDE {
        image.thumbnail(SIDE, SIDE)
    } else {
        image
    };
    let rgba = small.to_rgba8();
    Ok(Picture {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
        size,
    })
}
