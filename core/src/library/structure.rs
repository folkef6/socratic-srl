//! Subjects, areas and concepts: creating, renaming, moving and deleting them, with
//! their notes (design.md §4, §5.1).

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::Serialize;

use super::sessions::SESSIONS_DIR;
use super::{Library, Prerequisite, clean_name, prerequisites, with_undo};
use crate::error::{Error, Result};
use crate::level::Level;
use crate::notes::{join, parent};
use crate::schedule::Memory;
use crate::time::now_ms;

/// The subject's own note, in the subject's folder.
const SUBJECT_NOTE: &str = "subject.md";
/// The area's own note, in the area's folder.
const AREA_NOTE: &str = "area.md";
/// Folder slugs an area can't take in its subject's folder. `sessions` holds the
/// session notes (design.md §5.1).
const RESERVED_AREA_SLUGS: &[&str] = &[SESSIONS_DIR];
/// File slugs a concept can't take in its area's folder: `area.md` is the area's note.
const RESERVED_CONCEPT_SLUGS: &[&str] = &["area"];

// New notes start with the sections of the convention the tutor follows (design.md
// §5.2). The app never parses them. A note must never start empty: Claude's Edit tool
// replaces existing text, so it can't write into an empty file.
const SUBJECT_NOTE_TEMPLATE: &str =
    "## Background\n\n## How you like to be taught\n\n## Recurring patterns\n";
