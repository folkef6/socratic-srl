//! The day's work (design.md §3 "Daily load", §12 "Home"): the due concepts to check,
//! within the daily budget, and a deep dive to suggest in each subject.
//!
//! The budget shapes what the app offers, not what the learner may do: a deep dive can
//! be started from a subject's page at any time.

use std::collections::{HashMap, HashSet};

use rusqlite::params;
use serde::Serialize;

use super::{Concept, Library, Subject, SubjectMap};
use crate::error::Result;
use crate::level::Level;
use crate::schedule::Rating;
use crate::time::now_ms;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Today {
    /// The concepts to check today, by subject, within what is left of the budget. In
    /// each subject the concepts least likely to be recalled come first.
    pub checks: Vec<SubjectChecks>,
    pub checks_per_day: u32,
    /// Concepts checked today, or waiting in an unfinished check session.
    pub checks_used: u32,
    /// Due concepts that today's budget has no room for. They wait for a later day.
    pub over_budget: usize,
    pub deep_dives_per_day: u32,
    /// Deep dives started today.
    pub deep_dives_started: u32,
    /// The deep dive to do next in each subject that has one.
    pub suggestions: Vec<Suggestion>,
    /// Every subject with how far along it is, by name.
    pub subjects: Vec<SubjectProgress>,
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
    /// Concepts due for a check today, whatever the budget.
    pub due: usize,
}

/// The level a prerequisite needs before a concept built on it is suggested: "can do
/// with help". Prerequisites only order suggestions (design.md §13).
const PREREQUISITE_READY: u8 = 3;

impl Library {
    pub fn today(&self) -> Result<Today> {
        self.today_at(now_ms())
    }

    /// The concepts a check session in a subject would cover today: its share of
    /// [`Today::checks`]. Empty when nothing is due or the budget is used up.
    pub fn check_focus(&self, subject_id: i64) -> Result<Vec<i64>> {
        Ok(self
            .today()?
            .checks
            .into_iter()
            .find(|checks| checks.subject.id == subject_id)
            .map(|checks| checks.concepts.iter().map(|c| c.id).collect())
            .unwrap_or_default())
    }

    pub(crate) fn today_at(&self, now: i64) -> Result<Today> {
        let settings = self.settings()?;
        let calendar = *self.scheduler()?.calendar();
        let (day_start, day_end) = (calendar.day_start(now), calendar.day_end(now));

        let maps: Vec<SubjectMap> = self
            .subjects()?
            .into_iter()
            .map(|s| self.subject_map(s.id))
            .collect::<Result<_>>()?;
        let busy = self.concepts_in_unended_sessions()?;
        let checking = self.concepts_in_unended_checks()?;
        let checked_today = self.concepts_checked_since(day_start)?;
        let dived_today = self.concepts_dived_since(day_start)?;
        let latest_ratings = self.latest_ratings()?;

        // The budget counts each concept once, whether it was checked today or is
        // waiting in an unfinished check.
        let checks_used = checked_today.union(&checking).count() as u32;
        let left = settings.checks_per_day.saturating_sub(checks_used) as usize;

        let mut due: Vec<(&Subject, &Concept)> = maps
            .iter()
            .flat_map(|map| {
                map.areas
                    .iter()
                    .flat_map(|a| &a.concepts)
                    .map(move |c| (&map.subject, c))
            })
            .filter(|(_, c)| c.due_at.is_some_and(|due| due < day_end) && !busy.contains(&c.id))
            .collect();
        due.sort_by(|(_, a), (_, b)| {
            a.recall
                .unwrap_or(0.0)
                .total_cmp(&b.recall.unwrap_or(0.0))
                .then(a.id.cmp(&b.id))
        });
        let over_budget = due.len().saturating_sub(left);
        due.truncate(left);

        let mut checks: Vec<SubjectChecks> = Vec::new();
        for (subject, concept) in due {
            match checks.iter_mut().find(|c| c.subject.id == subject.id) {
                Some(group) => group.concepts.push(concept.clone()),
                None => checks.push(SubjectChecks {
                    subject: subject.clone(),
                    concepts: vec![concept.clone()],
                }),
            }
        }

        let excluded: HashSet<i64> = busy.union(&dived_today).copied().collect();
        let suggestions = maps
            .iter()
            .filter_map(|map| suggest(map, &excluded, &latest_ratings))
            .collect();
        let subjects = maps.iter().map(|map| progress(map, day_end)).collect();

        Ok(Today {
            checks,
            checks_per_day: settings.checks_per_day,
            checks_used,
            over_budget,
            deep_dives_per_day: settings.deep_dives_per_day,
            deep_dives_started: self.deep_dives_since(day_start)?,
            suggestions,
            subjects,
        })
    }

    fn concepts_in_unended_sessions(&self) -> Result<HashSet<i64>> {
        self.concept_ids(
            "SELECT f.concept_id FROM session_focus f JOIN sessions s ON s.id = f.session_id
             WHERE s.status = 'active'",
            [],
        )
    }

