//! The core of Socratic SRL: subjects, areas and concepts, their markdown notes, levels,
//! scheduling, and the tutoring sessions that use them. Everything here is testable without Tauri.
//!
//! State is split between two places, and every piece of information lives in exactly
//! one of them (design.md §3):
//! - the **database** holds what the app computes on: structure, levels, schedule, logs;
//! - the **notes folder** holds prose in markdown, which Claude and the learner read and edit.

pub mod db;
pub mod error;
pub mod level;
pub mod library;
pub mod notes;
pub mod schedule;
pub mod sidecar;
mod time;
pub mod tutor;

pub use error::{Error, Result};
pub use level::Level;
pub use library::{
    Area, AreaMap, Concept, LevelChange, Library, Prerequisite, Subject, SubjectMap,
};
pub use notes::NotesDir;
pub use schedule::Rating;
