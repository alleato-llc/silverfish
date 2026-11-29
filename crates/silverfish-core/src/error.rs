//! What can go wrong, in words a person can act on.

/// The one error type of the engine and the services above it. Frontends
/// show its message; they do not invent their own.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The bytes are not a format silverfish reads.
    #[error("unsupported: {0}")]
    Unsupported(String),

    /// The file says it is a format silverfish reads, but does not hold
    /// together as one.
    #[error("malformed file: {0}")]
    Malformed(String),

    /// An edit that cannot be made as asked, in words that say why.
    #[error("{0}")]
    InvalidEdit(String),

    /// A file already exists where one would be written, and replacing it
    /// was not asked for.
    #[error("{} already exists (not overwriting)", .0.display())]
    Exists(std::path::PathBuf),

    /// The edited file did not pass the check that only the requested
    /// changes were made, so nothing was written. This is a bug in
    /// silverfish, never in the file.
    #[error("not saved: the edited file failed verification ({0}); this is a silverfish bug, please report it")]
    Verification(String),

    /// Reading or writing a file failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A `Result` with [`Error`].
pub type Result<T> = std::result::Result<T, Error>;
