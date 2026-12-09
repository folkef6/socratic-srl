//! Changing a concept's level, and its history (design.md §7). Any change is allowed
//! as long as it gives a reason: the app logs and shows, it doesn't police.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::Library;
use crate::error::{Error, Result};
use crate::level::Level;
use crate::time::now_ms;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LevelChange {
    pub id: i64,
    pub concept_id: i64,
    /// The session the change was made in, or `None` for a change made by hand.
    pub session_id: Option<i64>,
    pub from_level: Level,
    pub to_level: Level,
    pub reason: String,
    pub created_at: i64,
}

impl Library {
    /// Sets a concept's level and logs the change with its reason. Returns `None`, and
    /// logs nothing, when the concept is already at that level.
    pub fn set_level(
        &mut self,
        concept_id: i64,
        level: Level,
        reason: &str,
        session_id: Option<i64>,
    ) -> Result<Option<LevelChange>> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Error::Invalid("a level change needs a reason".into()));
        }

        let tx = self.conn.transaction()?;
        let current: Level = tx
            .query_row(
                "SELECT level FROM concepts WHERE id = ?1",
                [concept_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound {
                kind: "concept",
                id: concept_id,
            })?;
        if current == level {
            return Ok(None);
        }

        let created_at = now_ms();
        tx.execute(
            "UPDATE concepts SET level = ?1 WHERE id = ?2",
            params![level, concept_id],
        )?;
        tx.execute(
            "INSERT INTO level_changes (concept_id, session_id, from_level, to_level, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![concept_id, session_id, current, level, reason, created_at],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;

        Ok(Some(LevelChange {
            id,
            concept_id,
            session_id,
            from_level: current,
            to_level: level,
            reason: reason.to_owned(),
            created_at,
        }))
    }

    /// The level changes made in a session, oldest first, each with its concept's name.
    pub fn level_changes_in_session(&self, session_id: i64) -> Result<Vec<(LevelChange, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT l.id, l.concept_id, l.session_id, l.from_level, l.to_level, l.reason, l.created_at, c.name
             FROM level_changes l JOIN concepts c ON c.id = l.concept_id
             WHERE l.session_id = ?1 ORDER BY l.id",
        )?;
        let changes = stmt
            .query_map([session_id], |row| Ok((change_from_row(row)?, row.get(7)?)))?
            .collect::<Result<_, _>>()?;
        Ok(changes)
    }

    /// A concept's level changes, oldest first.
    pub fn level_history(&self, concept_id: i64) -> Result<Vec<LevelChange>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, concept_id, session_id, from_level, to_level, reason, created_at
             FROM level_changes WHERE concept_id = ?1 ORDER BY id",
        )?;
        let changes = stmt
            .query_map([concept_id], change_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(changes)
    }
}

/// A level change from the first seven columns of a row, in table order.
fn change_from_row(row: &rusqlite::Row) -> rusqlite::Result<LevelChange> {
    Ok(LevelChange {
        id: row.get(0)?,
        concept_id: row.get(1)?,
        session_id: row.get(2)?,
        from_level: row.get(3)?,
        to_level: row.get(4)?,
        reason: row.get(5)?,
        created_at: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use super::*;

    fn level(value: u8) -> Level {
        Level::new(value).unwrap()
    }

    fn concept(library: &mut Library) -> i64 {
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        library.create_concept(area.id, "Hooks", "").unwrap().id
    }

    #[test]
    fn any_change_with_a_reason_is_allowed_and_logged() {
        let (_dir, mut library) = library();
        let id = concept(&mut library);

        // Jumps in either direction are fine: the app doesn't police levels.
        let up = library
            .set_level(id, level(4), " placed by diagnostic ", None)
            .unwrap()
            .unwrap();
        assert_eq!((up.from_level, up.to_level), (level(0), level(4)));
        assert_eq!(up.reason, "placed by diagnostic");
        library
            .set_level(id, level(2), "lost the cleanup ordering", None)
            .unwrap();

        assert_eq!(library.concept(id).unwrap().level, level(2));
        let history: Vec<_> = library
            .level_history(id)
            .unwrap()
            .into_iter()
            .map(|change| (change.from_level.value(), change.to_level.value()))
            .collect();
        assert_eq!(history, [(0, 4), (4, 2)]);
    }

    #[test]
    fn changes_are_listed_per_session_with_names() {
        let (_dir, mut library) = library();
        let id = concept(&mut library);
        let subject = library.subjects().unwrap()[0].id;
        let session = library
            .create_session(subject, crate::library::SessionKind::DeepDive, &[id])
            .unwrap();
        library.set_level(id, level(1), "by hand", None).unwrap();
        library
            .set_level(id, level(3), "in the session", Some(session.id))
            .unwrap();

        let changes = library.level_changes_in_session(session.id).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].0.reason, "in the session");
        assert_eq!(changes[0].1, "Hooks");
    }

    #[test]
    fn the_same_level_logs_nothing() {
        let (_dir, mut library) = library();
        let id = concept(&mut library);
        assert_eq!(
            library
                .set_level(id, level(0), "still unaware", None)
                .unwrap(),
            None
        );
        assert!(library.level_history(id).unwrap().is_empty());
    }

    #[test]
    fn needs_a_reason_and_an_existing_concept() {
        let (_dir, mut library) = library();
        let id = concept(&mut library);
        assert!(matches!(
            library.set_level(id, level(3), "  ", None),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            library.set_level(999, level(3), "x", None),
            Err(Error::NotFound { .. })
        ));
        assert_eq!(library.concept(id).unwrap().level, level(0));
    }
}
