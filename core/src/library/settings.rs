//! App settings (design.md §12): stored one row per key, with defaults for missing rows.

use std::fmt;
use std::str::FromStr;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::Library;
use crate::error::{Error, Result};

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

/// Settings for sessions. A change applies to sessions started or resumed after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub model: String,
    pub effort: Effort,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            model: DEFAULT_MODEL.to_owned(),
            effort: Effort::Medium,
        }
    }
}

const MODEL: &str = "model";
const EFFORT: &str = "effort";

impl Library {
    pub fn settings(&self) -> Result<Settings> {
        let defaults = Settings::default();
        Ok(Settings {
            model: self.setting(MODEL)?.unwrap_or(defaults.model),
            // A value this version doesn't know (from a newer one, say) falls back to the default.
            effort: self
                .setting(EFFORT)?
                .and_then(|value| value.parse().ok())
                .unwrap_or(defaults.effort),
        })
    }

    pub fn set_settings(&mut self, settings: &Settings) -> Result<Settings> {
        let model = settings.model.trim();
        if model.is_empty() || model.contains(char::is_whitespace) {
            return Err(Error::Invalid(format!("{model:?} is not a model id")));
        }
        let tx = self.conn.transaction()?;
        for (key, value) in [(MODEL, model), (EFFORT, settings.effort.as_str())] {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        tx.commit()?;
        self.settings()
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
        };
        let saved = library.set_settings(&chosen).unwrap();
        assert_eq!(saved.model, "claude-sonnet-5-5");
        assert_eq!(saved.effort, Effort::High);
        assert_eq!(library.settings().unwrap(), saved);
    }

    #[test]
    fn refuses_a_blank_model() {
        let (_dir, mut library) = library();
        for model in ["", "  ", "claude opus"] {
            let settings = Settings {
                model: model.into(),
                effort: Effort::Low,
            };
            assert!(matches!(
                library.set_settings(&settings),
                Err(Error::Invalid(_))
            ));
        }
        assert_eq!(library.settings().unwrap(), Settings::default());
    }

    #[test]
    fn an_unknown_stored_effort_falls_back_to_the_default() {
        let (_dir, library) = library();
        library
            .conn
            .execute("INSERT INTO settings VALUES ('effort', 'extreme')", [])
            .unwrap();
        assert_eq!(library.settings().unwrap().effort, Effort::Medium);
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