const AREA_NOTE_TEMPLATE: &str = "## What it covers\n\n## How its concepts connect\n";
const CONCEPT_NOTE_TEMPLATE: &str =
    "## What you understand\n\n## Misconceptions\n\n## Open threads\n\n## What worked\n";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Subject {
    pub id: i64,
    pub name: String,
    pub goal: String,
    pub note_path: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Area {
    pub id: i64,
    pub subject_id: i64,
    pub name: String,
    pub target_level: Level,
    pub position: i64,
    pub note_path: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Concept {
    pub id: i64,
    pub area_id: i64,
    pub name: String,
    /// One or two sentences on what the concept covers. Shown on the map and given to
    /// Claude; the concept's note holds everything else.
    pub scope: String,
    pub level: Level,
    /// The concept's memory state, from its ratings. `None` until it is first rated.
    pub memory: Option<Memory>,
    /// The chance of passing a check on it when it was read, from 0 to 1. `None` while
    /// it isn't scheduled.
    pub recall: Option<f32>,
    /// When its ratings make the concept due for a check. `None` while it isn't scheduled.
    pub due_at: Option<i64>,
    /// When its next check is: `due_at`, or later if the learner put the check off
    /// ([`Library::put_off`]). `None` while it isn't scheduled.
    pub next_check_at: Option<i64>,
    pub position: i64,
    pub note_path: String,
    pub created_at: i64,
}

/// A subject with all its areas, concepts and prerequisites, in order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectMap {
    pub subject: Subject,
    pub areas: Vec<AreaMap>,
    pub prerequisites: Vec<Prerequisite>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AreaMap {
    #[serde(flatten)]
    pub area: Area,
    pub concepts: Vec<Concept>,
}

impl Library {
    pub fn subjects(&self) -> Result<Vec<Subject>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SUBJECT_COLUMNS} FROM subjects ORDER BY name"
        ))?;
        let subjects = stmt
            .query_map([], subject_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(subjects)
    }

    pub fn subject(&self, id: i64) -> Result<Subject> {
        get_subject(&self.conn, id)
    }

    pub fn area(&self, id: i64) -> Result<Area> {
        get_area(&self.conn, id)
    }

    pub fn concept(&self, id: i64) -> Result<Concept> {
        get_concept(&self.conn, id)
    }

    pub fn subject_map(&self, subject_id: i64) -> Result<SubjectMap> {
        let subject = get_subject(&self.conn, subject_id)?;

        let mut stmt = self.conn.prepare(&format!(
            "SELECT {AREA_COLUMNS} FROM areas WHERE subject_id = ?1 ORDER BY position"
        ))?;
        let areas: Vec<Area> = stmt
            .query_map([subject_id], area_from_row)?
            .collect::<Result<_, _>>()?;

        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CONCEPT_COLUMNS} FROM concepts WHERE area_id = ?1 ORDER BY position"
        ))?;
        let areas = areas
            .into_iter()
            .map(|area| {
                let concepts = stmt
                    .query_map([area.id], concept_from_row)?
                    .collect::<Result<_, _>>()?;
                Ok(AreaMap { area, concepts })
            })
            .collect::<Result<_>>()?;

        Ok(SubjectMap {
            subject,
            areas,
            prerequisites: prerequisites::in_subject(&self.conn, subject_id)?,
        })
    }

    /// Creates a subject with its folder and an empty subject note.
    pub fn create_subject(&mut self, name: &str, goal: &str) -> Result<Subject> {
        let name = clean_name(name, "subject")?;
        ensure_subject_name_free(&self.conn, &name, None)?;

        let dir = self.notes.create_dir_unique("", &name, &[])?;
        let note_path = join(&dir, SUBJECT_NOTE);
        let (conn, notes) = (&self.conn, &self.notes);
        let id = with_undo(
            || {
                notes.create_file(&note_path, SUBJECT_NOTE_TEMPLATE)?;
                conn.execute(
                    "INSERT INTO subjects (name, goal, note_path, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![name, goal.trim(), note_path, now_ms()],
                )?;
                Ok(conn.last_insert_rowid())
            },
            || notes.remove_new_dir(&dir),
        )?;
        self.subject(id)
    }

    /// Creates an area at the end of its subject, with its folder and an empty area note.
    pub fn create_area(
        &mut self,
        subject_id: i64,
        name: &str,
        target_level: Level,
    ) -> Result<Area> {
        let subject = get_subject(&self.conn, subject_id)?;
        let name = clean_name(name, "area")?;
        ensure_area_name_free(&self.conn, subject_id, &name, None)?;

        let dir =
            self.notes
                .create_dir_unique(parent(&subject.note_path), &name, RESERVED_AREA_SLUGS)?;
        let note_path = join(&dir, AREA_NOTE);
        let (conn, notes) = (&self.conn, &self.notes);
        let id = with_undo(
            || {
                notes.create_file(&note_path, AREA_NOTE_TEMPLATE)?;
                conn.execute(
                    "INSERT INTO areas (subject_id, name, target_level, position, note_path, created_at)
                     VALUES (?1, ?2, ?3,
                             (SELECT COALESCE(MAX(position) + 1, 0) FROM areas WHERE subject_id = ?1),
                             ?4, ?5)",
                    params![subject_id, name, target_level, note_path, now_ms()],
                )?;
                Ok(conn.last_insert_rowid())
            },
            || notes.remove_new_dir(&dir),
        )?;
        self.area(id)
    }

    /// Creates a concept at level 0 at the end of its area, with a note from the template.
    pub fn create_concept(&mut self, area_id: i64, name: &str, scope: &str) -> Result<Concept> {
        let area = get_area(&self.conn, area_id)?;
        let name = clean_name(name, "concept")?;
        ensure_concept_name_free(&self.conn, area.subject_id, &name, None)?;

        let note_path = self.notes.create_file_unique(
            parent(&area.note_path),
            &name,
            RESERVED_CONCEPT_SLUGS,
            CONCEPT_NOTE_TEMPLATE,
        )?;
        let (conn, notes) = (&self.conn, &self.notes);
        let id = with_undo(
            || {
                conn.execute(
                    "INSERT INTO concepts (area_id, name, scope, position, note_path, created_at)
                     VALUES (?1, ?2, ?3,
                             (SELECT COALESCE(MAX(position) + 1, 0) FROM concepts WHERE area_id = ?1),
                             ?4, ?5)",
                    params![area_id, name, scope.trim(), note_path, now_ms()],
                )?;
                Ok(conn.last_insert_rowid())
            },
            || notes.remove_file(&note_path),
        )?;
        self.concept(id)
    }

    /// Renames a subject, and its folder to match. Every note path inside moves along.
    pub fn rename_subject(&mut self, id: i64, name: &str) -> Result<Subject> {
        let subject = get_subject(&self.conn, id)?;
        let name = clean_name(name, "subject")?;
        if name == subject.name {
            return Ok(subject);
        }
        ensure_subject_name_free(&self.conn, &name, Some(id))?;

        let old_dir = parent(&subject.note_path).to_owned();
        let new_dir = self.notes.relocate_dir(&old_dir, "", &name, &[])?;
        let (conn, notes) = (&mut self.conn, &self.notes);
        with_undo(
            || {
                let tx = conn.transaction()?;
                tx.execute(
                    "UPDATE subjects SET name = ?1 WHERE id = ?2",
                    params![name, id],
                )?;
                rebase_note_paths(&tx, &old_dir, &new_dir)?;
                Ok(tx.commit()?)
            },
            || move_back(notes, &old_dir, &new_dir),
        )?;
        self.subject(id)
    }

    /// Renames an area, and its folder to match. Its concepts' note paths move along.
    pub fn rename_area(&mut self, id: i64, name: &str) -> Result<Area> {
        let area = get_area(&self.conn, id)?;
        let name = clean_name(name, "area")?;
        if name == area.name {
            return Ok(area);
        }
        ensure_area_name_free(&self.conn, area.subject_id, &name, Some(id))?;

        let old_dir = parent(&area.note_path).to_owned();
        let new_dir =
            self.notes
                .relocate_dir(&old_dir, parent(&old_dir), &name, RESERVED_AREA_SLUGS)?;
        let (conn, notes) = (&mut self.conn, &self.notes);
        with_undo(
            || {
                let tx = conn.transaction()?;
                tx.execute(
                    "UPDATE areas SET name = ?1 WHERE id = ?2",
                    params![name, id],
                )?;
                rebase_note_paths(&tx, &old_dir, &new_dir)?;
                Ok(tx.commit()?)
            },
            || move_back(notes, &old_dir, &new_dir),
        )?;
        self.area(id)
    }

    /// Renames a concept, and its note to match.
    pub fn rename_concept(&mut self, id: i64, name: &str) -> Result<Concept> {
        let concept = get_concept(&self.conn, id)?;
        let name = clean_name(name, "concept")?;
        if name == concept.name {
            return Ok(concept);
        }
        let subject_id = get_area(&self.conn, concept.area_id)?.subject_id;
        ensure_concept_name_free(&self.conn, subject_id, &name, Some(id))?;

        let old_path = concept.note_path;
        let new_path = self.notes.relocate_file(
            &old_path,
            parent(&old_path),
            &name,
            RESERVED_CONCEPT_SLUGS,
        )?;
        let (conn, notes) = (&self.conn, &self.notes);
        with_undo(
            || {
                conn.execute(
                    "UPDATE concepts SET name = ?1, note_path = ?2 WHERE id = ?3",
                    params![name, new_path, id],
                )?;
                Ok(())
            },
            || move_back(notes, &old_path, &new_path),
        )?;
        self.concept(id)
    }

    /// Moves a concept to the end of another area of the same subject, and its note
    /// into that area's folder. Its prerequisites stay.
    pub fn move_concept(&mut self, id: i64, to_area_id: i64) -> Result<Concept> {
        let concept = get_concept(&self.conn, id)?;
        if concept.area_id == to_area_id {
            return Ok(concept);
        }
        let from_area = get_area(&self.conn, concept.area_id)?;
        let to_area = get_area(&self.conn, to_area_id)?;
        if from_area.subject_id != to_area.subject_id {
            return Err(Error::Invalid(
                "a concept can only move to an area of the same subject".into(),
            ));
        }

        let old_path = concept.note_path;
        let new_path = self.notes.relocate_file(
            &old_path,
            parent(&to_area.note_path),
            &concept.name,
            RESERVED_CONCEPT_SLUGS,
        )?;
        let (conn, notes) = (&self.conn, &self.notes);
        with_undo(
            || {
                conn.execute(
                    "UPDATE concepts
                     SET area_id = ?1,
                         position = (SELECT COALESCE(MAX(position) + 1, 0) FROM concepts WHERE area_id = ?1),
                         note_path = ?2
                     WHERE id = ?3",
                    params![to_area_id, new_path, id],
                )?;
                Ok(())
            },
            || move_back(notes, &old_path, &new_path),
        )?;
        self.concept(id)
    }

    pub fn set_subject_goal(&mut self, id: i64, goal: &str) -> Result<Subject> {
        let changed = self.conn.execute(
            "UPDATE subjects SET goal = ?1 WHERE id = ?2",
            params![goal.trim(), id],
        )?;
        found(changed, "subject", id)?;
        self.subject(id)
    }

    pub fn set_area_target(&mut self, id: i64, target_level: Level) -> Result<Area> {
        let changed = self.conn.execute(
            "UPDATE areas SET target_level = ?1 WHERE id = ?2",
            params![target_level, id],
        )?;
        found(changed, "area", id)?;
        self.area(id)
    }

    pub fn set_concept_scope(&mut self, id: i64, scope: &str) -> Result<Concept> {
        let changed = self.conn.execute(
            "UPDATE concepts SET scope = ?1 WHERE id = ?2",
            params![scope.trim(), id],
        )?;
        found(changed, "concept", id)?;
        self.concept(id)
    }

    /// Deletes a subject with everything in it. Its folder goes to the notes folder's
    /// trash rather than being deleted.
    pub fn delete_subject(&mut self, id: i64) -> Result<()> {
        let subject = get_subject(&self.conn, id)?;
        self.delete_with_notes(
            parent(&subject.note_path),
            "DELETE FROM subjects WHERE id = ?1",
            id,
        )
    }

    /// Deletes an area with its concepts. Its folder goes to the trash.
    pub fn delete_area(&mut self, id: i64) -> Result<()> {
        let area = get_area(&self.conn, id)?;
        self.delete_with_notes(
            parent(&area.note_path),
            "DELETE FROM areas WHERE id = ?1",
            id,
        )
    }

    /// Deletes a concept, its prerequisites and level history. Its note goes to the trash.
    pub fn delete_concept(&mut self, id: i64) -> Result<()> {
        let concept = get_concept(&self.conn, id)?;
        self.delete_with_notes(&concept.note_path, "DELETE FROM concepts WHERE id = ?1", id)
    }

    /// Moves `note_path` to the trash, then runs `delete` (with `id` as its parameter).
    /// The database's cascades remove everything that belonged to the row.
    fn delete_with_notes(&mut self, note_path: &str, delete: &str, id: i64) -> Result<()> {
        let trashed = self.notes.trash(note_path)?;
        let (conn, notes) = (&self.conn, &self.notes);
        with_undo(
            || {
                conn.execute(delete, [id])?;
                Ok(())
            },
            || match &trashed {
                Some(trashed) => notes.rename(trashed, note_path),
                None => Ok(()),
            },
        )
    }
}

