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

/// A model's name for the screen: its label if it is offered, otherwise its id.
pub fn model_label(id: &str) -> &str {
    MODELS
        .iter()
        .find(|(model, _)| *model == id)
        .map_or(id, |(_, label)| label)
}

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

/// The app's settings. A change to the model or effort applies to sessions started or
/// resumed after it; a change to the schedule applies to ratings given after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub model: String,
    pub effort: Effort,
    /// The chance of passing a check the schedule aims for (design.md §3).
    pub desired_retention: f32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            model: DEFAULT_MODEL.to_owned(),
            effort: Effort::Medium,
            desired_retention: DEFAULT_RETENTION,
        }
    }
}

const MODEL: &str = "model";
const EFFORT: &str = "effort";
const DESIRED_RETENTION: &str = "desired_retention";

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
        let values = [
            (MODEL, model.to_owned()),
            (EFFORT, settings.effort.as_str().to_owned()),
            (DESIRED_RETENTION, settings.desired_retention.to_string()),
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
        };
        let saved = library.set_settings(&chosen).unwrap();
        assert_eq!(saved.model, "claude-sonnet-5-5");
        assert_eq!(saved.effort, Effort::High);
        assert_eq!(saved.desired_retention, 0.85);
        assert_eq!(library.settings().unwrap(), saved);
    }

    #[test]
    fn models_are_shown_by_label_or_else_by_id() {
        assert_eq!(model_label("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_label("claude-something-new"), "claude-something-new");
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
        for desired_retention in [0.5, 0.99] {
            let settings = Settings {
                desired_retention,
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
    fn unusable_stored_values_fall_back_to_the_defaults() {
        let (_dir, library) = library();
        // `checks_per_day` is left over from the daily budget, which is gone.
        library
            .conn
            .execute_batch(
                "INSERT INTO settings VALUES ('effort', 'extreme');
                 INSERT INTO settings VALUES ('desired_retention', '0.2');
                 INSERT INTO settings VALUES ('checks_per_day', '3');",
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
