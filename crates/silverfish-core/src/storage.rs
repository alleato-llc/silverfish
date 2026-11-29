//! Where bytes come from and go to.
//!
//! The services in [`files`](crate::files) never touch the filesystem
//! themselves: they read through a [`Source`] and write through a [`Sink`],
//! and frontends hand them [`Disk`]. That boundary is what lets the services
//! run against [`Memory`] in tests, and it keeps the one real implementation
//! in one place.
//!
//! [`Disk`] writes atomically, as katydid does: the bytes go to a new file
//! beside the destination under a random name (opened with `O_CREAT |
//! O_EXCL`, so nothing planted there is written through), are flushed, take
//! the destination's permissions, and are renamed over it. A crash leaves
//! the old file or the new one, never half of one.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Somewhere to read whole files from.
pub trait Source {
    /// The contents of `path`.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
}

/// Somewhere to write whole files to.
pub trait Sink {
    /// Whether something exists at `path`.
    fn exists(&self, path: &Path) -> bool;
    /// Whether `a` and `b` are the same file, so writing one replaces the
    /// other.
    fn same(&self, a: &Path, b: &Path) -> bool;
    /// Put `bytes` at `path`, replacing what is there, atomically. A
    /// replaced file's permissions are kept.
    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Keep the file at `original` as `backup` too, without copying it when
    /// the filesystem can link it. Fails if `backup` exists: a backup is
    /// never overwritten.
    fn keep_backup(&self, original: &Path, backup: &Path) -> io::Result<()>;
    /// Move `from` to `to`, replacing `to`, atomically.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
}

/// The real filesystem.
#[derive(Clone, Copy, Debug, Default)]
pub struct Disk;

impl Source for Disk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }
}

impl Sink for Disk {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn same(&self, a: &Path, b: &Path) -> bool {
        // What the paths resolve to, so `./a.jpg` and a link to it match;
        // the paths as written when one does not exist yet.
        match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        }
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path.file_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the destination has no file name",
            )
        })?;
        let (temp, mut file) = create_temporary(dir, name)?;
        let result = (|| {
            file.write_all(bytes)?;
            // On the device before it takes the destination's name.
            file.sync_all()?;
            if let Ok(meta) = fs::metadata(path) {
                fs::set_permissions(&temp, meta.permissions())?;
            }
            drop(file);
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn keep_backup(&self, original: &Path, backup: &Path) -> io::Result<()> {
        // A link costs nothing and fails if the backup exists. Where links
        // are not supported, a copy, created new for the same reason.
        match fs::hard_link(original, backup) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            Err(_) => {
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(backup)?;
                let copied = (|| {
                    out.write_all(&fs::read(original)?)?;
                    out.sync_all()?;
                    fs::set_permissions(backup, fs::metadata(original)?.permissions())
                })();
                if copied.is_err() {
                    let _ = fs::remove_file(backup);
                }
                copied
            }
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

/// The images in `dir`, by their extension (JPEG, PNG, WebP, TIFF), in
/// name order: what a frontend offers when it is given a folder.
pub fn images_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .filter(|p| {
            p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "webp" | "tif" | "tiff"
                )
            })
        })
        .collect();
    out.sort();
    Ok(out)
}

/// A new hidden file in `dir` under a random name, failing rather than
/// opening anything already there (a symbolic link included).
fn create_temporary(dir: &Path, name: &std::ffi::OsStr) -> io::Result<(PathBuf, fs::File)> {
    use rand::RngCore;
    let mut last = None;
    for _ in 0..4 {
        let mut nonce = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let mut temp_name = std::ffi::OsString::from(".");
        temp_name.push(name);
        temp_name.push(".");
        temp_name.push(nonce.iter().map(|b| format!("{b:02x}")).collect::<String>());
        temp_name.push(".tmp");
        let temp = dir.join(temp_name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => return Ok((temp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.expect("the loop ran"))
}

/// An in-memory store, for tests and for callers that hold the bytes already.
#[derive(Debug, Default)]
pub struct Memory {
    files: Mutex<BTreeMap<PathBuf, Vec<u8>>>,
    failing: Mutex<BTreeSet<PathBuf>>,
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

    /// The contents of `path`, if present.
    pub fn get(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        self.files
            .lock()
            .expect("store lock")
            .get(path.as_ref())
            .cloned()
    }

    /// Every path in the store, in order.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.files
            .lock()
            .expect("store lock")
            .keys()
            .cloned()
            .collect()
    }

    /// Make every later write to `path` fail, as a full disk would.
    pub fn fail_writes_to(&self, path: impl Into<PathBuf>) {
        self.failing.lock().expect("store lock").insert(path.into());
    }

    fn refuse(&self, path: &Path) -> io::Result<()> {
        if self.failing.lock().expect("store lock").contains(path) {
            return Err(io::Error::other("the store refused the write"));
        }
        Ok(())
    }
}

impl Source for Memory {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.get(path)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))
    }
}

impl Sink for Memory {
    fn exists(&self, path: &Path) -> bool {
        self.files.lock().expect("store lock").contains_key(path)
    }

    fn same(&self, a: &Path, b: &Path) -> bool {
        a == b
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.refuse(path)?;
        self.insert(path, bytes);
        Ok(())
    }

    fn keep_backup(&self, original: &Path, backup: &Path) -> io::Result<()> {
        self.refuse(backup)?;
        if self.exists(backup) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the backup exists",
            ));
        }
        let bytes = self.read(original)?;
        self.insert(backup, bytes);
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.refuse(to)?;
        let mut files = self.files.lock().expect("store lock");
        let bytes = files
            .remove(from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such file"))?;
        files.insert(to.to_path_buf(), bytes);
        Ok(())
    }
}
