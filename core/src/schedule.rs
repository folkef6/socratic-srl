//! Spaced repetition for concepts (design.md §6, §8.3): FSRS with its default
//! parameters, one memory state per concept, and review days that start at 04:00.
//!
//! A concept's memory state follows from its ratings alone: each review moves the
//! state on from the one before. [`Scheduler::review`] is the only step, so storing
//! the state as it goes and replaying the history later give the same answer.

use chrono::{DateTime, Days, Duration, Local, LocalResult, NaiveDate, NaiveDateTime, TimeZone};
use fsrs::{FSRS, FSRS6_DEFAULT_DECAY, MemoryState, current_retrievability};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// The chance of passing a check the schedule aims for. Lower than for flashcards,
/// since a check costs minutes rather than seconds (design.md §3).
pub const DEFAULT_RETENTION: f32 = 0.8;
/// The desired retention the settings allow. Below 0.7 too much is forgotten between
/// checks; above 0.95 the checks pile up for little gain.
pub const RETENTION_RANGE: std::ops::RangeInclusive<f32> = 0.7..=0.95;
/// The hour a new review day starts, in local time: a session that runs past
/// midnight still counts as the evening's.
pub const ROLLOVER_HOUR: u32 = 4;
const DAY_MS: f32 = 86_400_000.0;

/// How a check of a concept went: how well the learner reconstructed the idea cold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rating {
    /// Could not reconstruct the idea without being taught again.
    Again,
    /// Got there, but with nudges or after a wrong start.
    Hard,
    /// Solid and unprompted.
    Good,
    /// Solid, fast, and handled a twist or edge case.
    Easy,
}

impl Rating {
    pub const ALL: [Rating; 4] = [Rating::Again, Rating::Hard, Rating::Good, Rating::Easy];

    pub fn as_str(self) -> &'static str {
        match self {
            Rating::Again => "again",
            Rating::Hard => "hard",
            Rating::Good => "good",
            Rating::Easy => "easy",
        }
    }

    /// As people say it: "Again", "Good".
    pub fn label(self) -> &'static str {
        match self {
            Rating::Again => "Again",
            Rating::Hard => "Hard",
            Rating::Good => "Good",
            Rating::Easy => "Easy",
        }
    }

    pub fn parse(s: &str) -> Option<Rating> {
        Rating::ALL.into_iter().find(|r| r.as_str() == s)
    }
}

/// A concept's memory state, as stored in `concepts.fsrs_state`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    /// Days until the chance of recall falls to 90%.
    pub stability: f32,
    /// FSRS's difficulty, 1 to 10.
    pub difficulty: f32,
    /// When the concept was last rated.
    pub last_review_at: i64,
}

impl Memory {
    /// The chance the learner would pass a check on the concept at `now`, from 0 to 1.
    pub fn recall(&self, now: i64) -> f32 {
        let elapsed_days = ((now - self.last_review_at) as f32 / DAY_MS).max(0.0);
        let state = MemoryState {
            stability: self.stability,
            difficulty: self.difficulty,
        };
        current_retrievability(state, elapsed_days, FSRS6_DEFAULT_DECAY)
    }
}

/// A concept's state after a review, and when it is next due.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scheduled {
    pub memory: Memory,
    /// The start of the review day the concept is next due on.
    pub due_at: i64,
}

pub struct Scheduler {
    fsrs: FSRS,
    retention: f32,
    calendar: Calendar,
}

impl Scheduler {
    /// FSRS's default parameters, aiming for `retention`, on the local calendar.
    pub fn new(retention: f32) -> Result<Scheduler> {
        Scheduler::with_calendar(retention, Calendar::local())
    }

    pub fn with_calendar(retention: f32, calendar: Calendar) -> Result<Scheduler> {
        if !RETENTION_RANGE.contains(&retention) {
            return Err(Error::Invalid(format!(
                "the desired retention is {:.2} to {:.2}, not {retention}",
                RETENTION_RANGE.start(),
                RETENTION_RANGE.end()
            )));
        }
        Ok(Scheduler {
            fsrs: FSRS::default(),
            retention,
            calendar,
        })
    }

    pub fn calendar(&self) -> &Calendar {
        &self.calendar
    }

