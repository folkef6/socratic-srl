//! App settings (design.md §12): stored one row per key, with defaults for missing rows.

use std::fmt;
use std::str::FromStr;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::Library;
use crate::error::{Error, Result};
use crate::schedule::{DEFAULT_RETENTION, RETENTION_RANGE};

/// The models offered in settings, best first: `(id, label)`.
pub const MODELS: &[(&str, &str)] = &[
    ("claude-opus-5-5", "Opus 5.5"),
    ("claude-fable-5-2", "Fable 5.2"),
    ("claude-sonnet-5-5", "Sonnet 5.5"),
    ("claude-haiku-5-5", "Haiku 5.5"),
];

/// The model for sessions: strict, honest judgement of answers is the core of the app.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// How hard the model thinks before it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    /// The default: quick replies in conversation, where most turns are short questions.
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Effort {
    type Err = Error;
    fn from_str(s: &str) -> Result<Effort> {
        [
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::Xhigh,
            Effort::Max,
        ]
        .into_iter()
        .find(|e| e.as_str() == s)
        .ok_or_else(|| Error::Invalid(format!("unknown effort {s:?}")))
    }
}

/// The most checks or deep dives a day the settings allow.
pub const MAX_PER_DAY: u32 = 20;

/// The app's settings. A change to the model or effort applies to sessions started or
/// resumed after it; a change to the schedule applies to ratings given after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub model: String,
    pub effort: Effort,
    /// The chance of passing a check the schedule aims for (design.md §3).
    pub desired_retention: f32,
    /// How many concepts to check a day, at most. A check takes 5-15 minutes.
    pub checks_per_day: u32,
    /// How many deep dives into new material to suggest a day.
    pub deep_dives_per_day: u32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            model: DEFAULT_MODEL.to_owned(),
            effort: Effort::Medium,
            desired_retention: DEFAULT_RETENTION,
            checks_per_day: 3,
            deep_dives_per_day: 1,
        }
    }
}

const MODEL: &str = "model";
const EFFORT: &str = "effort";
const DESIRED_RETENTION: &str = "desired_retention";
const CHECKS_PER_DAY: &str = "checks_per_day";
const DEEP_DIVES_PER_DAY: &str = "deep_dives_per_day";

impl Library {
    pub fn settings(&self) -> Result<Settings> {
        let defaults = Settings::default();
        // A stored value this version can't use (from a newer one, say) falls back to
        // the default.
        Ok(Settings {
            model: self.setting(MODEL)?.unwrap_or(defaults.model),
            effort: self.parsed(EFFORT)?.unwrap_or(defaults.effort),
            desired_retention: self
                .parsed(DESIRED_RETENTION)?
                .filter(|r| RETENTION_RANGE.contains(r))
                .unwrap_or(defaults.desired_retention),
            checks_per_day: self
                .parsed(CHECKS_PER_DAY)?
                .filter(|&n| n <= MAX_PER_DAY)
                .unwrap_or(defaults.checks_per_day),
            deep_dives_per_day: self
                .parsed(DEEP_DIVES_PER_DAY)?
                .filter(|&n| n <= MAX_PER_DAY)
                .unwrap_or(defaults.deep_dives_per_day),
        })
    }

    pub fn set_settings(&mut self, settings: &Settings) -> Result<Settings> {
        let model = settings.model.trim();
        if model.is_empty() || model.contains(char::is_whitespace) {
            return Err(Error::Invalid(format!("{model:?} is not a model id")));
        }
        if !RETENTION_RANGE.contains(&settings.desired_retention) {
            return Err(Error::Invalid(format!(
                "the desired retention is {:.0}% to {:.0}%",
                RETENTION_RANGE.start() * 100.0,
                RETENTION_RANGE.end() * 100.0
            )));
        }
        for (what, n) in [
            ("checks", settings.checks_per_day),
            ("deep dives", settings.deep_dives_per_day),
        ] {
            if n > MAX_PER_DAY {
                return Err(Error::Invalid(format!(
                    "at most {MAX_PER_DAY} {what} a day, not {n}"
                )));
            }
        }
        let values = [
            (MODEL, model.to_owned()),
            (EFFORT, settings.effort.as_str().to_owned()),
            (DESIRED_RETENTION, settings.desired_retention.to_string()),
            (CHECKS_PER_DAY, settings.checks_per_day.to_string()),
            (DEEP_DIVES_PER_DAY, settings.deep_dives_per_day.to_string()),
        ];
        let tx = self.conn.transaction()?;
        for (key, value) in values {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        tx.commit()?;
        self.settings()
    }

    fn parsed<T: FromStr>(&self, key: &str) -> Result<Option<T>> {
        Ok(self.setting(key)?.and_then(|value| value.parse().ok()))
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::testing::library;

    #[test]
    fn defaults_until_changed() {
        let (_dir, mut library) = library();
        assert_eq!(library.settings().unwrap(), Settings::default());

        let chosen = Settings {
            model: " claude-sonnet-5-5 ".into(),
            effort: Effort::High,
            desired_retention: 0.85,
            checks_per_day: 5,
            deep_dives_per_day: 0,
        };
        let saved = library.set_settings(&chosen).unwrap();
        assert_eq!(saved.model, "claude-sonnet-5-5");
        assert_eq!(saved.effort, Effort::High);
        assert_eq!(saved.desired_retention, 0.85);
        assert_eq!((saved.checks_per_day, saved.deep_dives_per_day), (5, 0));
        assert_eq!(library.settings().unwrap(), saved);
    }

    #[test]
    fn refuses_a_blank_model() {
        let (_dir, mut library) = library();
        for model in ["", "  ", "claude opus"] {
            let settings = Settings {
                model: model.into(),
                ..Settings::default()
            };
            assert!(matches!(
                library.set_settings(&settings),
                Err(Error::Invalid(_))
            ));
        }
        assert_eq!(library.settings().unwrap(), Settings::default());
    }

    #[test]
    fn refuses_a_schedule_out_of_range() {
        let (_dir, mut library) = library();
        for settings in [
            Settings {
                desired_retention: 0.5,
                ..Settings::default()
            },
            Settings {
                checks_per_day: MAX_PER_DAY + 1,
                ..Settings::default()
            },
            Settings {
                deep_dives_per_day: MAX_PER_DAY + 1,
                ..Settings::default()
            },
        ] {
            assert!(matches!(
                library.set_settings(&settings),
                Err(Error::Invalid(_))
            ));
        }
        assert_eq!(library.settings().unwrap(), Settings::default());
    }

    #[test]
    fn unusable_stored_values_fall_back_to_the_defaults() {
        let (_dir, library) = library();
        library
            .conn
            .execute_batch(
                "INSERT INTO settings VALUES ('effort', 'extreme');
                 INSERT INTO settings VALUES ('desired_retention', '0.2');
                 INSERT INTO settings VALUES ('checks_per_day', 'many');",
            )
            .unwrap();
        assert_eq!(library.settings().unwrap(), Settings::default());
    }

    #[test]
    fn effort_round_trips_through_text() {
        for effort in [
            Effort::Low,
            Effort::Medium,
            Effort::High,
            Effort::Xhigh,
            Effort::Max,
        ] {
            assert_eq!(effort.as_str().parse::<Effort>().unwrap(), effort);
            assert_eq!(
                serde_json::to_string(&effort).unwrap(),
                format!("\"{effort}\"")
            );
        }
    }
}