    /// Concepts waiting in unfinished check sessions that haven't been rated there yet.
    fn concepts_in_unended_checks(&self) -> Result<HashSet<i64>> {
        self.concept_ids(
            "SELECT f.concept_id FROM session_focus f JOIN sessions s ON s.id = f.session_id
             WHERE s.status = 'active' AND s.kind = 'check'
               AND NOT EXISTS (SELECT 1 FROM reviews r
                               WHERE r.session_id = s.id AND r.concept_id = f.concept_id)",
            [],
        )
    }

    fn concepts_checked_since(&self, since: i64) -> Result<HashSet<i64>> {
        self.concept_ids(
            "SELECT r.concept_id FROM reviews r JOIN sessions s ON s.id = r.session_id
             WHERE s.kind = 'check' AND r.created_at >= ?1",
            [since],
        )
    }

    fn concepts_dived_since(&self, since: i64) -> Result<HashSet<i64>> {
        self.concept_ids(
            "SELECT f.concept_id FROM session_focus f JOIN sessions s ON s.id = f.session_id
             WHERE s.kind = 'deep_dive' AND s.started_at >= ?1",
            [since],
        )
    }

    fn deep_dives_since(&self, since: i64) -> Result<u32> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM sessions WHERE kind = 'deep_dive' AND started_at >= ?1",
            params![since],
            |row| row.get(0),
        )?)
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

/// The concept to deep-dive into next in a subject: one whose latest check failed, or
/// else the first below its area's target whose prerequisites are in place, in map order.
fn suggest(
    map: &SubjectMap,
    excluded: &HashSet<i64>,
    latest_ratings: &HashMap<i64, Rating>,
) -> Option<Suggestion> {
    let levels: HashMap<i64, Level> = map
        .areas
        .iter()
        .flat_map(|a| &a.concepts)
        .map(|c| (c.id, c.level))
        .collect();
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

    // Map order: areas by position, then concepts by position.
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

fn progress(map: &SubjectMap, day_end: i64) -> SubjectProgress {
    let mut progress = SubjectProgress {
        subject: map.subject.clone(),
        concepts: 0,
        at_target: 0,
        progress: 0.0,
        due: 0,
    };
    let (mut reached, mut wanted) = (0u32, 0u32);
    for area in &map.areas {
        let target = area.area.target_level.value();
        for concept in &area.concepts {
            progress.concepts += 1;
            let level = concept.level.value();
            if level >= target {
                progress.at_target += 1;
            }
            reached += u32::from(level.min(target));
            wanted += u32::from(target);
            if concept.due_at.is_some_and(|due| due < day_end) {
                progress.due += 1;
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
    use crate::library::{SessionKind, Settings};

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
    fn due_concepts_fill_the_budget_and_the_rest_wait() {
        let mut f = fixture(5);
        make_due(&mut f);
        let today = f.library.today().unwrap();
        assert_eq!(today.checks_per_day, 3);
        assert_eq!(today.checks.len(), 1);
        assert_eq!(today.checks[0].concepts.len(), 3);
        assert_eq!(today.over_budget, 2);
        assert_eq!(today.subjects[0].due, 5);
        assert_eq!(f.library.check_focus(f.subject).unwrap().len(), 3);
    }

    #[test]
    fn a_check_in_progress_uses_the_budget() {
        let mut f = fixture(5);
        make_due(&mut f);
        let focus = f.library.check_focus(f.subject).unwrap();
        let session = f
            .library
            .create_session(f.subject, SessionKind::Check, &focus[..2])
            .unwrap();

        let today = f.library.today().unwrap();
        assert_eq!(today.checks_used, 2);
        let offered: Vec<i64> = today.checks[0].concepts.iter().map(|c| c.id).collect();
        assert_eq!(offered.len(), 1);
        assert!(!focus[..2].contains(&offered[0]));

        // Rated in the check, a concept still counts, once.
        f.library
            .rate_concept(focus[0], Some(session.id), Rating::Good, "x")
            .unwrap();
        f.library.end_session(session.id, "Checked one.").unwrap();
        let today = f.library.today().unwrap();
        assert_eq!(today.checks_used, 1);
        assert_eq!(today.checks[0].concepts.len(), 2);
    }

    #[test]
    fn nothing_is_offered_once_the_budget_is_used() {
        let mut f = fixture(2);
        make_due(&mut f);
        f.library
            .set_settings(&Settings {
                checks_per_day: 0,
                ..Settings::default()
            })
            .unwrap();
        let today = f.library.today().unwrap();
        assert!(today.checks.is_empty());
        assert_eq!(today.over_budget, 2);
        assert!(f.library.check_focus(f.subject).unwrap().is_empty());
    }

    #[test]
    fn concepts_not_yet_due_are_not_offered() {
        let mut f = fixture(1);
        f.library
            .rate_concept(f.concepts[0], None, Rating::Good, "x")
            .unwrap();
        let today = f.library.today().unwrap();
        assert!(today.checks.is_empty());
        assert_eq!(today.over_budget, 0);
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
        assert_eq!(today.deep_dives_started, 1);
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
        // (4 + 3) of (4 + 4): level 5 counts as the target, 4.
        assert!((progress.progress - 7.0 / 8.0).abs() < 1e-6);
    }
}