    /// The state after rating a concept at `at`, from its state before (`None` for its
    /// first rating). There are no same-day steps: even *Again* comes back on the next
    /// review day at the earliest (design.md §8.3).
    pub fn review(&self, before: Option<Memory>, rating: Rating, at: i64) -> Result<Scheduled> {
        let days_elapsed = before.map_or(0, |m| self.calendar.days_between(m.last_review_at, at));
        let state = before.map(|m| MemoryState {
            stability: m.stability,
            difficulty: m.difficulty,
        });
        let next = self
            .fsrs
            .next_states(state, self.retention, days_elapsed)
            .map_err(|e| Error::Invalid(format!("the scheduler refused the review: {e}")))?;
        let item = match rating {
            Rating::Again => next.again,
            Rating::Hard => next.hard,
            Rating::Good => next.good,
            Rating::Easy => next.easy,
        };
        let days = item.interval.round().max(1.0) as u64;
        Ok(Scheduled {
            memory: Memory {
                stability: item.memory.stability,
                difficulty: item.memory.difficulty,
                last_review_at: at,
            },
            due_at: self.calendar.add_days(at, days),
        })
    }

    /// The states a concept's ratings lead to, oldest first: the state after each one.
    pub fn replay(&self, ratings: &[(i64, Rating)]) -> Result<Vec<Scheduled>> {
        let mut before = None;
        ratings
            .iter()
            .map(|&(at, rating)| {
                let scheduled = self.review(before, rating, at)?;
                before = Some(scheduled.memory);
                Ok(scheduled)
            })
            .collect()
    }
}

/// Review days: from [`ROLLOVER_HOUR`] one day to the same hour the next, in a time
/// zone. A concept due in some days is due from the start of that review day,
/// whatever time it was rated, and the days between two reviews are the review days
/// crossed, not whole 24-hour periods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calendar {
    zone: Zone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Zone {
    Local,
    /// A fixed offset, for tests that must not depend on the machine's time zone.
    #[cfg(test)]
    Fixed(chrono::FixedOffset),
}

impl Calendar {
    /// The machine's own time zone.
    pub fn local() -> Calendar {
        Calendar { zone: Zone::Local }
    }

    #[cfg(test)]
    pub(crate) fn fixed(offset_hours: i32) -> Calendar {
        let offset = chrono::FixedOffset::east_opt(offset_hours * 3600).expect("a valid offset");
        Calendar {
            zone: Zone::Fixed(offset),
        }
    }

    /// The review day a moment falls on: its local date, or the date before until the
    /// rollover hour.
    pub fn date(&self, ms: i64) -> NaiveDate {
        (self.local_time(ms) - Duration::hours(ROLLOVER_HOUR.into())).date()
    }

    /// When the review day a moment falls on starts.
    pub fn day_start(&self, ms: i64) -> i64 {
        self.start(self.date(ms))
    }

    /// When the review day after the one a moment falls on starts.
    pub fn day_end(&self, ms: i64) -> i64 {
        self.add_days(ms, 1)
    }

    /// The start of the review day `days` after the one `ms` falls on.
    pub fn add_days(&self, ms: i64, days: u64) -> i64 {
        self.start(self.date(ms) + Days::new(days))
    }

    /// The review days crossed going from one moment to a later one; 0 when `to` is
    /// not on a later review day.
    pub fn days_between(&self, from: i64, to: i64) -> u32 {
        u32::try_from((self.date(to) - self.date(from)).num_days().max(0)).unwrap_or(u32::MAX)
    }

    fn local_time(&self, ms: i64) -> NaiveDateTime {
        let utc = DateTime::from_timestamp_millis(ms).unwrap_or_default();
        match self.zone {
            Zone::Local => utc.with_timezone(&Local).naive_local(),
            #[cfg(test)]
            Zone::Fixed(offset) => utc.with_timezone(&offset).naive_local(),
        }
    }

    /// The moment a review day starts.
    fn start(&self, date: NaiveDate) -> i64 {
        let time = date
            .and_hms_opt(ROLLOVER_HOUR, 0, 0)
            .expect("the rollover hour is a valid time");
        match self.zone {
            Zone::Local => first_moment(Local, time),
            #[cfg(test)]
            Zone::Fixed(offset) => first_moment(offset, time),
        }
    }
}

