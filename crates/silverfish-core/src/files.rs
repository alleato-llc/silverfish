//! The engine at file level: the services every frontend calls.
//!
//! A frontend turns its input into a call here and shows what comes back,
//! through [`report`](crate::report). Nothing above this layer decides what
//! is valid or how a file is read or written, and nothing below it knows a
//! filesystem exists.

use std::path::Path;

use crate::doc::MetadataDoc;
use crate::error::{Error, Result};
use crate::storage::{Disk, Source};

/// Read `path` from the filesystem and return its metadata document.
pub fn show_file(path: &Path) -> Result<MetadataDoc> {
    show_with(&Disk, path)
}

/// Read `path` through `source` and return its metadata document.
pub fn show_with(source: &dyn Source, path: &Path) -> Result<MetadataDoc> {
    let bytes = source.read(path).map_err(|e| with_path(e, path))?;
    crate::read(&bytes).map_err(|e| match e {
        // Say which file, since a command may be given several.
        Error::Unsupported(why) => Error::Unsupported(format!("{}: {why}", path.display())),
        Error::Malformed(why) => Error::Malformed(format!("{}: {why}", path.display())),
        other => other,
    })
}

fn with_path(e: std::io::Error, path: &Path) -> Error {
    Error::Io(std::io::Error::new(
        e.kind(),
        format!("{}: {e}", path.display()),
    ))
}
