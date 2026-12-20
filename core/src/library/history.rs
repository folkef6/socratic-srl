//! A subject's past sessions, each with what came of it, for the subject screen
//! (design.md §12).

use serde::Serialize;

use super::{Library, Session};
use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionRecord {
    pub session: Session,
    /// The focus concepts' names, in order.
    pub focus: Vec<String>,
    /// How many concepts the session rated, and how many of those were recalled: rated
    /// anything but Again.
    pub rated: usize,
    pub recalled: usize,
}

impl Library {
    /// A subject's sessions, newest first.
    pub fn session_history(&self, subject_id: i64) -> Result<Vec<SessionRecord>> {
        self.subject(subject_id)?;
        let ids: Vec<i64> = self
            .conn
            .prepare(
                "SELECT id FROM sessions WHERE subject_id = ?1 ORDER BY started_at DESC, id DESC",
            )?
            .query_map([subject_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        ids.into_iter()
            .map(|id| {
                let session = self.session(id)?;
                let focus = session
                    .focus
                    .iter()
                    .map(|&c| self.concept(c).map(|c| c.name))
                    .collect::<Result<_>>()?;
                let (rated, recalled) = self.conn.query_row(
                    "SELECT COUNT(*), COUNT(*) FILTER (WHERE rating != 'again')
                     FROM reviews WHERE session_id = ?1",
                    [id],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
                )?;
                Ok(SessionRecord {
                    session,
                    focus,
                    rated: rated as usize,
                    recalled: recalled as usize,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use crate::error::Error;
    use crate::level::Level;
    use crate::library::SessionKind;
    use crate::schedule::Rating;

    #[test]
    fn lists_sessions_newest_first_with_their_outcome() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let [hooks, effects] = ["Hooks", "Effects"].map(|name| {
            let c = library.create_concept(area.id, name, "").unwrap();
            library
                .set_level(c.id, Level::new(3).unwrap(), "placed", None)
                .unwrap();
            c.id
        });
        let placement = library
            .create_session(subject.id, SessionKind::Placement, &[])
            .unwrap();
        library.end_session(placement.id, "Placed.").unwrap();
        let check = library
            .create_session(subject.id, SessionKind::Check, &[hooks, effects])
            .unwrap();
        library
            .rate_concept(hooks, Some(check.id), Rating::Good, "solid")
            .unwrap();
        library
            .rate_concept(effects, Some(check.id), Rating::Again, "lost")
            .unwrap();

        let history = library.session_history(subject.id).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].session.id, check.id);
        assert_eq!(history[0].focus, vec!["Hooks", "Effects"]);
        assert_eq!((history[0].rated, history[0].recalled), (2, 1));
        assert_eq!(history[1].session.id, placement.id);
        assert!(matches!(
            library.session_history(999),
            Err(Error::NotFound { .. })
        ));
    }
}
