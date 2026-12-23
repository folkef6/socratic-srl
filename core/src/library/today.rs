//! The overview (design.md §8.5, §12 "Overview"): the concepts due for a check, the
//! week ahead, a deep dive to suggest in each subject, and every subject's levels.
//!
//! Nothing here caps the day: everything due is offered, and every suggestion is a
//! nudge. The learner can skip a check, put it off until tomorrow, or start any session
//! at any time.

use std::collections::{HashMap, HashSet};

use rusqlite::params;
use serde::Serialize;

use super::structure::found;
use super::{Concept, Library, Subject, SubjectMap};
use crate::error::Result;
use crate::level::Level;
use crate::schedule::{Calendar, Rating};
use crate::time::now_ms;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Today {
    /// The concepts due for a check, by subject. In each subject the concepts least
    /// likely to be recalled come first, and the subject with the weakest one leads.
    /// Concepts in an unfinished session are left out: that session covers them.
    pub checks: Vec<SubjectChecks>,
    /// The concepts that would be due today but are put off until tomorrow, by subject,
    /// so that they can be brought back. Without those in an unfinished session, like
    /// `checks`.
    pub put_off: Vec<DueConcept>,
    /// The deep dive to do next in each subject that has one. None where the concept is
    /// due for a check today: the check covers it.
    pub suggestions: Vec<Suggestion>,
    /// Every subject with its concepts' levels, by name.
    pub subjects: Vec<SubjectProgress>,
    /// The next [`WEEK`] review days, today first, with the concepts due on each.
    /// Today's also holds the overdue ones.
    pub week: Vec<DueDay>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectChecks {
    pub subject: Subject,
    pub concepts: Vec<Concept>,
    /// Which of the concepts failed their latest check, in the same order.
    pub failed: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    pub subject: Subject,
    pub concept: Concept,
    pub why: SuggestionReason,
    /// Whether it builds on other concepts, all of them in place.
    pub knows_prerequisites: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionReason {
    /// Its latest check failed (design.md §8: "a failed check suggests a deep dive").
    FailedCheck,
    /// It is the next one below its area's target, going by what it builds on.
    NextUp,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectProgress {
    pub subject: Subject,
    /// Every concept, in map order.
    pub concepts: Vec<ConceptLevel>,
    /// Concepts at or above their area's target level.
    pub at_target: usize,
    /// Concepts due for a check today.
    pub due: usize,
    /// When the subject's next check falls due, if any concept is scheduled. In the
    /// past when something is overdue.
    pub next_due_at: Option<i64>,
    pub sessions: usize,
    pub last_session_at: Option<i64>,
}

/// A concept as the overview's table shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConceptLevel {
    pub id: i64,
    pub name: String,
    pub level: Level,
    /// Whether its check is due today, or overdue.
    pub due: bool,
}

/// A review day and the concepts due on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DueDay {
    pub starts_at: i64,
    pub concepts: Vec<DueConcept>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DueConcept {
    pub subject_id: i64,
    pub subject: String,
    pub concept_id: i64,
    pub concept: String,
}

/// How many review days the overview's schedule shows.
pub const WEEK: u64 = 7;

/// How many concepts a check covers when the learner asks for one with nothing due.
pub const EXTRA_CHECK: usize = 3;

/// The level a prerequisite needs before a concept built on it is suggested: "can do
/// with help". Prerequisites only order suggestions (design.md §13).
const PREREQUISITE_READY: u8 = 3;

impl Library {
    pub fn today(&self) -> Result<Today> {
        self.today_at(now_ms())
    }

    /// The concepts a check session in a subject covers: its share of
    /// [`Today::checks`]. When nothing is due, a check can still be had: it covers the
    /// [`EXTRA_CHECK`] concepts the learner is least likely to recall now, from those at
    /// [`Level::SCHEDULED_FROM`] or above. Concepts put off are left out of it, unless
    /// there are no others. Empty when there is nothing learned to check.
    pub fn check_focus(&self, subject_id: i64) -> Result<Vec<i64>> {
        let today = self.today()?;
        let due = today
            .checks
            .into_iter()
            .find(|checks| checks.subject.id == subject_id)
            .map(|checks| checks.concepts.iter().map(|c| c.id).collect::<Vec<_>>())
            .unwrap_or_default();
        if !due.is_empty() {
            return Ok(due);
        }

        let busy = self.concepts_in_unended_sessions()?;
        let map = self.subject_map(subject_id)?;
        let (put_off, others): (Vec<&Concept>, Vec<&Concept>) = concepts_of(&map)
            .filter(|c| c.level >= Level::SCHEDULED_FROM && !busy.contains(&c.id))
            .partition(|c| today.put_off.iter().any(|p| p.concept_id == c.id));
        let mut learned = if others.is_empty() { put_off } else { others };
        // A concept never rated has no recall yet and comes first: it should be scheduled.
        learned.sort_by(|a, b| recall(a).total_cmp(&recall(b)).then(a.id.cmp(&b.id)));
        Ok(learned.iter().take(EXTRA_CHECK).map(|c| c.id).collect())
    }

    /// Puts concepts' checks off until tomorrow's review day. Not a review: their
    /// ratings, memory states and due dates stay as they are.
    pub fn put_off(&mut self, concept_ids: &[i64]) -> Result<()> {
        self.put_off_at(concept_ids, now_ms())
    }

    pub(crate) fn put_off_at(&mut self, concept_ids: &[i64], now: i64) -> Result<()> {
        let tomorrow = self.scheduler()?.calendar().day_end(now);
        self.set_put_off_until(concept_ids, Some(tomorrow))
    }

    /// Undoes [`Library::put_off`]: the concepts are due again when their ratings say.
    pub fn bring_back(&mut self, concept_ids: &[i64]) -> Result<()> {
        self.set_put_off_until(concept_ids, None)
    }

    fn set_put_off_until(&mut self, concept_ids: &[i64], until: Option<i64>) -> Result<()> {
        let tx = self.conn.transaction()?;
        for &id in concept_ids {
            let changed = tx.execute(
                "UPDATE concepts SET put_off_until = ?1 WHERE id = ?2",
                params![until, id],
            )?;
            found(changed, "concept", id)?;
        }
        Ok(tx.commit()?)
    }

    pub(crate) fn today_at(&self, now: i64) -> Result<Today> {
        let calendar = *self.scheduler()?.calendar();
        let (day_start, day_end) = (calendar.day_start(now), calendar.day_end(now));

        let maps: Vec<SubjectMap> = self
            .subjects()?
            .into_iter()
            .map(|s| self.subject_map(s.id))
            .collect::<Result<_>>()?;
        let busy = self.concepts_in_unended_sessions()?;
        let dived_today = self.concepts_dived_since(day_start)?;
        let latest_ratings = self.latest_ratings()?;
        let sessions = self.session_starts()?;

        let mut checks: Vec<SubjectChecks> = maps
            .iter()
            .filter_map(|map| {
                let mut concepts: Vec<Concept> = concepts_of(map)
                    .filter(|c| due_before(c, day_end) && !busy.contains(&c.id))
                    .cloned()
                    .collect();
                concepts.sort_by(|a, b| recall(a).total_cmp(&recall(b)).then(a.id.cmp(&b.id)));
                let failed = concepts
                    .iter()
                    .map(|c| c.id)
                    .filter(|id| latest_ratings.get(id) == Some(&Rating::Again))
                    .collect();
                (!concepts.is_empty()).then(|| SubjectChecks {
                    subject: map.subject.clone(),
                    concepts,
                    failed,
                })
            })
            .collect();
        checks.sort_by(|a, b| {
            recall(&a.concepts[0])
                .total_cmp(&recall(&b.concepts[0]))
                .then(a.subject.id.cmp(&b.subject.id))
        });

        let put_off: Vec<DueConcept> = maps
            .iter()
            .flat_map(|map| concepts_of(map).map(move |c| (map, c)))
            .filter(|(_, c)| put_off_past(c, day_end) && !busy.contains(&c.id))
            .map(|(map, c)| due_concept(map, c))
            .collect();

        let excluded: HashSet<i64> = busy
            .into_iter()
            .chain(dived_today)
            .chain(put_off.iter().map(|c| c.concept_id))
            .collect();
        let suggestions = maps
            .iter()
            .filter_map(|map| suggest(map, day_end, &excluded, &latest_ratings))
            .collect();
        let subjects = maps
            .iter()
            .map(|map| {
                let started: Vec<i64> = sessions
                    .iter()
                    .filter(|(subject, _)| *subject == map.subject.id)
                    .map(|&(_, at)| at)
                    .collect();
                progress(map, day_end, &started)
            })
            .collect();

        Ok(Today {
            checks,
            put_off,
            suggestions,
            subjects,
            week: week(&maps, &calendar, now),
        })
    }

    fn concepts_in_unended_sessions(&self) -> Result<HashSet<i64>> {
        self.concept_ids(
            "SELECT f.concept_id FROM session_focus f JOIN sessions s ON s.id = f.session_id
             WHERE s.status = 'active'",
            [],
        )
    }

    fn concepts_dived_since(&self, since: i64) -> Result<HashSet<i64>> {
        self.concept_ids(
            "SELECT f.concept_id FROM session_focus f JOIN sessions s ON s.id = f.session_id
             WHERE s.kind = 'deep_dive' AND s.started_at >= ?1",
            [since],
        )
    }

    /// Every session's subject and start, oldest first.
    fn session_starts(&self) -> Result<Vec<(i64, i64)>> {
        let starts = self
            .conn
            .prepare("SELECT subject_id, started_at FROM sessions ORDER BY started_at, id")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(starts)
    }

    /// Each rated concept's latest rating.
    fn latest_ratings(&self) -> Result<HashMap<i64, Rating>> {
        let mut stmt = self
            .conn
            .prepare("SELECT concept_id, rating FROM reviews ORDER BY created_at, id")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut latest = HashMap::new();
        for row in rows {
            let (concept, rating) = row?;
            if let Some(rating) = Rating::parse(&rating) {
                latest.insert(concept, rating);
            }
        }
        Ok(latest)
    }

    fn concept_ids<P: rusqlite::Params>(&self, sql: &str, params: P) -> Result<HashSet<i64>> {
        let ids = self
            .conn
            .prepare(sql)?
            .query_map(params, |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }
}

/// A subject's concepts in map order: areas by position, then concepts by position.
fn concepts_of(map: &SubjectMap) -> impl Iterator<Item = &Concept> {
    map.areas.iter().flat_map(|a| &a.concepts)
}

/// A concept's recall; 0 for one that isn't scheduled, so it sorts first.
fn recall(concept: &Concept) -> f32 {
    concept.recall.unwrap_or(0.0)
}

/// Whether a concept's next check falls before a moment.
fn due_before(concept: &Concept, end: i64) -> bool {
    concept.next_check_at.is_some_and(|at| at < end)
}

/// Whether a concept would be due before a moment, had its check not been put off.
fn put_off_past(concept: &Concept, end: i64) -> bool {
    concept.due_at.is_some_and(|due| due < end) && !due_before(concept, end)
}

fn due_concept(map: &SubjectMap, concept: &Concept) -> DueConcept {
    DueConcept {
        subject_id: map.subject.id,
        subject: map.subject.name.clone(),
        concept_id: concept.id,
        concept: concept.name.clone(),
    }
}

/// The concepts due on each of the next [`WEEK`] review days, in map order.
fn week(maps: &[SubjectMap], calendar: &Calendar, now: i64) -> Vec<DueDay> {
    let mut days: Vec<DueDay> = (0..WEEK)
        .map(|i| DueDay {
            starts_at: calendar.add_days(now, i),
            concepts: Vec::new(),
        })
        .collect();
    for map in maps {
        for concept in concepts_of(map) {
            let Some(at) = concept.next_check_at else {
                continue;
            };
            // Overdue concepts belong to today.
            let day = calendar.days_between(now, at) as usize;
            if let Some(day) = days.get_mut(day) {
                day.concepts.push(due_concept(map, concept));
            }
        }
    }
    days
}

/// The concept to deep-dive into next in a subject: one whose latest check failed, or
/// else the first below its area's target, in map order, with those whose prerequisites
/// are in place ahead of the rest. `None` when that concept is due for a check today:
/// the check covers it.
fn suggest(
    map: &SubjectMap,
    day_end: i64,
    excluded: &HashSet<i64>,
    latest_ratings: &HashMap<i64, Rating>,
) -> Option<Suggestion> {
    let levels: HashMap<i64, Level> = concepts_of(map).map(|c| (c.id, c.level)).collect();
    let prerequisites = |concept: &Concept| {
        let id = concept.id;
        map.prerequisites.iter().filter(move |e| e.child_id == id)
    };
    let unready_prerequisites = |concept: &Concept| {
        prerequisites(concept)
            .filter(|edge| {
                levels
                    .get(&edge.parent_id)
                    .is_some_and(|l| l.value() < PREREQUISITE_READY)
            })
            .count()
    };

    let candidates = map.areas.iter().flat_map(|a| {
        a.concepts
            .iter()
            .filter(move |c| c.level < a.area.target_level)
            .filter(|c| !excluded.contains(&c.id))
    });
    let (concept, why) = candidates
        .map(|c| {
            let why = match latest_ratings.get(&c.id) {
                Some(Rating::Again) => SuggestionReason::FailedCheck,
                _ => SuggestionReason::NextUp,
            };
            (c, why)
        })
        .enumerate()
        .min_by_key(|(order, (c, why))| {
            (
                *why != SuggestionReason::FailedCheck,
                unready_prerequisites(c),
                *order,
            )
        })
        .map(|(_, pair)| pair)
        .filter(|(concept, _)| !due_before(concept, day_end))?;

    Some(Suggestion {
        subject: map.subject.clone(),
        concept: concept.clone(),
        why,
        knows_prerequisites: prerequisites(concept).count() > 0
            && unready_prerequisites(concept) == 0,
    })
}

fn progress(map: &SubjectMap, day_end: i64, session_starts: &[i64]) -> SubjectProgress {
    let mut progress = SubjectProgress {
        subject: map.subject.clone(),
        concepts: Vec::new(),
        at_target: 0,
        due: 0,
        next_due_at: None,
        sessions: session_starts.len(),
        last_session_at: session_starts.iter().copied().max(),
    };
    for area in &map.areas {
        for concept in &area.concepts {
            let due = due_before(concept, day_end);
            progress.concepts.push(ConceptLevel {
                id: concept.id,
                name: concept.name.clone(),
                level: concept.level,
                due,
            });
            progress.at_target += usize::from(concept.level >= area.area.target_level);
            progress.due += usize::from(due);
            if let Some(at) = concept.next_check_at {
                progress.next_due_at = Some(progress.next_due_at.map_or(at, |next| next.min(at)));
            }
        }
    }
    progress
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use super::*;
    use crate::error::Error;
    use crate::library::SessionKind;

    const DAY: i64 = 86_400_000;

    struct Fixture {
        _dir: tempfile::TempDir,
        library: Library,
        subject: i64,
        concepts: Vec<i64>,
    }

    /// A subject with one area (target 4) and `n` concepts at level 3.
    fn fixture(n: usize) -> Fixture {
        let (dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let concepts = (0..n)
            .map(|i| {
                let c = library
                    .create_concept(area.id, &format!("Concept {i}"), "")
                    .unwrap();
                library
                    .set_level(c.id, Level::new(3).unwrap(), "placed", None)
                    .unwrap();
                c.id
            })
            .collect();
        Fixture {
            _dir: dir,
            library,
            subject: subject.id,
            concepts,
        }
    }

    /// Rates every concept Good long enough ago that they are all due now.
    fn make_due(f: &mut Fixture) {
        let long_ago = now_ms() - 400 * DAY;
        for &id in &f.concepts {
            f.library
                .rate_concept_at(id, None, Rating::Good, "x", long_ago)
                .unwrap();
        }
    }

    #[test]
    fn everything_due_is_offered_weakest_first() {
        let mut f = fixture(5);
        make_due(&mut f);
        let today = f.library.today().unwrap();
        assert_eq!(today.checks.len(), 1);
        let offered = &today.checks[0].concepts;
        assert_eq!(offered.len(), 5);
        assert!(offered.windows(2).all(|w| w[0].recall <= w[1].recall));
        assert_eq!(today.subjects[0].due, 5);
        assert_eq!(f.library.check_focus(f.subject).unwrap().len(), 5);
    }

    #[test]
    fn with_nothing_due_a_check_takes_the_weakest_learned_concepts() {
        let mut f = fixture(5);
        let now = now_ms();
        // Rated at different times, so recall differs: the oldest rating is the weakest.
        for (i, &id) in f.concepts.iter().enumerate() {
            f.library
                .rate_concept_at(id, None, Rating::Good, "x", now - (i as i64 + 1) * DAY)
                .unwrap();
        }
        f.library
            .set_level(f.concepts[0], Level::new(1).unwrap(), "forgot", None)
            .unwrap();
        assert!(f.library.today().unwrap().checks.is_empty());

        let focus = f.library.check_focus(f.subject).unwrap();
        assert_eq!(focus, vec![f.concepts[4], f.concepts[3], f.concepts[2]]);
    }

    #[test]
    fn nothing_learned_means_nothing_to_check() {
        let mut f = fixture(2);
        for &id in &f.concepts {
            f.library
                .set_level(id, Level::new(1).unwrap(), "unsure", None)
                .unwrap();
        }
        assert!(f.library.check_focus(f.subject).unwrap().is_empty());
    }

    #[test]
    fn a_session_in_progress_keeps_its_concepts() {
        let mut f = fixture(3);
        make_due(&mut f);
        let focus = f.library.check_focus(f.subject).unwrap();
        f.library
            .create_session(f.subject, SessionKind::Check, &focus[..2])
            .unwrap();
        let today = f.library.today().unwrap();
        let offered: Vec<i64> = today.checks[0].concepts.iter().map(|c| c.id).collect();
        assert_eq!(offered, vec![focus[2]]);
    }

    #[test]
    fn concepts_not_yet_due_are_not_offered() {
        let mut f = fixture(1);
        f.library
            .rate_concept(f.concepts[0], None, Rating::Good, "x")
            .unwrap();
        let today = f.library.today().unwrap();
        assert!(today.checks.is_empty());
        let next = f.library.concept(f.concepts[0]).unwrap().due_at.unwrap();
        assert_eq!(today.subjects[0].next_due_at, Some(next));
    }

    #[test]
    fn the_week_lists_what_falls_due_each_day() {
        let mut f = fixture(3);
        let now = now_ms();
        // Overdue, due today, and rated just now (due in a few days at the earliest).
        f.library
            .rate_concept_at(f.concepts[0], None, Rating::Good, "x", now - 400 * DAY)
            .unwrap();
        f.library
            .rate_concept_at(f.concepts[1], None, Rating::Again, "x", now - DAY)
            .unwrap();
        f.library
            .rate_concept_at(f.concepts[2], None, Rating::Again, "x", now)
            .unwrap();

        let today = f.library.today_at(now).unwrap();
        assert_eq!(today.week.len(), WEEK as usize);
        let on_day = |i: usize| -> Vec<i64> {
            today.week[i]
                .concepts
                .iter()
                .map(|c| c.concept_id)
                .collect()
        };
        assert_eq!(on_day(0), vec![f.concepts[0], f.concepts[1]]);
        assert_eq!(on_day(1), vec![f.concepts[2]]);
        assert!(
            today
                .week
                .windows(2)
                .all(|w| w[0].starts_at < w[1].starts_at)
        );
    }

    #[test]
    fn a_failed_check_is_suggested_first() {
        let mut f = fixture(3);
        let (first, failed) = (f.concepts[0], f.concepts[2]);
        assert_eq!(f.library.today().unwrap().suggestions[0].concept.id, first);

        f.library
            .rate_concept(failed, None, Rating::Again, "lost it")
            .unwrap();
        let suggestion = &f.library.today().unwrap().suggestions[0];
        assert_eq!(suggestion.concept.id, failed);
        assert_eq!(suggestion.why, SuggestionReason::FailedCheck);
    }

    #[test]
    fn suggestions_wait_for_prerequisites_and_skip_todays_dives() {
        let mut f = fixture(2);
        let (base, built) = (f.concepts[0], f.concepts[1]);
        f.library.add_prerequisite(built, base).unwrap();
        f.library
            .set_level(built, Level::new(1).unwrap(), "unsure", None)
            .unwrap();
        // `base` builds on `built`, which isn't ready: `built` comes first.
        let today = f.library.today().unwrap();
        assert_eq!(today.suggestions[0].concept.id, built);
        assert_eq!(today.suggestions[0].why, SuggestionReason::NextUp);

        f.library
            .create_session(f.subject, SessionKind::DeepDive, &[built])
            .unwrap();
        let today = f.library.today().unwrap();
        assert_eq!(today.suggestions[0].concept.id, base);
    }

    #[test]
    fn a_failed_concept_is_suggested_until_its_check_is_due() {
        let mut f = fixture(2);
        let failed = f.concepts[1];
        let now = now_ms();
        // A concept known for a while, so that failing it leaves a gap of some days.
        f.library
            .rate_concept_at(failed, None, Rating::Good, "x", now - 80 * DAY)
            .unwrap();
        f.library
            .rate_concept_at(failed, None, Rating::Good, "x", now - 70 * DAY)
            .unwrap();
        f.library
            .rate_concept_at(failed, None, Rating::Again, "lost it", now)
            .unwrap();
        let due = f.library.concept(failed).unwrap().due_at.unwrap();
        let suggested = |at: i64| f.library.today_at(at).unwrap().suggestions;

        assert!(due > now + 2 * DAY);
        for at in [now, due - 1] {
            assert_eq!(suggested(at)[0].concept.id, failed);
            assert_eq!(suggested(at)[0].why, SuggestionReason::FailedCheck);
        }
        // Then the check covers it, and nothing takes its place.
        assert!(suggested(due).is_empty());
        let checks = f.library.today_at(due).unwrap().checks;
        assert_eq!(checks[0].failed, vec![failed]);
    }

    #[test]
    fn a_concept_due_today_is_not_suggested_for_a_deep_dive() {
        let mut f = fixture(2);
        f.library
            .rate_concept_at(f.concepts[0], None, Rating::Good, "x", now_ms() - 400 * DAY)
            .unwrap();
        // The next below its target, but its check comes first.
        assert!(f.library.today().unwrap().suggestions.is_empty());
    }

    #[test]
    fn a_concept_put_off_makes_way_for_the_next_suggestion() {
        let mut f = fixture(2);
        let (failed, next) = (f.concepts[0], f.concepts[1]);
        f.library
            .rate_concept_at(failed, None, Rating::Again, "x", now_ms() - 400 * DAY)
            .unwrap();
        f.library.put_off(&[failed]).unwrap();
        let suggestions = f.library.today().unwrap().suggestions;
        assert_eq!(suggestions[0].concept.id, next);
        assert_eq!(suggestions[0].why, SuggestionReason::NextUp);
    }

    #[test]
    fn checks_say_which_concepts_failed_their_latest_check() {
        let mut f = fixture(3);
        make_due(&mut f);
        let now = now_ms();
        let [failed, recovered, _] = f.concepts[..] else {
            unreachable!()
        };
        for (id, rating, ago) in [
            (failed, Rating::Again, 300),
            (recovered, Rating::Again, 300),
            (recovered, Rating::Good, 290),
        ] {
            f.library
                .rate_concept_at(id, None, rating, "x", now - ago * DAY)
                .unwrap();
        }
        let checks = &f.library.today().unwrap().checks[0];
        assert_eq!(checks.concepts.len(), 3);
        assert_eq!(checks.failed, vec![failed]);
    }

    #[test]
    fn a_suggestion_says_whether_what_it_builds_on_is_known() {
        let mut f = fixture(2);
        let (base, built) = (f.concepts[0], f.concepts[1]);
        let suggestion = |f: &Fixture| f.library.today().unwrap().suggestions.remove(0);
        // `base` builds on nothing, so there is nothing to say about it.
        assert_eq!(suggestion(&f).concept.id, base);
        assert!(!suggestion(&f).knows_prerequisites);

        // At its target, `base` leaves `built` as the next, with `base` in place.
        f.library.add_prerequisite(base, built).unwrap();
        f.library
            .set_level(base, Level::MAX, "mastered", None)
            .unwrap();
        assert_eq!(suggestion(&f).concept.id, built);
        assert!(suggestion(&f).knows_prerequisites);
    }

    #[test]
    fn a_suggestion_can_build_on_something_not_known_yet() {
        let mut f = fixture(2);
        let (base, built) = (f.concepts[0], f.concepts[1]);
        f.library.add_prerequisite(base, built).unwrap();
        f.library
            .set_level(base, Level::new(2).unwrap(), "shaky", None)
            .unwrap();
        // `base` had its deep dive today, so only `built` is left to suggest.
        f.library
            .create_session(f.subject, SessionKind::DeepDive, &[base])
            .unwrap();
        let suggestion = &f.library.today().unwrap().suggestions[0];
        assert_eq!(suggestion.concept.id, built);
        assert!(!suggestion.knows_prerequisites);
    }

    #[test]
    fn a_subject_lists_its_concepts_with_levels_and_whether_they_are_due() {
        let mut f = fixture(2);
        f.library
            .set_level(f.concepts[0], Level::MAX, "mastered", None)
            .unwrap();
        f.library
            .rate_concept_at(f.concepts[1], None, Rating::Good, "x", now_ms() - 400 * DAY)
            .unwrap();
        let subject = &f.library.today().unwrap().subjects[0];
        let concept = |index: usize, level: Level, due: bool| ConceptLevel {
            id: f.concepts[index],
            name: format!("Concept {index}"),
            level,
            due,
        };
        assert_eq!(
            subject.concepts,
            vec![
                concept(0, Level::MAX, false),
                concept(1, Level::new(3).unwrap(), true),
            ]
        );
        assert_eq!((subject.at_target, subject.due), (1, 1));
    }

    fn checked_ids(today: &Today) -> Vec<i64> {
        let concepts = today.checks.iter().flat_map(|c| &c.concepts);
        concepts.map(|c| c.id).collect()
    }

    fn put_off_ids(today: &Today) -> Vec<i64> {
        today.put_off.iter().map(|c| c.concept_id).collect()
    }

    #[test]
    fn a_concept_put_off_is_due_again_tomorrow_with_its_schedule_unchanged() {
        let mut f = fixture(2);
        make_due(&mut f);
        let (off, other) = (f.concepts[0], f.concepts[1]);
        let before = f.library.concept(off).unwrap();
        let now = now_ms();
        let tomorrow = f.library.scheduler().unwrap().calendar().day_end(now);

        f.library.put_off_at(&[off], now).unwrap();
        let today = f.library.today_at(now).unwrap();
        assert_eq!(checked_ids(&today), vec![other]);
        assert_eq!(put_off_ids(&today), vec![off]);
        assert_eq!(today.subjects[0].due, 1);
        assert!(!today.subjects[0].concepts[0].due);
        let on_day = |i: usize| today.week[i].concepts.iter().map(|c| c.concept_id);
        assert_eq!(on_day(0).collect::<Vec<_>>(), vec![other]);
        assert_eq!(on_day(1).collect::<Vec<_>>(), vec![off]);

        // Putting it off isn't a review: nothing the ratings decide has moved.
        let after = f.library.concept(off).unwrap();
        assert_eq!((after.memory, after.due_at), (before.memory, before.due_at));
        assert_eq!(after.next_check_at, Some(tomorrow));
        assert_eq!(f.library.reviews_of(off).unwrap().len(), 1);

        let next_day = f.library.today_at(tomorrow).unwrap();
        assert_eq!(checked_ids(&next_day).len(), 2);
        assert!(next_day.put_off.is_empty());
        assert_eq!(next_day.subjects[0].due, 2);
    }

    #[test]
    fn a_subject_put_off_whole_has_its_next_check_tomorrow() {
        let mut f = fixture(2);
        make_due(&mut f);
        let now = now_ms();
        f.library.put_off_at(&f.concepts, now).unwrap();
        let today = f.library.today_at(now).unwrap();
        assert!(today.checks.is_empty());
        let tomorrow = f.library.scheduler().unwrap().calendar().day_end(now);
        assert_eq!(today.subjects[0].next_due_at, Some(tomorrow));
    }

    #[test]
    fn a_concept_brought_back_is_due_again_today() {
        let mut f = fixture(2);
        make_due(&mut f);
        let before = f.library.today().unwrap().checks;
        f.library.put_off(&f.concepts).unwrap();
        f.library.bring_back(&f.concepts).unwrap();

        let today = f.library.today().unwrap();
        assert!(today.put_off.is_empty());
        assert_eq!(checked_ids(&today).len(), before[0].concepts.len());
        let concept = f.library.concept(f.concepts[0]).unwrap();
        assert_eq!(concept.next_check_at, concept.due_at);
    }

    #[test]
    fn a_rating_settles_a_check_put_off() {
        let mut f = fixture(1);
        make_due(&mut f);
        f.library.put_off(&f.concepts).unwrap();
        // Checked after all, the same day.
        let rated = f
            .library
            .rate_concept(f.concepts[0], None, Rating::Good, "x")
            .unwrap();
        assert!(f.library.today().unwrap().put_off.is_empty());
        let concept = f.library.concept(f.concepts[0]).unwrap();
        assert_eq!(concept.next_check_at, rated.due_at);
    }

    #[test]
    fn putting_off_an_unknown_concept_changes_nothing() {
        let mut f = fixture(1);
        make_due(&mut f);
        let result = f.library.put_off(&[f.concepts[0], 999]);
        assert!(matches!(result, Err(Error::NotFound { id: 999, .. })));
        assert!(f.library.today().unwrap().put_off.is_empty());
    }

    #[test]
    fn a_check_with_the_due_ones_put_off_takes_the_others() {
        let mut f = fixture(3);
        let now = now_ms();
        for &id in &f.concepts[..2] {
            f.library
                .rate_concept_at(id, None, Rating::Good, "x", now - 400 * DAY)
                .unwrap();
        }
        f.library
            .rate_concept(f.concepts[2], None, Rating::Good, "x")
            .unwrap();
        f.library.put_off(&f.concepts[..2]).unwrap();
        // The two put off are the weakest, but the learner just said "not today".
        let focus = f.library.check_focus(f.subject).unwrap();
        assert_eq!(focus, vec![f.concepts[2]]);

        // Nothing else to check: asking for a check then means these.
        f.library
            .set_level(f.concepts[2], Level::new(1).unwrap(), "forgot", None)
            .unwrap();
        let focus = f.library.check_focus(f.subject).unwrap();
        assert_eq!(focus, f.concepts[..2]);
    }
}
