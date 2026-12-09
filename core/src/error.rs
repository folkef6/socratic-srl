use std::io;
use std::path::{Path, PathBuf};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] rusqlite::Error),

    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },

    #[error("{kind} {id} not found")]
    NotFound { kind: &'static str, id: i64 },

    #[error("note not found: {0}")]
    NoteNotFound(String),

    /// Input the app refuses, with a message meant for the learner (or for Claude).
    #[error("{0}")]
    Invalid(String),

    /// The sidecar process couldn't be started or reached.
    #[error("sidecar: {0}")]
    Sidecar(String),

    /// A database change failed after its notes folder change was made, and putting
    /// the notes folder back failed too. The two may now disagree.
    #[error("{error}, and undoing the change in the notes folder failed too: {undo}")]
    OutOfStep { error: Box<Error>, undo: io::Error },
}

impl Error {
    pub(crate) fn io(path: &Path, source: io::Error) -> Error {
        Error::Io {
            path: path.to_owned(),
            source,
        }
    }
}