const SUBJECT_COLUMNS: &str = "id, name, goal, note_path, created_at";
const AREA_COLUMNS: &str = "id, subject_id, name, target_level, position, note_path, created_at";
const CONCEPT_COLUMNS: &str = "id, area_id, name, scope, level, fsrs_state, due_at, position, note_path, created_at, \
     put_off_until";

fn subject_from_row(row: &Row) -> rusqlite::Result<Subject> {
    Ok(Subject {
        id: row.get(0)?,
        name: row.get(1)?,
        goal: row.get(2)?,
        note_path: row.get(3)?,
        created_at: row.get(4)?,
    })
}

fn area_from_row(row: &Row) -> rusqlite::Result<Area> {
    Ok(Area {
        id: row.get(0)?,
        subject_id: row.get(1)?,
        name: row.get(2)?,
        target_level: row.get(3)?,
        position: row.get(4)?,
        note_path: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn concept_from_row(row: &Row) -> rusqlite::Result<Concept> {
    let memory: Option<Memory> = match row.get::<_, Option<String>>(5)? {
        Some(json) => Some(serde_json::from_str(&json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, e.into())
        })?),
        None => None,
    };
    let now = now_ms();
    let due_at: Option<i64> = row.get(6)?;
    let put_off_until: Option<i64> = row.get(10)?;
    Ok(Concept {
        id: row.get(0)?,
        area_id: row.get(1)?,
        name: row.get(2)?,
        scope: row.get(3)?,
        level: row.get(4)?,
        recall: memory.map(|m| m.recall(now)),
        memory,
        due_at,
        next_check_at: due_at.map(|due| put_off_until.map_or(due, |until| due.max(until))),
        position: row.get(7)?,
        note_path: row.get(8)?,
        created_at: row.get(9)?,
    })
}

pub(super) fn get_subject(conn: &Connection, id: i64) -> Result<Subject> {
    conn.query_row(
        &format!("SELECT {SUBJECT_COLUMNS} FROM subjects WHERE id = ?1"),
        [id],
        subject_from_row,
    )
    .optional()?
    .ok_or(Error::NotFound {
        kind: "subject",
        id,
    })
}

pub(super) fn get_area(conn: &Connection, id: i64) -> Result<Area> {
    conn.query_row(
        &format!("SELECT {AREA_COLUMNS} FROM areas WHERE id = ?1"),
        [id],
        area_from_row,
    )
    .optional()?
    .ok_or(Error::NotFound { kind: "area", id })
}

pub(super) fn get_concept(conn: &Connection, id: i64) -> Result<Concept> {
    conn.query_row(
        &format!("SELECT {CONCEPT_COLUMNS} FROM concepts WHERE id = ?1"),
        [id],
        concept_from_row,
    )
    .optional()?
    .ok_or(Error::NotFound {
        kind: "concept",
        id,
    })
}

/// The subject a concept belongs to.
pub(super) fn subject_of_concept(conn: &Connection, concept_id: i64) -> Result<i64> {
    conn.query_row(
        "SELECT a.subject_id FROM concepts c JOIN areas a ON a.id = c.area_id WHERE c.id = ?1",
        [concept_id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or(Error::NotFound {
        kind: "concept",
        id: concept_id,
    })
}

fn ensure_subject_name_free(conn: &Connection, name: &str, except: Option<i64>) -> Result<()> {
    let taken: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM subjects WHERE name = ?1 AND id IS NOT ?2)",
        params![name, except],
        |row| row.get(0),
    )?;
    if taken {
        return Err(Error::Invalid(format!(
            "there is already a subject named \"{name}\""
        )));
    }
    Ok(())
}

fn ensure_area_name_free(
    conn: &Connection,
    subject_id: i64,
    name: &str,
    except: Option<i64>,
) -> Result<()> {
    let taken: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM areas WHERE subject_id = ?1 AND name = ?2 AND id IS NOT ?3)",
        params![subject_id, name, except],
        |row| row.get(0),
    )?;
    if taken {
        return Err(Error::Invalid(format!(
            "this subject already has an area named \"{name}\""
        )));
    }
    Ok(())
}

