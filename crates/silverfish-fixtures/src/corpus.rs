//! The real-world corpus: photos from real cameras and phones, kept outside
//! this repository and reached through two layers.
//!
//! - [`BlobStore`] is a generic client: bytes by key, and nothing else. It
//!   knows nothing about corpora, images or manifests, so the same store can
//!   serve anything that keeps files somewhere. [`LocalBlobStore`] reads
//!   under a directory; an S3 store will implement the same trait.
//! - [`CorpusLoader`] composes a store. It reads the corpus's
//!   `manifest.tsv` through it, lists the entries, and checks every file
//!   against the SHA-256 the manifest records, so a stale or altered copy
//!   fails loudly instead of quietly testing something else.
//!
//! Tests reach the corpus with [`CorpusLoader::from_env`], which returns
//! `None` when there is none (CI never has one) so they can skip with a note.

use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

/// A generic client for files kept somewhere: bytes by key.
///
/// A key is a `/`-separated relative path (`files/rose.jpg`). Stores refuse
/// keys that are absolute or climb out with `..`.
pub trait BlobStore {
    /// The bytes stored under `key`.
    fn get(&self, key: &str) -> io::Result<Vec<u8>>;
    /// Where the store reads from, for messages (`/path/to/dir`,
    /// `s3://bucket/prefix`).
    fn location(&self) -> String;
}

/// A [`BlobStore`] over a local directory.
#[derive(Clone, Debug)]
pub struct LocalBlobStore {
    root: PathBuf,
}

impl LocalBlobStore {
    /// A store reading under `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        LocalBlobStore { root: root.into() }
    }
}

impl BlobStore for LocalBlobStore {
    fn get(&self, key: &str) -> io::Result<Vec<u8>> {
        let relative = Path::new(key);
        let safe = !key.is_empty()
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        if !safe {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{key:?} is not a relative key"),
            ));
        }
        std::fs::read(self.root.join(relative))
    }

    fn location(&self) -> String {
        self.root.display().to_string()
    }
}

/// One file of the corpus, as its manifest describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusEntry {
    /// Its key in the store (`files/2020-06-06-pink-rose.jpg`).
    pub key: String,
    /// Its SHA-256, lowercase hex.
    pub sha256: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Why it is in the corpus: `canon`, `other-brands`, `phone`, `edited`,
    /// `webp`, `derived`, `broken`, `katydid`.
    pub group: String,
    /// The camera or phone that made it, as its EXIF says.
    pub camera: String,
    /// Its licence (`CC BY-SA 4.0`, `CC0`, `Public domain`).
    pub license: String,
    /// Who made it, for attribution.
    pub author: String,
    /// Where it came from: a source page, or how it was made.
    pub source: String,
}

/// Why the corpus could not be read.
#[derive(Debug)]
pub enum CorpusError {
    /// The store could not give a file (or the manifest).
    Io {
        /// The key asked for.
        key: String,
        /// What went wrong.
        error: io::Error,
    },
    /// The manifest has a line that is not a valid entry.
    Manifest {
        /// Its line number, from 1.
        line: usize,
        /// What is wrong with it.
        why: String,
    },
    /// A file does not match its manifest entry: it is not the file the
    /// manifest describes.
    Mismatch {
        /// Its key.
        key: String,
        /// What differs.
        why: String,
    },
    /// `SILVERFISH_CORPUS` names a kind of store that does not exist yet.
    Unsupported(String),
}

