//! Ratings of concepts, and the schedule they lead to (design.md §6, §8.3).
//!
//! A concept's memory state and due date follow from its ratings. Rating it moves the
//! stored state on by one review; overriding a rating replays the concept's history
//! with the new rating, so the state is always what its ratings say.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;

use super::Library;
use super::structure::get_concept;
use crate::error::{Error, Result};
use crate::level::Level;
use crate::schedule::{Memory, Rating, Scheduled, Scheduler};
use crate::time::now_ms;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Review {
    pub id: i64,
    pub concept_id: i64,
    /// The session the rating was given in, or `None` for one given outside a session.
    pub session_id: Option<i64>,
    /// The rating the tutor gave.
    pub proposed_rating: Rating,
    /// The rating that counts: the tutor's, unless the learner changed it.
    pub rating: Rating,
    /// Why the tutor gave its rating.
    pub reason: String,
    /// The concept's stability before and after the review, in days. Kept so FSRS's
    /// parameters can be fitted to the learner later.
    pub stability_before: Option<f32>,
    pub stability_after: f32,
    pub created_at: i64,
}

/// A review with what it means for its concept, for the session screen.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rated {
    pub review: Review,
    pub concept: String,
    /// When the concept is next due, after this and any later ratings.
    pub due_at: Option<i64>,
}

impl Library {
    /// The scheduler, with the desired retention from the settings.
    pub fn scheduler(&self) -> Result<Scheduler> {
        Scheduler::new(self.settings()?.desired_retention)
    }

    /// Rates a concept and schedules its next check. A session rates each concept once,
    /// and only a concept at [`Level::SCHEDULED_FROM`] or above, since below it there is
    /// nothing to retain yet.
    pub fn rate_concept(
        &mut self,
        concept_id: i64,
        session_id: Option<i64>,
        rating: Rating,
        reason: &str,
    ) -> Result<Rated> {
        self.rate_concept_at(concept_id, session_id, rating, reason, now_ms())
    }

