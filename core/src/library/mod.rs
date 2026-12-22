//! The learner's library: subjects, areas and concepts with their notes, prerequisites,
//! levels and schedule, and the sessions that change them.
//!
//! Every change that touches both the notes folder and the database makes the notes
//! change first, then the database change in one transaction. If the database refuses,
//! the notes change is undone, so a row never points at a missing note and a note
//! never lacks its row.

mod history;
mod levels;
mod placement;
mod prerequisites;
mod reviews;
mod sessions;
mod settings;
mod structure;
mod today;

use std::io;
use std::path::Path;

use rusqlite::Connection;

use crate::db;
use crate::error::{Error, Result};
use crate::notes::NotesDir;

pub use history::SessionRecord;
pub use levels::LevelChange;
pub use placement::{AppliedStructure, ProposedArea, ProposedConcept, Structure};
pub use prerequisites::Prerequisite;
pub use reviews::{Rated, Review};
pub use sessions::{Message, NoteEdit, Role, Session, SessionKind};
pub use settings::{DEFAULT_MODEL, Effort, MODELS, Settings, model_label};
pub use structure::{Area, AreaMap, Concept, Subject, SubjectMap};
pub use today::{
    ConceptLevel, DueConcept, DueDay, SubjectChecks, SubjectProgress, Suggestion, SuggestionReason,
    Today, WEEK,
};

pub struct Library {
    conn: Connection,
    notes: NotesDir,
}

impl Library {
    /// Opens the database at `db_path` and the notes folder at `notes_root`, creating
    /// either if needed.
    pub fn open(db_path: &Path, notes_root: &Path) -> Result<Library> {
        Ok(Library {
            conn: db::open(db_path)?,
            notes: NotesDir::open(notes_root)?,
        })
    }

    pub fn notes(&self) -> &NotesDir {
        &self.notes
    }
}

/// Runs `work`, the database half of a change whose notes half is already made. If it
/// fails, runs `undo` to take the notes half back. `work` must end with its commit:
/// nothing that can fail may come after, or a committed change would lose its notes.
fn with_undo<T>(
    work: impl FnOnce() -> Result<T>,
    undo: impl FnOnce() -> io::Result<()>,
) -> Result<T> {
    work().map_err(|error| match undo() {
        Ok(()) => error,
        Err(undo) => Error::OutOfStep {
            error: Box::new(error),
            undo,
        },
    })
}

/// A name as stored: trimmed, and not empty.
fn clean_name(name: &str, kind: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid(format!("a {kind} needs a name")));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub(crate) fn library() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let library =
            Library::open(&dir.path().join("test.sqlite"), &dir.path().join("notes")).unwrap();
        (dir, library)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_runs_only_when_the_work_fails() {
        let mut undone = false;
        let result = with_undo(
            || Ok(1),
            || {
                undone = true;
                Ok(())
            },
        );
        assert_eq!(result.unwrap(), 1);
        assert!(!undone);

        let result: Result<()> = with_undo(
            || Err(Error::Invalid("refused".into())),
            || {
                undone = true;
                Ok(())
            },
        );
        assert!(matches!(result, Err(Error::Invalid(_))));
        assert!(undone);
    }

    #[test]
    fn a_failed_undo_is_reported_with_the_original_error() {
        let result: Result<()> = with_undo(
            || Err(Error::Invalid("refused".into())),
            || Err(io::Error::other("disk gone")),
        );
        match result {
            Err(Error::OutOfStep { error, undo }) => {
                assert!(matches!(*error, Error::Invalid(_)));
                assert_eq!(undo.to_string(), "disk gone");
            }
            other => panic!("expected OutOfStep, got {other:?}"),
        }
    }
}
