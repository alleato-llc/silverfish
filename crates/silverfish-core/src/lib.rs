//! silverfish: read, and as the build order goes on edit, the metadata in
//! JPEG, PNG, WebP and TIFF files.
//!
//! The engine is [`read`]: bytes in, a [`MetadataDoc`] out. Above it,
//! [`files`] is the layer every frontend calls, reading through
//! [`storage::Source`] so it runs against [`storage::Memory`] in tests, and
//! [`report`] holds the sentences every frontend shows.
//!
//! So far a document lists the file's container: its segments or chunks, and
//! what each one carries. The metadata itself (EXIF, IPTC, XMP) arrives with
//! the IFD model; see `PLAN.md`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod container;
pub mod doc;
pub mod error;
pub mod files;
pub mod format;
pub mod report;
pub mod storage;

pub use container::ContainerItem;
pub use doc::MetadataDoc;
pub use error::{Error, Result};
pub use format::Format;

/// Read the metadata document of a file's bytes.
///
/// The bytes are untrusted: anything they claim is checked against what is
/// actually there, and a file that does not hold together is an error, never
/// a panic.
pub fn read(bytes: &[u8]) -> Result<MetadataDoc> {
    let format = Format::sniff(bytes)
        .ok_or_else(|| Error::Unsupported("not a JPEG, PNG, WebP or TIFF file".to_string()))?;
    Ok(MetadataDoc {
        format,
        file_bytes: bytes.len() as u64,
        container: container::items(format, bytes)?,
    })
}