/// Concept names are unique within a whole subject, not only an area, so that a name
/// (as Claude uses it) always means one concept.
fn ensure_concept_name_free(
    conn: &Connection,
    subject_id: i64,
    name: &str,
    except: Option<i64>,
) -> Result<()> {
    let taken: bool = conn.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM concepts c JOIN areas a ON a.id = c.area_id
             WHERE a.subject_id = ?1 AND c.name = ?2 AND c.id IS NOT ?3
         )",
        params![subject_id, name, except],
        |row| row.get(0),
    )?;
    if taken {
        return Err(Error::Invalid(format!(
            "this subject already has a concept named \"{name}\""
        )));
    }
    Ok(())
}

/// After the folder `old_dir` became `new_dir`, points every note path inside it at
/// the new folder.
fn rebase_note_paths(tx: &Transaction, old_dir: &str, new_dir: &str) -> Result<()> {
    if old_dir == new_dir {
        return Ok(());
    }
    let old_prefix = format!("{old_dir}/");
    for table in ["subjects", "areas", "concepts", "sessions"] {
        // SQLite's substr and length both count characters, so this matches the
        // prefix exactly, whatever letters the slugs contain.
        let rows: Vec<(i64, String)> = tx
            .prepare(&format!(
                "SELECT id, note_path FROM {table} WHERE substr(note_path, 1, length(?1)) = ?1"
            ))?
            .query_map([&old_prefix], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut update = tx.prepare(&format!("UPDATE {table} SET note_path = ?1 WHERE id = ?2"))?;
        for (id, path) in rows {
            let rest = &path[old_prefix.len()..];
            update.execute(params![join(new_dir, rest), id])?;
        }
    }
    Ok(())
}

/// Undoes a move in the notes folder, if there was one.
fn move_back(notes: &crate::notes::NotesDir, old: &str, new: &str) -> std::io::Result<()> {
    if old == new {
        Ok(())
    } else {
        notes.rename(new, old)
    }
}

pub(super) fn found(changed: usize, kind: &'static str, id: i64) -> Result<()> {
    if changed == 0 {
        return Err(Error::NotFound { kind, id });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use super::*;

    fn exists(library: &Library, rel: &str) -> bool {
        library.notes().resolve(rel).unwrap().exists()
    }

    #[test]
    fn creating_makes_folders_and_notes() {
        let (_dir, mut library) = library();
        let subject = library
            .create_subject(" Frontend development ", " Build React apps ")
            .unwrap();
        assert_eq!(subject.name, "Frontend development");
        assert_eq!(subject.goal, "Build React apps");
        assert_eq!(subject.note_path, "frontend-development/subject.md");

        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        assert_eq!(area.note_path, "frontend-development/react/area.md");

        let concept = library
            .create_concept(area.id, "useEffect lifecycle", "When effects run")
            .unwrap();
        assert_eq!(
            concept.note_path,
            "frontend-development/react/useeffect-lifecycle.md"
        );
        assert_eq!(concept.level, Level::UNAWARE);
        assert_eq!(concept.due_at, None);

        assert_eq!(
            library.notes().read(&subject.note_path).unwrap(),
            SUBJECT_NOTE_TEMPLATE
        );
        assert_eq!(
            library.notes().read(&area.note_path).unwrap(),
            AREA_NOTE_TEMPLATE
        );
        assert_eq!(
            library.notes().read(&concept.note_path).unwrap(),
            CONCEPT_NOTE_TEMPLATE
        );
    }

    #[test]
    fn reserved_names_get_another_file_name() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "Sessions", Level::DEFAULT_TARGET)
            .unwrap();
        assert_eq!(area.note_path, "frontend/sessions-2/area.md");
        let concept = library.create_concept(area.id, "Area", "").unwrap();
        assert_eq!(concept.note_path, "frontend/sessions-2/area-2.md");
    }

    #[test]
    fn names_must_be_unique_and_not_empty() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let react = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let css = library
            .create_area(subject.id, "CSS", Level::DEFAULT_TARGET)
            .unwrap();
        library.create_concept(react.id, "Rendering", "").unwrap();

        assert!(matches!(
            library.create_subject("Frontend", ""),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            library.create_subject("  ", ""),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            library.create_area(subject.id, "React", Level::DEFAULT_TARGET),
            Err(Error::Invalid(_))
        ));
        // Unique across the subject, not only within an area.
        assert!(matches!(
            library.create_concept(css.id, "Rendering", ""),
            Err(Error::Invalid(_))
        ));

        // A refused create leaves no stray files.
        assert!(!exists(&library, "frontend/css/rendering.md"));
    }

    #[test]
    fn positions_follow_creation_order() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let react = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let css = library
            .create_area(subject.id, "CSS", Level::DEFAULT_TARGET)
            .unwrap();
        library.create_concept(react.id, "Hooks", "").unwrap();
        library.create_concept(react.id, "Rendering", "").unwrap();

        let map = library.subject_map(subject.id).unwrap();
        let areas: Vec<_> = map.areas.iter().map(|a| a.area.name.as_str()).collect();
        assert_eq!(areas, ["React", "CSS"]);
        let concepts: Vec<_> = map.areas[0]
            .concepts
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(concepts, ["Hooks", "Rendering"]);
        assert!(map.areas[1].concepts.is_empty());
        assert_eq!(map.areas[1].area.id, css.id);
    }

    #[test]
    fn renaming_a_subject_moves_its_folder_and_every_path() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let concept = library.create_concept(area.id, "Hooks", "").unwrap();
        library
            .notes()
            .write(&concept.note_path, "my notes")
            .unwrap();

        let renamed = library.rename_subject(subject.id, "Web frontend").unwrap();
        assert_eq!(renamed.note_path, "web-frontend/subject.md");
        let area = library.area(area.id).unwrap();
        assert_eq!(area.note_path, "web-frontend/react/area.md");
        let concept = library.concept(concept.id).unwrap();
        assert_eq!(concept.note_path, "web-frontend/react/hooks.md");
        assert_eq!(
            library.notes().read(&concept.note_path).unwrap(),
            "my notes"
        );
        assert!(!exists(&library, "frontend"));
    }

    #[test]
    fn renaming_an_area_or_concept_moves_its_notes() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let concept = library.create_concept(area.id, "Hooks", "").unwrap();

        let area = library.rename_area(area.id, "React basics").unwrap();
        assert_eq!(area.name, "React basics");
        assert_eq!(area.note_path, "frontend/react-basics/area.md");
        assert_eq!(
            library.concept(concept.id).unwrap().note_path,
            "frontend/react-basics/hooks.md"
        );

        let concept = library.rename_concept(concept.id, "React hooks").unwrap();
        assert_eq!(concept.note_path, "frontend/react-basics/react-hooks.md");
        assert!(exists(&library, &concept.note_path));

        // A rename that keeps the slug keeps the file.
        let concept = library.rename_concept(concept.id, "React Hooks").unwrap();
        assert_eq!(concept.name, "React Hooks");
        assert_eq!(concept.note_path, "frontend/react-basics/react-hooks.md");
    }

    #[test]
    fn a_refused_rename_leaves_the_files_alone() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library.create_concept(area.id, "Hooks", "").unwrap();
        library.create_concept(area.id, "State", "").unwrap();

        assert!(matches!(
            library.rename_concept(hooks.id, "State"),
            Err(Error::Invalid(_))
        ));
        assert_eq!(
            library.concept(hooks.id).unwrap().note_path,
            hooks.note_path
        );
        assert!(exists(&library, &hooks.note_path));
    }

    #[test]
    fn moving_a_concept_moves_its_note_and_keeps_prerequisites() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let react = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let browser = library
            .create_area(subject.id, "Browser", Level::DEFAULT_TARGET)
            .unwrap();
        let event_loop = library.create_concept(react.id, "Event loop", "").unwrap();
        let effects = library.create_concept(react.id, "Effects", "").unwrap();
        library.add_prerequisite(event_loop.id, effects.id).unwrap();

        let moved = library.move_concept(event_loop.id, browser.id).unwrap();
        assert_eq!(moved.area_id, browser.id);
        assert_eq!(moved.note_path, "frontend/browser/event-loop.md");
        assert_eq!(moved.position, 0);
        assert!(exists(&library, &moved.note_path));
        assert!(!exists(&library, &event_loop.note_path));
        assert_eq!(
            library.subject_map(subject.id).unwrap().prerequisites.len(),
            1
        );
    }

    #[test]
    fn concepts_stay_within_their_subject() {
        let (_dir, mut library) = library();
        let frontend = library.create_subject("Frontend", "").unwrap();
        let backend = library.create_subject("Backend", "").unwrap();
        let react = library
            .create_area(frontend.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let databases = library
            .create_area(backend.id, "Databases", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library.create_concept(react.id, "Hooks", "").unwrap();

        assert!(matches!(
            library.move_concept(hooks.id, databases.id),
            Err(Error::Invalid(_))
        ));
        assert!(exists(&library, &hooks.note_path));
    }

    #[test]
    fn deleting_trashes_notes_and_cascades() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library.create_concept(area.id, "Hooks", "").unwrap();
        let state = library.create_concept(area.id, "State", "").unwrap();
        library.add_prerequisite(state.id, hooks.id).unwrap();
        library
            .set_level(hooks.id, Level::new(2).unwrap(), "followed along", None)
            .unwrap();

        library.delete_concept(hooks.id).unwrap();
        assert!(matches!(
            library.concept(hooks.id),
            Err(Error::NotFound { .. })
        ));
        assert!(!exists(&library, &hooks.note_path));
        assert!(
            library
                .subject_map(subject.id)
                .unwrap()
                .prerequisites
                .is_empty()
        );
        let trashed = std::fs::read_dir(library.notes().root().join(".trash"))
            .unwrap()
            .count();
        assert_eq!(trashed, 1);

        library.delete_subject(subject.id).unwrap();
        assert!(library.subjects().unwrap().is_empty());
        assert!(matches!(
            library.concept(state.id),
            Err(Error::NotFound { .. })
        ));
        assert!(!exists(&library, "frontend"));
    }

    #[test]
    fn deleting_works_when_the_note_was_removed_by_hand() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library.create_concept(area.id, "Hooks", "").unwrap();
        std::fs::remove_file(library.notes().resolve(&hooks.note_path).unwrap()).unwrap();

        library.delete_concept(hooks.id).unwrap();
        assert!(matches!(
            library.concept(hooks.id),
            Err(Error::NotFound { .. })
        ));
    }

    #[test]
    fn setters_update_and_report_missing_rows() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library.create_concept(area.id, "Hooks", "").unwrap();

        assert_eq!(
            library
                .set_subject_goal(subject.id, "Ship apps")
                .unwrap()
                .goal,
            "Ship apps"
        );
        let target = Level::new(5).unwrap();
        assert_eq!(
            library
                .set_area_target(area.id, target)
                .unwrap()
                .target_level,
            target
        );
        assert_eq!(
            library
                .set_concept_scope(hooks.id, " Rules of hooks ")
                .unwrap()
                .scope,
            "Rules of hooks"
        );
        assert!(matches!(
            library.set_concept_scope(999, "x"),
            Err(Error::NotFound { .. })
        ));
    }
}
