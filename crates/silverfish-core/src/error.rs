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

    /// Reading or writing a file failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A `Result` with [`Error`].
pub type Result<T> = std::result::Result<T, Error>;