/// The first moment a local time happens. A time the clocks skip, when they move
/// forward, starts an hour later instead.
fn first_moment<Tz: TimeZone>(zone: Tz, time: NaiveDateTime) -> i64 {
    match zone.from_local_datetime(&time) {
        LocalResult::Single(t) => t.timestamp_millis(),
        LocalResult::Ambiguous(earliest, _) => earliest.timestamp_millis(),
        LocalResult::None => first_moment(zone, time + Duration::hours(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;

    /// 2026-12-14 00:00 UTC, a Monday.
    const MONDAY: i64 = 1_797_206_400_000;

    fn scheduler() -> Scheduler {
        Scheduler::with_calendar(DEFAULT_RETENTION, Calendar::fixed(0)).unwrap()
    }

    #[test]
    fn a_review_day_starts_at_four_in_the_morning() {
        let calendar = Calendar::fixed(1);
        // 02:30 local on Tuesday still belongs to Monday's review day.
        let tuesday_night = MONDAY + DAY + HOUR + HOUR / 2;
        assert_eq!(
            calendar.date(tuesday_night),
            calendar.date(MONDAY + 12 * HOUR)
        );
        assert_eq!(calendar.day_start(MONDAY + 12 * HOUR), MONDAY + 3 * HOUR);
        assert_eq!(
            calendar.day_end(MONDAY + 12 * HOUR),
            MONDAY + DAY + 3 * HOUR
        );
        // Monday 15:00 to Tuesday 08:00 crosses one review day.
        assert_eq!(
            calendar.days_between(MONDAY + 14 * HOUR, MONDAY + DAY + 7 * HOUR),
            1
        );
        assert_eq!(calendar.days_between(MONDAY + DAY, MONDAY), 0);
    }

    #[test]
    fn ratings_round_trip_through_text() {
        for rating in Rating::ALL {
            assert_eq!(Rating::parse(rating.as_str()), Some(rating));
            assert_eq!(
                serde_json::to_string(&rating).unwrap(),
                format!("\"{}\"", rating.as_str())
            );
        }
        assert_eq!(Rating::parse("perfect"), None);
    }

    #[test]
    fn better_ratings_wait_longer() {
        let scheduler = scheduler();
        let at = MONDAY + 10 * HOUR;
        let due: Vec<i64> = Rating::ALL
            .iter()
            .map(|&r| scheduler.review(None, r, at).unwrap().due_at)
            .collect();
        assert!(due.windows(2).all(|w| w[0] <= w[1]), "{due:?}");
        assert!(due[0] < due[3]);
    }

    #[test]
    fn again_comes_back_the_next_review_day_at_the_earliest() {
        let scheduler = scheduler();
        let at = MONDAY + 10 * HOUR;
        // A first Again: FSRS's interval is under a day, and is rounded up to one.
        let first = scheduler.review(None, Rating::Again, at).unwrap();
        assert_eq!(first.due_at, scheduler.calendar().day_end(at));

        // A lapse later on is never due the same day either, and shortens the interval.
        let learned = scheduler.review(None, Rating::Good, at).unwrap();
        let later = learned.due_at + HOUR;
        let lapse = scheduler
            .review(Some(learned.memory), Rating::Again, later)
            .unwrap();
        assert!(lapse.due_at >= scheduler.calendar().day_end(later));
        assert!(lapse.due_at - later < learned.due_at - at);
        assert!(lapse.memory.stability < learned.memory.stability);
    }

    #[test]
    fn replaying_gives_what_reviewing_step_by_step_gave() {
        let scheduler = scheduler();
        let ratings = [
            (MONDAY, Rating::Good),
            (MONDAY + 3 * DAY, Rating::Hard),
            (MONDAY + 9 * DAY, Rating::Easy),
        ];
        let replayed = scheduler.replay(&ratings).unwrap();
        let mut before = None;
        for (&(at, rating), expected) in ratings.iter().zip(&replayed) {
            let step = scheduler.review(before, rating, at).unwrap();
            assert_eq!(&step, expected);
            before = Some(step.memory);
        }
    }

    #[test]
    fn recall_fades_with_time() {
        let memory = scheduler()
            .review(None, Rating::Good, MONDAY)
            .unwrap()
            .memory;
        let now = memory.recall(MONDAY);
        let later = memory.recall(MONDAY + 10 * DAY);
        assert!((now - 1.0).abs() < 1e-6, "{now}");
        assert!(later < now && later > 0.0, "{later}");
    }

    #[test]
    fn refuses_a_retention_out_of_range() {
        assert!(matches!(Scheduler::new(0.5), Err(Error::Invalid(_))));
        assert!(matches!(Scheduler::new(0.99), Err(Error::Invalid(_))));
        assert!(Scheduler::new(DEFAULT_RETENTION).is_ok());
    }
}