impl fmt::Display for CorpusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CorpusError::Io { key, error } => write!(f, "{key}: {error}"),
            CorpusError::Manifest { line, why } => {
                write!(f, "{MANIFEST} line {line}: {why}")
            }
            CorpusError::Mismatch { key, why } => write!(f, "{key}: {why}"),
            CorpusError::Unsupported(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for CorpusError {}

/// The manifest's key in the store.
pub const MANIFEST: &str = "manifest.tsv";

/// The manifest's columns, in order. The first line of the file must be
/// exactly these, tab-separated; lines starting with `#` are comments.
pub const COLUMNS: [&str; 8] = [
    "key", "sha256", "bytes", "group", "camera", "license", "author", "source",
];

/// The variable that says where the corpus is: a directory, or later an
/// `s3://bucket/prefix`.
pub const CORPUS_ENV: &str = "SILVERFISH_CORPUS";

/// The corpus, read through any [`BlobStore`].
pub struct CorpusLoader {
    store: Box<dyn BlobStore>,
    entries: Vec<CorpusEntry>,
}

impl CorpusLoader {
    /// Read the corpus in `store`: its manifest now, its files on demand.
    pub fn new(store: Box<dyn BlobStore>) -> Result<Self, CorpusError> {
        let text = store.get(MANIFEST).map_err(|error| CorpusError::Io {
            key: MANIFEST.into(),
            error,
        })?;
        let text = String::from_utf8(text).map_err(|_| CorpusError::Manifest {
            line: 0,
            why: "not UTF-8".into(),
        })?;
        Ok(CorpusLoader {
            entries: parse_manifest(&text)?,
            store,
        })
    }

    /// The corpus `SILVERFISH_CORPUS` points at (by default the sibling
    /// checkout `../silverfish-corpus`), or `None` when there is none there.
    /// A corpus that is there but cannot be read is an error, not a skip.
    pub fn from_env() -> Option<Result<Self, CorpusError>> {
        let setting = std::env::var(CORPUS_ENV).ok();
        if let Some(url) = setting.as_deref().filter(|s| s.contains("://")) {
            return Some(Err(CorpusError::Unsupported(format!(
                "{CORPUS_ENV}={url}: only a local directory is supported so far"
            ))));
        }
        let root = setting.map(PathBuf::from).unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../silverfish-corpus")
        });
        if !root.join(MANIFEST).is_file() {
            return None;
        }
        Some(CorpusLoader::new(Box::new(LocalBlobStore::new(root))))
    }

    /// Every file the manifest lists, in its order.
    pub fn entries(&self) -> &[CorpusEntry] {
        &self.entries
    }

    /// The files in `group`.
    pub fn group<'a>(&'a self, group: &'a str) -> impl Iterator<Item = &'a CorpusEntry> + 'a {
        self.entries.iter().filter(move |e| e.group == group)
    }

    /// Where the corpus is read from.
    pub fn location(&self) -> String {
        self.store.location()
    }

    /// The bytes of `entry`, checked against its size and SHA-256.
    pub fn load(&self, entry: &CorpusEntry) -> Result<Vec<u8>, CorpusError> {
        let bytes = self
            .store
            .get(&entry.key)
            .map_err(|error| CorpusError::Io {
                key: entry.key.clone(),
                error,
            })?;
        if bytes.len() as u64 != entry.bytes {
            return Err(CorpusError::Mismatch {
                key: entry.key.clone(),
                why: format!(
                    "{} bytes, but the manifest says {}",
                    bytes.len(),
                    entry.bytes
                ),
            });
        }
        let actual = sha256_hex(&bytes);
        if actual != entry.sha256 {
            return Err(CorpusError::Mismatch {
                key: entry.key.clone(),
                why: format!("SHA-256 {actual}, but the manifest says {}", entry.sha256),
            });
        }
        Ok(bytes)
    }
}

/// The SHA-256 of `bytes`, lowercase hex: the form the manifest records.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn parse_manifest(text: &str) -> Result<Vec<CorpusEntry>, CorpusError> {
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l))
        .filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'));
    let bad = |line: usize, why: String| CorpusError::Manifest { line, why };
    match lines.next() {
        Some((_, header)) if header.split('\t').eq(COLUMNS) => {}
        Some((line, _)) => {
            return Err(bad(
                line,
                format!("the header must be: {}", COLUMNS.join(" / ")),
            ))
        }
        None => return Err(bad(1, "empty".into())),
    }
    lines
        .map(|(line, l)| {
            let cells: Vec<&str> = l.split('\t').collect();
            let [key, sha256, bytes, group, camera, license, author, source] = cells[..] else {
                return Err(bad(
                    line,
                    format!("{} columns, not {}", cells.len(), COLUMNS.len()),
                ));
            };
            if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad(line, format!("{sha256:?} is not a SHA-256")));
            }
            let bytes = bytes
                .parse()
                .map_err(|_| bad(line, format!("{bytes:?} is not a size")))?;
            Ok(CorpusEntry {
                key: key.into(),
                sha256: sha256.to_ascii_lowercase(),
                bytes,
                group: group.into(),
                camera: camera.into(),
                license: license.into(),
                author: author.into(),
                source: source.into(),
            })
        })
        .collect()
}
