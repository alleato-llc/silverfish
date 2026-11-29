//! Where bytes come from.
//!
//! The services in [`files`](crate::files) never touch the filesystem
//! themselves: they read through a [`Source`], and frontends hand them
//! [`Disk`]. That boundary is what lets the services run against [`Memory`]
//! in tests. The writing half, `Sink`, arrives with saving (step 3 of
//! `PLAN.md`), with katydid's atomic writes.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Somewhere to read whole files from.
pub trait Source {
    /// The contents of `path`.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
}

/// The real filesystem.
#[derive(Clone, Copy, Debug, Default)]
pub struct Disk;

impl Source for Disk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
}

/// An in-memory store, for tests and for callers that hold the bytes already.
#[derive(Debug, Default)]
pub struct Memory {
    files: Mutex<BTreeMap<PathBuf, Vec<u8>>>,
}

impl Memory {
    /// An empty store.
    pub fn new() -> Self {
        Memory::default()
    }

    /// Add or replace a file.
    pub fn insert(&self, path: impl Into<PathBuf>, bytes: impl Into<Vec<u8>>) {
        self.files
            .lock()
            .expect("store lock")
            .insert(path.into(), bytes.into());
    }
}

impl Source for Memory {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .lock()
            .expect("store lock")
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))
    }
}
