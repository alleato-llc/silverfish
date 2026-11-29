//! silverfish: read, and as the build order goes on edit, the metadata in
//! JPEG, PNG, WebP and TIFF files.
//!
//! The engine is [`read`]: bytes in, a [`MetadataDoc`] out, listing the
//! file's container and the EXIF it carries, IFD by IFD, each value typed
//! and remembering where it came from. [`write_unchanged`] is the first half
//! of saving: the file rebuilt from what was parsed, which must be the file.
//!
//! Above the engine, [`files`] is the layer every frontend calls, reading
//! through [`storage::Source`] so it runs against [`storage::Memory`] in
//! tests, and [`report`] holds the sentences every frontend shows.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod container;
pub mod doc;
pub mod error;
mod exif;
pub mod files;
pub mod format;
pub mod report;
pub mod storage;
pub mod tags;
pub mod tiff;
pub mod value;

pub use container::ContainerItem;
pub use doc::{Entry, MetadataDoc, Section};
pub use error::{Error, Result};
pub use format::Format;
pub use tiff::IfdKind;
pub use value::Value;

/// Read the metadata document of a file's bytes.
///
/// The bytes are untrusted: anything they claim is checked against what is
/// actually there. A container that does not hold together is an error; an
/// EXIF block that is partly broken is read as far as it can be, with the
/// rest listed in [`MetadataDoc::problems`]. Nothing here panics.
pub fn read(bytes: &[u8]) -> Result<MetadataDoc> {
    let format = Format::sniff(bytes)
        .ok_or_else(|| Error::Unsupported("not a JPEG, PNG, WebP or TIFF file".to_string()))?;
    let parsed = container::parse(format, bytes)?;
    let (sections, mut problems) = match &parsed.exif {
        Some(block) => exif::sections(format, block),
        None => (Vec::new(), Vec::new()),
    };
    let unaccounted = container::unaccounted(format, bytes.len() as u64, &parsed.items);
    if unaccounted > 0 {
        problems.push(format!(
            "{unaccounted} bytes lie outside every segment or chunk; silverfish will not rewrite this file, since they would be lost"
        ));
    }
    Ok(MetadataDoc {
        format,
        file_bytes: bytes.len() as u64,
        container: parsed.items,
        sections,
        problems,
    })
}

/// The file rebuilt from its parsed container with no edits: how saving
/// starts, and what the no-op round trip checks.
///
/// The result is compared with the input, and returned only if it is the
/// same, byte for byte. The container parser skips bytes it cannot place
/// (in a damaged JPEG that can be a whole scan of image data); rebuilding
/// from what it kept would drop them silently, so such a file is refused.
pub fn write_unchanged(bytes: &[u8]) -> Result<Vec<u8>> {
    let format = Format::sniff(bytes)
        .ok_or_else(|| Error::Unsupported("not a JPEG, PNG, WebP or TIFF file".to_string()))?;
    let rebuilt = container::reassemble(format, bytes)?;
    if rebuilt != bytes {
        return Err(Error::Malformed(format!(
            "{format}: rebuilding the file would change it ({} bytes in, {} out), so it is not rewritten",
            bytes.len(),
            rebuilt.len()
        )));
    }
    Ok(rebuilt)
}