    pub(crate) fn rate_concept_at(
        &mut self,
        concept_id: i64,
        session_id: Option<i64>,
        rating: Rating,
        reason: &str,
        at: i64,
    ) -> Result<Rated> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Error::Invalid("a rating needs a reason".into()));
        }
        let concept = self.concept(concept_id)?;
        if concept.level < Level::SCHEDULED_FROM {
            return Err(Error::Invalid(format!(
                "{} is at level {}, and concepts are scheduled from level {}: there is no \
                 understanding to check yet. If the learner has learned it, raise its level first.",
                concept.name,
                concept.level,
                Level::SCHEDULED_FROM
            )));
        }
        if let Some(session_id) = session_id {
            self.session(session_id)?;
            if let Some(earlier) = self.rating_in_session(concept_id, session_id)? {
                return Err(Error::Invalid(format!(
                    "{} was already rated {} in this session, and a session rates each concept once",
                    concept.name,
                    earlier.label()
                )));
            }
        }

        let scheduled = self.scheduler()?.review(concept.memory, rating, at)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO reviews (concept_id, session_id, proposed_rating, rating, reason,
                                  stability_before, stability_after, created_at)
             VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7)",
            params![
                concept_id,
                session_id,
                rating.as_str(),
                reason,
                concept.memory.map(|m| m.stability),
                scheduled.memory.stability,
                at
            ],
        )?;
        let id = tx.last_insert_rowid();
        store_schedule(&tx, concept_id, &scheduled)?;
        tx.commit()?;

        Ok(Rated {
            review: get_review(&self.conn, id)?,
            concept: concept.name,
            due_at: Some(scheduled.due_at),
        })
    }

    /// Changes a rating to the learner's, and reschedules its concept as if the rating
    /// had been given that way. Only a concept's latest rating can change: the ones after
    /// it were given on the schedule it set.
    pub fn override_rating(&mut self, review_id: i64, rating: Rating) -> Result<Rated> {
        let review = get_review(&self.conn, review_id)?;
        let history = self.reviews_of(review.concept_id)?;
        let Some((latest, earlier)) = history.split_last() else {
            unreachable!("the review is in its concept's history");
        };
        if latest.id != review.id {
            return Err(Error::Invalid(
                "only a concept's latest rating can be changed: later ratings were given on the \
                 schedule this one set"
                    .into(),
            ));
        }

        let scheduler = self.scheduler()?;
        let ratings: Vec<(i64, Rating)> =
            earlier.iter().map(|r| (r.created_at, r.rating)).collect();
        let before = scheduler.replay(&ratings)?.last().map(|s| s.memory);
        let scheduled = scheduler.review(before, rating, review.created_at)?;

        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE reviews SET rating = ?1, stability_after = ?2 WHERE id = ?3",
            params![rating.as_str(), scheduled.memory.stability, review_id],
        )?;
        store_schedule(&tx, review.concept_id, &scheduled)?;
        tx.commit()?;

        Ok(Rated {
            review: get_review(&self.conn, review_id)?,
            concept: get_concept(&self.conn, review.concept_id)?.name,
            due_at: Some(scheduled.due_at),
        })
    }

    /// A concept's ratings, oldest first.
    pub fn reviews_of(&self, concept_id: i64) -> Result<Vec<Review>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {REVIEW_COLUMNS} FROM reviews WHERE concept_id = ?1 ORDER BY created_at, id"
        ))?;
        let reviews = stmt
            .query_map([concept_id], review_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(reviews)
    }

    /// The ratings given in a session, in order, each with its concept's name and when
    /// the concept is now due.
    pub fn reviews_in_session(&self, session_id: i64) -> Result<Vec<Rated>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.concept_id, r.session_id, r.proposed_rating, r.rating, r.reason,
                    r.stability_before, r.stability_after, r.created_at, c.name, c.due_at
             FROM reviews r JOIN concepts c ON c.id = r.concept_id
             WHERE r.session_id = ?1 ORDER BY r.id",
        )?;
        let rated = stmt
            .query_map([session_id], |row| {
                Ok(Rated {
                    review: review_from_row(row)?,
                    concept: row.get(9)?,
                    due_at: row.get(10)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rated)
    }

    /// The rating a concept was given in a session, if any.
    fn rating_in_session(&self, concept_id: i64, session_id: i64) -> Result<Option<Rating>> {
        let rating: Option<String> = self
            .conn
            .query_row(
                "SELECT rating FROM reviews WHERE concept_id = ?1 AND session_id = ?2",
                params![concept_id, session_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(rating.and_then(|r| Rating::parse(&r)))
    }
}

fn store_schedule(conn: &Connection, concept_id: i64, scheduled: &Scheduled) -> Result<()> {
    let memory: &Memory = &scheduled.memory;
    let json = serde_json::to_string(memory).expect("a memory state serializes");
    conn.execute(
        "UPDATE concepts SET fsrs_state = ?1, due_at = ?2 WHERE id = ?3",
        params![json, scheduled.due_at, concept_id],
    )?;
    Ok(())
}

const REVIEW_COLUMNS: &str = "id, concept_id, session_id, proposed_rating, rating, reason, \
     stability_before, stability_after, created_at";

fn get_review(conn: &Connection, id: i64) -> Result<Review> {
    conn.query_row(
        &format!("SELECT {REVIEW_COLUMNS} FROM reviews WHERE id = ?1"),
        [id],
        review_from_row,
    )
    .optional()?
    .ok_or(Error::NotFound { kind: "review", id })
}

/// A review from the first nine columns of a row, in [`REVIEW_COLUMNS`] order.
fn review_from_row(row: &Row) -> rusqlite::Result<Review> {
    let rating = |index: usize| -> rusqlite::Result<Rating> {
        let text: String = row.get(index)?;
        Rating::parse(&text).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                format!("unknown rating {text:?}").into(),
            )
        })
    };
    Ok(Review {
        id: row.get(0)?,
        concept_id: row.get(1)?,
        session_id: row.get(2)?,
        proposed_rating: rating(3)?,
        rating: rating(4)?,
        reason: row.get(5)?,
        stability_before: row.get(6)?,
        stability_after: row.get(7)?,
        created_at: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use super::*;
    use crate::library::SessionKind;

    const DAY: i64 = 86_400_000;

    struct Fixture {
        _dir: tempfile::TempDir,
        library: Library,
        subject: i64,
        hooks: i64,
    }

    fn fixture() -> Fixture {
        let (dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library.create_concept(area.id, "Hooks", "").unwrap();
        library
            .set_level(hooks.id, Level::new(3).unwrap(), "placed", None)
            .unwrap();
        Fixture {
            _dir: dir,
            library,
            subject: subject.id,
            hooks: hooks.id,
        }
    }

    #[test]
    fn rating_schedules_the_concept() {
        let mut f = fixture();
        let rated = f
            .library
            .rate_concept(f.hooks, None, Rating::Good, " explained it cold ")
            .unwrap();
        assert_eq!(rated.concept, "Hooks");
        assert_eq!(rated.review.reason, "explained it cold");
        assert_eq!(rated.review.stability_before, None);
        assert_eq!(
            (rated.review.proposed_rating, rated.review.rating),
            (Rating::Good, Rating::Good)
        );

        let concept = f.library.concept(f.hooks).unwrap();
        let memory = concept.memory.unwrap();
        assert_eq!(memory.stability, rated.review.stability_after);
        assert_eq!(concept.due_at, rated.due_at);
        assert!(concept.due_at.unwrap() > rated.review.created_at);
        assert!(concept.recall.unwrap() > 0.99);
    }

    #[test]
    fn a_later_rating_builds_on_the_earlier_one() {
        let mut f = fixture();
        let start = now_ms() - 20 * DAY;
        let first = f
            .library
            .rate_concept_at(f.hooks, None, Rating::Good, "x", start)
            .unwrap();
        let second = f
            .library
            .rate_concept_at(f.hooks, None, Rating::Good, "x", start + 10 * DAY)
            .unwrap();
        assert_eq!(
            second.review.stability_before,
            Some(first.review.stability_after)
        );
        assert!(second.review.stability_after > first.review.stability_after);
    }

    #[test]
    fn a_session_rates_a_concept_once() {
        let mut f = fixture();
        let session = f
            .library
            .create_session(f.subject, SessionKind::Check, &[f.hooks])
            .unwrap();
        f.library
            .rate_concept(f.hooks, Some(session.id), Rating::Hard, "nudged")
            .unwrap();
        let again = f
            .library
            .rate_concept(f.hooks, Some(session.id), Rating::Good, "x");
        assert!(
            matches!(&again, Err(Error::Invalid(m)) if m.contains("already rated Hard")),
            "{again:?}"
        );
        assert_eq!(f.library.reviews_in_session(session.id).unwrap().len(), 1);
    }

    #[test]
    fn refuses_unlearned_concepts_and_empty_reasons() {
        let mut f = fixture();
        f.library
            .set_level(f.hooks, Level::new(1).unwrap(), "forgot", None)
            .unwrap();
        assert!(matches!(
            f.library.rate_concept(f.hooks, None, Rating::Good, "x"),
            Err(Error::Invalid(m)) if m.contains("level 1")
        ));
        f.library
            .set_level(f.hooks, Level::new(2).unwrap(), "back", None)
            .unwrap();
        assert!(matches!(
            f.library.rate_concept(f.hooks, None, Rating::Good, " "),
            Err(Error::Invalid(_))
        ));
        assert!(f.library.concept(f.hooks).unwrap().memory.is_none());
    }

    #[test]
    fn overriding_reschedules_as_if_rated_that_way() {
        let mut f = fixture();
        let start = now_ms() - 30 * DAY;
        f.library
            .rate_concept_at(f.hooks, None, Rating::Good, "x", start)
            .unwrap();
        let latest = f
            .library
            .rate_concept_at(f.hooks, None, Rating::Good, "x", start + 8 * DAY)
            .unwrap();

        let changed = f
            .library
            .override_rating(latest.review.id, Rating::Again)
            .unwrap();
        assert_eq!(changed.review.proposed_rating, Rating::Good);
        assert_eq!(changed.review.rating, Rating::Again);

        // The same as rating it Again in the first place.
        let scheduler = f.library.scheduler().unwrap();
        let expected = scheduler
            .replay(&[(start, Rating::Good), (start + 8 * DAY, Rating::Again)])
            .unwrap()[1];
        let concept = f.library.concept(f.hooks).unwrap();
        assert_eq!(concept.memory, Some(expected.memory));
        assert_eq!(concept.due_at, Some(expected.due_at));
        assert_eq!(changed.review.stability_after, expected.memory.stability);
    }

    #[test]
    fn only_the_latest_rating_can_be_overridden() {
        let mut f = fixture();
        let start = now_ms() - 30 * DAY;
        let first = f
            .library
            .rate_concept_at(f.hooks, None, Rating::Good, "x", start)
            .unwrap();
        f.library
            .rate_concept_at(f.hooks, None, Rating::Good, "x", start + 8 * DAY)
            .unwrap();
        assert!(matches!(
            f.library.override_rating(first.review.id, Rating::Easy),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            f.library.override_rating(999, Rating::Easy),
            Err(Error::NotFound { .. })
        ));
    }
}
