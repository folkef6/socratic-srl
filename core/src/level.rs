//! How deep the learner's understanding of a concept is, on the tutor's 0-5 scale.

use std::fmt;

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// A level from 0 to 5. Always valid once constructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Level(u8);

impl Level {
    pub const UNAWARE: Level = Level(0);
    pub const MAX: Level = Level(5);
    /// The level an area aims for unless the learner sets another: "can do independently".
    pub const DEFAULT_TARGET: Level = Level(4);
    /// The lowest level a concept is scheduled for checks at: "can follow along".
    /// Below it there is no understanding yet to retain (design.md §6).
    pub const SCHEDULED_FROM: Level = Level(2);

    pub fn new(value: u8) -> Result<Level> {
        if value <= Self::MAX.0 {
            Ok(Level(value))
        } else {
            Err(Error::Invalid(format!("a level is 0 to 5, not {value}")))
        }
    }

    pub fn value(self) -> u8 {
        self.0
    }

    /// What the level means, as the tutor and the learner use it.
    pub fn meaning(self) -> &'static str {
        match self.0 {
            0 => "unaware",
            1 => "heard of it",
            2 => "can follow along",
            3 => "can do with help",
            4 => "can do independently",
            _ => "can teach it and handle edge cases",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl TryFrom<u8> for Level {
    type Error = Error;

    fn try_from(value: u8) -> Result<Level> {
        Level::new(value)
    }
}

impl From<Level> for u8 {
    fn from(level: Level) -> u8 {
        level.0
    }
}

impl ToSql for Level {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(i64::from(self.0)))
    }
}

impl FromSql for Level {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let n = value.as_i64()?;
        u8::try_from(n)
            .ok()
            .and_then(|v| Level::new(v).ok())
            .ok_or(FromSqlError::OutOfRange(n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_zero_to_five_only() {
        for value in 0..=5 {
            assert_eq!(Level::new(value).unwrap().value(), value);
        }
        assert!(matches!(Level::new(6), Err(Error::Invalid(_))));
    }

    #[test]
    fn serializes_as_a_number_and_refuses_invalid_ones() {
        let level = Level::new(3).unwrap();
        assert_eq!(serde_json::to_string(&level).unwrap(), "3");
        assert_eq!(serde_json::from_str::<Level>("3").unwrap(), level);
        assert!(serde_json::from_str::<Level>("9").is_err());
    }
}
