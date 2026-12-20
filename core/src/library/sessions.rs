//! Sessions, their transcripts, the notes Claude edited, and the session note written
//! at the end (design.md §8).

use chrono::{Local, TimeZone};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::structure::{get_subject, subject_of_concept};
use super::{Library, with_undo};
use crate::error::{Error, Result};
use crate::notes::{join, parent};
use crate::time::now_ms;

/// The folder in a subject's folder that holds its session notes.
pub(crate) const SESSIONS_DIR: &str = "sessions";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// Places the learner on the map of a new subject or area. Teaches nothing.
    Placement,
    /// Teaches one concept, or two closely related ones.
    DeepDive,
    /// Tests the day's due concepts, briefly and without warning.
    Check,
}

impl SessionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionKind::Placement => "placement",
            SessionKind::DeepDive => "deep_dive",
            SessionKind::Check => "check",
        }
    }

    /// As people say it, for file names and prompts.
    pub fn label(self) -> &'static str {
        match self {
            SessionKind::Placement => "placement",
            SessionKind::DeepDive => "deep dive",
            SessionKind::Check => "check",
        }
    }

    fn parse(s: &str) -> Option<SessionKind> {
        match s {
            "placement" => Some(SessionKind::Placement),
            "deep_dive" => Some(SessionKind::DeepDive),
            "check" => Some(SessionKind::Check),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }

    fn parse(s: &str) -> Option<Role> {
        match s {
            "user" => Some(Role::User),
            "assistant" => Some(Role::Assistant),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Session {
    pub id: i64,
    pub subject_id: i64,
    pub kind: SessionKind,
    /// Whether the session has ended. An unended session can be resumed.
    pub ended: bool,
    /// The SDK's id for the conversation, for resuming it. Set once it has started.
    pub sdk_session_id: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    /// The session note, written when the session ends.
    pub note_path: Option<String>,
    /// The concepts the session focuses on, in the order given.
    pub focus: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub id: i64,
    pub session_id: i64,
    pub role: Role,
    pub content: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteEdit {
    pub id: i64,
    pub session_id: i64,
    pub note_path: String,
    pub old_text: String,
    pub new_text: String,
    pub created_at: i64,
}

impl Library {
    /// Starts a session on a subject. Every focus concept must belong to the subject, and
    /// only a placement can start without any: it makes its own.
    pub fn create_session(
        &mut self,
        subject_id: i64,
        kind: SessionKind,
        focus: &[i64],
    ) -> Result<Session> {
        get_subject(&self.conn, subject_id)?;
        if focus.is_empty() && kind != SessionKind::Placement {
            return Err(Error::Invalid(format!(
                "a {} needs at least one focus concept",
                kind.label()
            )));
        }
        for &concept_id in focus {
            if subject_of_concept(&self.conn, concept_id)? != subject_id {
                return Err(Error::Invalid(format!(
                    "concept {concept_id} is not in this subject"
                )));
            }
        }

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO sessions (subject_id, kind, status, started_at) VALUES (?1, ?2, 'active', ?3)",
            params![subject_id, kind.as_str(), now_ms()],
        )?;
        let id = tx.last_insert_rowid();
        {
            let mut insert = tx.prepare(
                "INSERT OR IGNORE INTO session_focus (session_id, concept_id, position) VALUES (?1, ?2, ?3)",
            )?;
            for (position, concept_id) in focus.iter().enumerate() {
                insert.execute(params![id, concept_id, position as i64])?;
            }
        }
        tx.commit()?;
        self.session(id)
    }

    pub fn session(&self, id: i64) -> Result<Session> {
        get_session(&self.conn, id)
    }

    /// Sessions that haven't ended, newest first.
    pub fn unended_sessions(&self) -> Result<Vec<Session>> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM sessions WHERE status = 'active' ORDER BY id DESC")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        ids.into_iter().map(|id| self.session(id)).collect()
    }

    /// The newest ended session that focused on a concept and has a session note.
    pub fn latest_session_with_note(&self, concept_id: i64) -> Result<Option<Session>> {
        let id: Option<i64> = self
            .conn
            .query_row(
                "SELECT s.id FROM sessions s
                 JOIN session_focus f ON f.session_id = s.id
                 WHERE f.concept_id = ?1 AND s.note_path IS NOT NULL
                 ORDER BY s.ended_at DESC, s.id DESC LIMIT 1",
                [concept_id],
                |row| row.get(0),
            )
            .optional()?;
        id.map(|id| self.session(id)).transpose()
    }

    /// Ended sessions that focused on a concept, oldest first.
    pub fn sessions_about(&self, concept_id: i64) -> Result<Vec<Session>> {
        let ids: Vec<i64> = self
            .conn
            .prepare(
                "SELECT s.id FROM sessions s
                 JOIN session_focus f ON f.session_id = s.id
                 WHERE f.concept_id = ?1 AND s.status = 'ended'
                 ORDER BY s.started_at, s.id",
            )?
            .query_map([concept_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        ids.into_iter().map(|id| self.session(id)).collect()
    }

    /// Adds concepts to a session's focus, after those it has, skipping ones it has
    /// already. A placement session gets its concepts once the structure is saved.
    pub fn add_session_focus(&mut self, session_id: i64, concept_ids: &[i64]) -> Result<Session> {
        let session = self.session(session_id)?;
        for &concept_id in concept_ids {
            if subject_of_concept(&self.conn, concept_id)? != session.subject_id {
                return Err(Error::Invalid(format!(
                    "concept {concept_id} is not in this subject"
                )));
            }
        }
        let tx = self.conn.transaction()?;
        {
            let mut insert = tx.prepare(
                "INSERT OR IGNORE INTO session_focus (session_id, concept_id, position)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM session_focus WHERE session_id = ?1))",
            )?;
            for concept_id in concept_ids {
                insert.execute(params![session_id, concept_id])?;
            }
        }
        tx.commit()?;
        self.session(session_id)
    }

    pub fn set_sdk_session_id(&mut self, id: i64, sdk_session_id: Option<&str>) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE sessions SET sdk_session_id = ?1 WHERE id = ?2",
            params![sdk_session_id, id],
        )?;
        if changed == 0 {
            return Err(Error::NotFound {
                kind: "session",
                id,
            });
        }
        Ok(())
    }

    /// Adds a message to a session's transcript.
    pub fn add_message(&mut self, session_id: i64, role: Role, content: &str) -> Result<Message> {
        let created_at = now_ms();
        self.conn.execute(
            "INSERT INTO messages (session_id, role, content, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![session_id, role.as_str(), content, created_at],
        )?;
        Ok(Message {
            id: self.conn.last_insert_rowid(),
            session_id,
            role,
            content: content.to_owned(),
            created_at,
        })
    }

    /// A session's transcript, in order.
    pub fn messages(&self, session_id: i64) -> Result<Vec<Message>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, role, content, created_at
             FROM messages WHERE session_id = ?1 ORDER BY id",
        )?;
        let messages = stmt
            .query_map([session_id], |row| {
                Ok(Message {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    role: parse_column(row, 2, Role::parse)?,
                    content: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(messages)
    }

    /// Records that Claude replaced `old_text` with `new_text` in a note.
    pub fn record_note_edit(
        &mut self,
        session_id: i64,
        note_path: &str,
        old_text: &str,
        new_text: &str,
    ) -> Result<NoteEdit> {
        let created_at = now_ms();
        let diff = serde_json::json!({ "old": old_text, "new": new_text }).to_string();
        self.conn.execute(
            "INSERT INTO note_edits (session_id, note_path, diff, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![session_id, note_path, diff, created_at],
        )?;
        Ok(NoteEdit {
            id: self.conn.last_insert_rowid(),
            session_id,
            note_path: note_path.to_owned(),
            old_text: old_text.to_owned(),
            new_text: new_text.to_owned(),
            created_at,
        })
    }

    /// The note edits of a session, in order.
    pub fn note_edits(&self, session_id: i64) -> Result<Vec<NoteEdit>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, note_path, diff, created_at
             FROM note_edits WHERE session_id = ?1 ORDER BY id",
        )?;
        let edits = stmt
            .query_map([session_id], |row| {
                let diff: String = row.get(3)?;
                let diff: serde_json::Value = serde_json::from_str(&diff).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Text,
                        e.into(),
                    )
                })?;
                let text = |key: &str| diff[key].as_str().unwrap_or_default().to_owned();
                Ok(NoteEdit {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    note_path: row.get(2)?,
                    old_text: text("old"),
                    new_text: text("new"),
                    created_at: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(edits)
    }

    /// Ends a session and saves its session note, named after the day, the kind and the
    /// first focus concept: `sessions/2026-12-09-deep-dive-useeffect-lifecycle.md`.
    pub fn end_session(&mut self, id: i64, note: &str) -> Result<Session> {
        let session = self.session(id)?;
        if session.ended {
            return Err(Error::Invalid("the session has already ended".into()));
        }
        let note = note.trim();
        if note.is_empty() {
            return Err(Error::Invalid("a session note can't be empty".into()));
        }

        let subject = get_subject(&self.conn, session.subject_id)?;
        let dir = join(parent(&subject.note_path), SESSIONS_DIR);
        self.notes.ensure_dir(&dir)?;
        let name = session_note_name(&self.conn, &session)?;
        let note_path = self
            .notes
            .create_file_unique(&dir, &name, &[], &format!("{note}\n"))?;

        let (conn, notes) = (&self.conn, &self.notes);
        with_undo(
            || {
                conn.execute(
                    "UPDATE sessions SET status = 'ended', ended_at = ?1, note_path = ?2 WHERE id = ?3",
                    params![now_ms(), note_path, id],
                )?;
                Ok(())
            },
            || notes.remove_file(&note_path),
        )?;
        self.session(id)
    }
}

fn get_session(conn: &Connection, id: i64) -> Result<Session> {
    let session = conn
        .query_row(
            "SELECT id, subject_id, kind, status, sdk_session_id, started_at, ended_at, note_path
             FROM sessions WHERE id = ?1",
            [id],
            |row| {
                Ok(Session {
                    id: row.get(0)?,
                    subject_id: row.get(1)?,
                    kind: parse_column(row, 2, SessionKind::parse)?,
                    ended: row.get::<_, String>(3)? == "ended",
                    sdk_session_id: row.get(4)?,
                    started_at: row.get(5)?,
                    ended_at: row.get(6)?,
                    note_path: row.get(7)?,
                    focus: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or(Error::NotFound {
            kind: "session",
            id,
        })?;
    let focus = conn
        .prepare("SELECT concept_id FROM session_focus WHERE session_id = ?1 ORDER BY position")?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(Session { focus, ..session })
}

/// "2026-12-09 deep dive useEffect lifecycle", in the learner's local date.
fn session_note_name(conn: &Connection, session: &Session) -> Result<String> {
    let date = Local
        .timestamp_millis_opt(session.started_at)
        .single()
        .map(|time| time.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let topic: Option<String> = match session.focus.first() {
        Some(&concept_id) => conn
            .query_row(
                "SELECT name FROM concepts WHERE id = ?1",
                [concept_id],
                |row| row.get(0),
            )
            .optional()?,
        None => None,
    };
    Ok([
        date.as_str(),
        session.kind.label(),
        topic.as_deref().unwrap_or_default(),
    ]
    .join(" "))
}

/// Reads a text column through `parse`, failing the row if the text is unknown.
fn parse_column<T>(row: &Row, index: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    parse(&text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            format!("unknown value {text:?}").into(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use super::*;
    use crate::level::Level;

    fn setup(library: &mut Library) -> (i64, i64, i64) {
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library
            .create_concept(area.id, "useEffect lifecycle", "")
            .unwrap();
        let state = library.create_concept(area.id, "State", "").unwrap();
        (subject.id, hooks.id, state.id)
    }

    #[test]
    fn a_session_keeps_its_focus_in_order() {
        let (_dir, mut library) = library();
        let (subject, hooks, state) = setup(&mut library);
        let session = library
            .create_session(subject, SessionKind::DeepDive, &[state, hooks])
            .unwrap();
        assert_eq!(session.kind, SessionKind::DeepDive);
        assert!(!session.ended);
        assert_eq!(session.focus, [state, hooks]);
        assert_eq!(library.unended_sessions().unwrap(), [session]);
    }

    #[test]
    fn focus_must_be_in_the_subject() {
        let (_dir, mut library) = library();
        let (subject, _, _) = setup(&mut library);
        let other = library.create_subject("Backend", "").unwrap();
        let area = library
            .create_area(other.id, "SQL", Level::DEFAULT_TARGET)
            .unwrap();
        let joins = library.create_concept(area.id, "Joins", "").unwrap();
        assert!(matches!(
            library.create_session(subject, SessionKind::Check, &[joins.id]),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn only_a_placement_starts_without_focus() {
        let (_dir, mut library) = library();
        let (subject, _, _) = setup(&mut library);
        for kind in [SessionKind::DeepDive, SessionKind::Check] {
            assert!(matches!(
                library.create_session(subject, kind, &[]),
                Err(Error::Invalid(_))
            ));
        }
        assert!(
            library
                .create_session(subject, SessionKind::Placement, &[])
                .is_ok()
        );
    }

    #[test]
    fn focus_can_grow_without_duplicates() {
        let (_dir, mut library) = library();
        let (subject, hooks, state) = setup(&mut library);
        let session = library
            .create_session(subject, SessionKind::Placement, &[])
            .unwrap();
        library.add_session_focus(session.id, &[hooks]).unwrap();
        let session = library
            .add_session_focus(session.id, &[state, hooks])
            .unwrap();
        assert_eq!(session.focus, [hooks, state]);
    }

    #[test]
    fn keeps_the_transcript_and_note_edits() {
        let (_dir, mut library) = library();
        let (subject, hooks, _) = setup(&mut library);
        let session = library
            .create_session(subject, SessionKind::DeepDive, &[hooks])
            .unwrap();
        library
            .add_message(session.id, Role::Assistant, "What does cleanup do?")
            .unwrap();
        library
            .add_message(session.id, Role::User, "Runs on unmount")
            .unwrap();
        let roles: Vec<_> = library
            .messages(session.id)
            .unwrap()
            .into_iter()
            .map(|m| (m.role, m.content))
            .collect();
        assert_eq!(
            roles,
            [
                (Role::Assistant, "What does cleanup do?".to_owned()),
                (Role::User, "Runs on unmount".to_owned())
            ]
        );

        library
            .record_note_edit(
                session.id,
                "frontend/react/useeffect-lifecycle.md",
                "a",
                "b",
            )
            .unwrap();
        let edits = library.note_edits(session.id).unwrap();
        assert_eq!(
            (edits[0].old_text.as_str(), edits[0].new_text.as_str()),
            ("a", "b")
        );
    }

    #[test]
    fn ending_writes_the_session_note() {
        let (_dir, mut library) = library();
        let (subject, hooks, _) = setup(&mut library);
        let session = library
            .create_session(subject, SessionKind::DeepDive, &[hooks])
            .unwrap();
        library
            .set_sdk_session_id(session.id, Some("sdk-1"))
            .unwrap();

        let ended = library.end_session(session.id, "Covered cleanup.").unwrap();
        assert!(ended.ended);
        assert!(ended.ended_at.is_some());
        assert_eq!(ended.sdk_session_id.as_deref(), Some("sdk-1"));
        let path = ended.note_path.clone().unwrap();
        assert!(path.starts_with("frontend/sessions/"), "{path}");
        assert!(
            path.ends_with("-deep-dive-useeffect-lifecycle.md"),
            "{path}"
        );
        assert_eq!(library.notes().read(&path).unwrap(), "Covered cleanup.\n");

        assert_eq!(
            library.latest_session_with_note(hooks).unwrap(),
            Some(ended.clone())
        );
        assert_eq!(library.sessions_about(hooks).unwrap(), [ended]);
        assert!(library.unended_sessions().unwrap().is_empty());
        assert!(matches!(
            library.end_session(session.id, "again"),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn renaming_the_subject_moves_session_notes() {
        let (_dir, mut library) = library();
        let (subject, hooks, _) = setup(&mut library);
        let session = library
            .create_session(subject, SessionKind::DeepDive, &[hooks])
            .unwrap();
        library.end_session(session.id, "Covered cleanup.").unwrap();

        library.rename_subject(subject, "Web").unwrap();
        let path = library.session(session.id).unwrap().note_path.unwrap();
        assert!(path.starts_with("web/sessions/"), "{path}");
        assert_eq!(library.notes().read(&path).unwrap(), "Covered cleanup.\n");
    }

    #[test]
    fn an_area_named_sessions_does_not_collide_with_session_notes() {
        let (_dir, mut library) = library();
        let (subject, hooks, _) = setup(&mut library);
        let session = library
            .create_session(subject, SessionKind::DeepDive, &[hooks])
            .unwrap();
        library.end_session(session.id, "x").unwrap();
        let area = library
            .create_area(subject, "Sessions", Level::DEFAULT_TARGET)
            .unwrap();
        assert_eq!(area.note_path, "frontend/sessions-2/area.md");
    }
}
