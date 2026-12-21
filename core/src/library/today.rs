//! The overview (design.md §8.5, §12 "Overview"): the concepts due for a check, the
//! week ahead, a deep dive to suggest in each subject, and how far each subject is.
//!
//! Nothing here caps the day: everything due is offered, and every suggestion is a
//! nudge. The learner can skip a check or start any session at any time.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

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
    /// The deep dive to do next in each subject that has one.
    pub suggestions: Vec<Suggestion>,
    /// Every subject with how far along it is, by name.
    pub subjects: Vec<SubjectProgress>,
    /// The next [`WEEK`] review days, today first, with the concepts due on each.
    /// Today's also holds the overdue ones.
    pub week: Vec<DueDay>,
    /// Review days in a row with a session, up to today. Today counts once it has a
    /// session, and doesn't break the streak before then.
    pub streak: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectChecks {
    pub subject: Subject,
    pub concepts: Vec<Concept>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    pub subject: Subject,
    pub concept: Concept,
    pub why: SuggestionReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionReason {
    /// Its latest check failed (design.md §8: "a failed check suggests a deep dive").
    FailedCheck,
    /// It is below its area's target, and what it builds on is in place.
    NextUp,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubjectProgress {
    pub subject: Subject,
    pub concepts: usize,
    /// Concepts at or above their area's target level.
    pub at_target: usize,
    /// How far the levels are towards the targets, from 0 to 1: each concept counts its
    /// level up to its target.
    pub progress: f32,
    /// Every concept's level, in map order.
    pub levels: Vec<Level>,
    /// Concepts due for a check today.
    pub due: usize,
    /// When the subject's next check falls due, if any concept is scheduled. In the
    /// past when something is overdue.
    pub next_due_at: Option<i64>,
    pub sessions: usize,
    pub last_session_at: Option<i64>,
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
    /// [`Level::SCHEDULED_FROM`] or above. Empty when there is nothing learned to check.
    pub fn check_focus(&self, subject_id: i64) -> Result<Vec<i64>> {
        let due = self
            .today()?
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
        let mut learned: Vec<&Concept> = concepts_of(&map)
            .filter(|c| c.level >= Level::SCHEDULED_FROM && !busy.contains(&c.id))
            .collect();
        // A concept never rated has no recall yet and comes first: it should be scheduled.
        learned.sort_by(|a, b| recall(a).total_cmp(&recall(b)).then(a.id.cmp(&b.id)));
        Ok(learned.iter().take(EXTRA_CHECK).map(|c| c.id).collect())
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
                    .filter(|c| c.due_at.is_some_and(|due| due < day_end))
                    .filter(|c| !busy.contains(&c.id))
                    .cloned()
                    .collect();
                concepts.sort_by(|a, b| recall(a).total_cmp(&recall(b)).then(a.id.cmp(&b.id)));
                (!concepts.is_empty()).then(|| SubjectChecks {
                    subject: map.subject.clone(),
                    concepts,
                })
            })
            .collect();
        checks.sort_by(|a, b| {
            recall(&a.concepts[0])
                .total_cmp(&recall(&b.concepts[0]))
                .then(a.subject.id.cmp(&b.subject.id))
        });

        let excluded: HashSet<i64> = busy.union(&dived_today).copied().collect();
        let suggestions = maps
            .iter()
            .filter_map(|map| suggest(map, &excluded, &latest_ratings))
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
        let starts: Vec<i64> = sessions.iter().map(|&(_, at)| at).collect();

        Ok(Today {
            checks,
            suggestions,
            subjects,
            week: week(&maps, &calendar, now),
            streak: streak(&starts, &calendar, now),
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
            let Some(due) = concept.due_at else { continue };
            // Overdue concepts belong to today.
            let day = calendar.days_between(now, due) as usize;
            if let Some(day) = days.get_mut(day) {
                day.concepts.push(DueConcept {
                    subject_id: map.subject.id,
                    subject: map.subject.name.clone(),
                    concept_id: concept.id,
                    concept: concept.name.clone(),
                });
            }
        }
    }
    days
}

/// Review days in a row with a session, counting back from today, or from yesterday
/// while today has none yet.
fn streak(session_starts: &[i64], calendar: &Calendar, now: i64) -> u32 {
    let days: HashSet<u32> = session_starts
        .iter()
        .filter(|&&at| at <= now)
        .map(|&at| calendar.days_between(at, now))
        .collect();
    let first = if days.contains(&0) { 0 } else { 1 };
    (first..).take_while(|ago| days.contains(ago)).count() as u32
}

/// The concept to deep-dive into next in a subject: one whose latest check failed, or
/// else the first below its area's target whose prerequisites are in place, in map order.
fn suggest(
    map: &SubjectMap,
    excluded: &HashSet<i64>,
    latest_ratings: &HashMap<i64, Rating>,
) -> Option<Suggestion> {
    let levels: HashMap<i64, Level> = concepts_of(map).map(|c| (c.id, c.level)).collect();
    let unready_prerequisites = |concept: &Concept| {
        map.prerequisites
            .iter()
            .filter(|edge| edge.child_id == concept.id)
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
        .map(|(_, pair)| pair)?;

    Some(Suggestion {
        subject: map.subject.clone(),
        concept: concept.clone(),
        why,
    })
}

fn progress(map: &SubjectMap, day_end: i64, session_starts: &[i64]) -> SubjectProgress {
    let mut progress = SubjectProgress {
        subject: map.subject.clone(),
        concepts: 0,
        at_target: 0,
        progress: 0.0,
        levels: Vec::new(),
        due: 0,
        next_due_at: None,
        sessions: session_starts.len(),
        last_session_at: session_starts.iter().copied().max(),
    };
    let (mut reached, mut wanted) = (0u32, 0u32);
    for area in &map.areas {
        let target = area.area.target_level.value();
        for concept in &area.concepts {
            progress.concepts += 1;
            progress.levels.push(concept.level);
            let level = concept.level.value();
            if level >= target {
                progress.at_target += 1;
            }
            reached += u32::from(level.min(target));
            wanted += u32::from(target);
            if let Some(due) = concept.due_at {
                if due < day_end {
                    progress.due += 1;
                }
                progress.next_due_at = Some(progress.next_due_at.map_or(due, |next| next.min(due)));
            }
        }
    }
    if wanted > 0 {
        progress.progress = reached as f32 / wanted as f32;
    }
    progress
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
    fn the_streak_counts_days_in_a_row_with_a_session() {
        let calendar = Calendar::fixed(0);
        let now = calendar.day_start(10 * DAY) + 12 * 3_600_000;
        let days_ago = |n: i64| now - n * DAY;
        assert_eq!(streak(&[], &calendar, now), 0);
        // Today hasn't had a session yet: the run up to yesterday still counts.
        assert_eq!(
            streak(&[days_ago(3), days_ago(2), days_ago(1)], &calendar, now),
            3
        );
        assert_eq!(streak(&[days_ago(2), days_ago(1), now], &calendar, now), 3);
        // A missed day ends it.
        assert_eq!(
            streak(&[days_ago(4), days_ago(2), days_ago(1)], &calendar, now),
            2
        );
        assert_eq!(streak(&[days_ago(2)], &calendar, now), 0);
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
    fn progress_counts_levels_up_to_the_target() {
        let mut f = fixture(2);
        f.library
            .set_level(f.concepts[0], Level::MAX, "mastered", None)
            .unwrap();
        let progress = &f.library.today().unwrap().subjects[0];
        assert_eq!((progress.concepts, progress.at_target), (2, 1));
        assert_eq!(progress.levels, vec![Level::MAX, Level::new(3).unwrap()]);
        // (4 + 3) of (4 + 4): level 5 counts as the target, 4.
        assert!((progress.progress - 7.0 / 8.0).abs() < 1e-6);
    }
}
