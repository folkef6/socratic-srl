//! Carries out the tutor's tool calls (design.md §9). The sidecar defines the tools
//! Claude sees (`sidecar/tools.ts`) and forwards each call here; the names and inputs
//! must match. Every answer is text for Claude; refusals explain what to do instead.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::context::{in_subject, local_date, render_map, schedule};
use crate::error::{Error, Result};
use crate::level::Level;
use crate::library::{Concept, LevelChange, Library, Rated, Session, SubjectMap};
use crate::schedule::Rating;

/// What a tool call changed, for the session screen's side panel.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    LevelChanged {
        change: LevelChange,
        concept: String,
    },
    ConceptAdded {
        concept: Concept,
    },
    /// A concept was rated, and rescheduled.
    Rated {
        rated: Rated,
    },
    /// An accepted structure was saved.
    MapExtended {
        new_areas: usize,
        new_concepts: usize,
    },
    SessionEnded {
        session: Session,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutcome {
    /// False when the call was refused or failed; Claude sees it as a tool error.
    pub ok: bool,
    pub text: String,
    pub change: Option<Change>,
}

impl ToolOutcome {
    fn ok(text: impl Into<String>, change: Option<Change>) -> ToolOutcome {
        ToolOutcome {
            ok: true,
            text: text.into(),
            change,
        }
    }
}

#[derive(Deserialize)]
struct ConceptInput {
    concept_id: i64,
}

#[derive(Deserialize)]
struct SetLevelInput {
    concept_id: i64,
    level: u8,
    reason: String,
}

#[derive(Deserialize)]
struct RateReviewInput {
    concept_id: i64,
    rating: Rating,
    reason: String,
}

#[derive(Deserialize)]
struct AddConceptInput {
    area_id: i64,
    name: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    prerequisite_ids: Vec<i64>,
}

#[derive(Deserialize)]
struct EndSessionInput {
    note: String,
}

/// Carries out one tool call made during `session`.
pub fn handle(library: &mut Library, session: &Session, name: &str, input: Value) -> ToolOutcome {
    let result = match name {
        "get_map" => get_map(library, session),
        "get_concept" => parse(input).and_then(|i| get_concept(library, session, i)),
        "set_level" => parse(input).and_then(|i| set_level(library, session, i)),
        "rate_review" => parse(input).and_then(|i| rate_review(library, session, i)),
        "add_concept" => parse(input).and_then(|i| add_concept(library, session, i)),
        "end_session" => parse(input).and_then(|i| end_session(library, session, i)),
        _ => Err(Error::Invalid(format!("there is no tool named {name}"))),
    };
    result.unwrap_or_else(|error| ToolOutcome {
        ok: false,
        text: error.to_string(),
        change: None,
    })
}

fn parse<T: DeserializeOwned>(input: Value) -> Result<T> {
    serde_json::from_value(input).map_err(|e| Error::Invalid(format!("invalid input: {e}")))
}

fn get_map(library: &Library, session: &Session) -> Result<ToolOutcome> {
    Ok(ToolOutcome::ok(
        render_map(&library.subject_map(session.subject_id)?),
        None,
    ))
}

fn get_concept(library: &Library, session: &Session, input: ConceptInput) -> Result<ToolOutcome> {
    let map = library.subject_map(session.subject_id)?;
    let concept = concept_in(&map, input.concept_id)?;
    let name_of = |id: i64| {
        find_concept(&map, id)
            .map(|c| format!("[{}] {} (level {})", c.id, c.name, c.level))
            .unwrap_or_else(|| format!("[{id}]"))
    };
    let related = |parent: bool| -> Vec<String> {
        let ids: BTreeSet<i64> = map
            .prerequisites
            .iter()
            .filter_map(|edge| match parent {
                true if edge.child_id == concept.id => Some(edge.parent_id),
                false if edge.parent_id == concept.id => Some(edge.child_id),
                _ => None,
            })
            .collect();
        ids.into_iter().map(name_of).collect()
    };
    let list = |items: Vec<String>| {
        if items.is_empty() {
            "none".to_owned()
        } else {
            items.join(", ")
        }
    };

    let mut lines = vec![
        format!("[{}] {}", concept.id, concept.name),
        format!(
            "Scope: {}",
            if concept.scope.is_empty() {
                "(none)"
            } else {
                &concept.scope
            }
        ),
        format!(
            "Level {} ({}), {}.",
            concept.level,
            concept.level.meaning(),
            schedule(concept)
        ),
        format!("Builds on: {}.", list(related(true))),
        format!("Built on by: {}.", list(related(false))),
        format!("Note: {}", in_subject(&map.subject, &concept.note_path)),
    ];

    let history = library.level_history(concept.id)?;
    lines.push(if history.is_empty() {
        "Level history: none.".to_owned()
    } else {
        "Level history:".to_owned()
    });
    lines.extend(
        history
            .iter()
            .map(|c| format!("- {} → {}: {}", c.from_level, c.to_level, c.reason)),
    );

    let notes: Vec<String> = library
        .sessions_about(concept.id)?
        .into_iter()
        .filter_map(|s| s.note_path)
        .map(|path| format!("- {}", in_subject(&map.subject, &path)))
        .collect();
    lines.push(if notes.is_empty() {
        "Past session notes: none.".to_owned()
    } else {
        "Past session notes:".to_owned()
    });
    lines.extend(notes);

    Ok(ToolOutcome::ok(lines.join("\n"), None))
}

fn set_level(
    library: &mut Library,
    session: &Session,
    input: SetLevelInput,
) -> Result<ToolOutcome> {
    let map = library.subject_map(session.subject_id)?;
    let concept = concept_in(&map, input.concept_id)?.clone();
    let level = Level::new(input.level)?;
    match library.set_level(concept.id, level, &input.reason, Some(session.id))? {
        Some(change) => Ok(ToolOutcome::ok(
            format!(
                "{}: level {} → {}.",
                concept.name, change.from_level, change.to_level
            ),
            Some(Change::LevelChanged {
                change,
                concept: concept.name,
            }),
        )),
        None => Ok(ToolOutcome::ok(
            format!("{} is already at level {level}.", concept.name),
            None,
        )),
    }
}

fn rate_review(
    library: &mut Library,
    session: &Session,
    input: RateReviewInput,
) -> Result<ToolOutcome> {
    let map = library.subject_map(session.subject_id)?;
    let concept = concept_in(&map, input.concept_id)?;
    // The focus as stored: a placement's grows once its map is saved.
    if !library.session(session.id)?.focus.contains(&concept.id) {
        return Err(Error::Invalid(format!(
            "{} is not in this session's focus; rate only focus concepts",
            concept.name
        )));
    }
    let rated = library.rate_concept(concept.id, Some(session.id), input.rating, &input.reason)?;
    let due = rated.due_at.expect("a rated concept is scheduled");
    let days = library
        .scheduler()?
        .calendar()
        .days_between(rated.review.created_at, due);
    let mut text = format!(
        "Rated {} {}. Next check on {} (in {} day{}).",
        rated.concept,
        input.rating.label(),
        local_date(due),
        days,
        if days == 1 { "" } else { "s" }
    );
    if input.rating == Rating::Again {
        text.push_str(
            " A failed check doesn't lower the level by itself: probe whether the gap is real, \
             lower the level if it is, and add it to the note's open threads so a deep dive can follow.",
        );
    }
    Ok(ToolOutcome::ok(text, Some(Change::Rated { rated })))
}

fn add_concept(
    library: &mut Library,
    session: &Session,
    input: AddConceptInput,
) -> Result<ToolOutcome> {
    let map = library.subject_map(session.subject_id)?;
    if !map.areas.iter().any(|a| a.area.id == input.area_id) {
        return Err(Error::Invalid(format!(
            "area {} is not in this subject; use an area id from the map",
            input.area_id
        )));
    }
    for &id in &input.prerequisite_ids {
        concept_in(&map, id)?;
    }

    let concept = library.create_concept(input.area_id, &input.name, &input.scope)?;
    let mut refused = Vec::new();
    for &parent in &input.prerequisite_ids {
        if let Err(error) = library.add_prerequisite(parent, concept.id) {
            refused.push(format!("[{parent}]: {error}"));
        }
    }

    let mut text = format!(
        "Added [{}] {}, with its note at {}.",
        concept.id,
        concept.name,
        in_subject(&map.subject, &concept.note_path)
    );
    if !refused.is_empty() {
        text.push_str(&format!(
            " These prerequisites were refused: {}.",
            refused.join("; ")
        ));
    }
    Ok(ToolOutcome::ok(
        text,
        Some(Change::ConceptAdded { concept }),
    ))
}

fn end_session(
    library: &mut Library,
    session: &Session,
    input: EndSessionInput,
) -> Result<ToolOutcome> {
    // A known concept that was never rated would fall out of the schedule for good.
    let unscheduled: Vec<String> = library
        .session(session.id)?
        .focus
        .iter()
        .map(|&id| library.concept(id))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|c| c.memory.is_none() && c.level >= Level::SCHEDULED_FROM)
        .map(|c| format!("[{}] {} (level {})", c.id, c.name, c.level))
        .collect();
    if !unscheduled.is_empty() {
        return Err(Error::Invalid(format!(
            "not ended yet: rate these focus concepts with rate_review first, so they enter the \
             schedule: {}. Then call end_session again.",
            unscheduled.join(", ")
        )));
    }
    let ended = library.end_session(session.id, &input.note)?;
    let subject = library.subject(session.subject_id)?;
    let path = ended
        .note_path
        .as_deref()
        .expect("an ended session has a note");
    Ok(ToolOutcome::ok(
        format!(
            "The session has ended and its note is saved at {}. Say a brief goodbye.",
            in_subject(&subject, path)
        ),
        Some(Change::SessionEnded { session: ended }),
    ))
}

fn find_concept(map: &SubjectMap, id: i64) -> Option<&Concept> {
    map.areas
        .iter()
        .flat_map(|a| &a.concepts)
        .find(|c| c.id == id)
}

/// The concept with `id`, refusing one from another subject as if it didn't exist.
fn concept_in(map: &SubjectMap, id: i64) -> Result<&Concept> {
    find_concept(map, id).ok_or_else(|| {
        Error::Invalid(format!(
            "concept {id} is not in this subject; use a concept id from the map"
        ))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::library::SessionKind;
    use crate::library::testing::library;

    struct Fixture {
        _dir: tempfile::TempDir,
        library: Library,
        session: Session,
        area: i64,
        closures: i64,
        effects: i64,
    }

    fn fixture() -> Fixture {
        let (dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let closures = library.create_concept(area.id, "Closures", "").unwrap();
        let effects = library.create_concept(area.id, "Effects", "").unwrap();
        library.add_prerequisite(closures.id, effects.id).unwrap();
        let session = library
            .create_session(subject.id, SessionKind::DeepDive, &[effects.id])
            .unwrap();
        Fixture {
            _dir: dir,
            library,
            session,
            area: area.id,
            closures: closures.id,
            effects: effects.id,
        }
    }

    fn call(f: &mut Fixture, name: &str, input: Value) -> ToolOutcome {
        handle(&mut f.library, &f.session, name, input)
    }

    #[test]
    fn get_map_and_get_concept_describe_the_subject() {
        let mut f = fixture();
        let map = call(&mut f, "get_map", json!({}));
        assert!(map.ok);
        assert!(map.text.contains("[2] Effects: level 0"));

        let effects = f.effects;
        f.library
            .set_level(effects, Level::new(2).unwrap(), "followed along", None)
            .unwrap();
        let concept = call(&mut f, "get_concept", json!({ "concept_id": effects }));
        assert!(concept.ok, "{}", concept.text);
        assert!(concept.text.contains("Builds on: [1] Closures (level 0)."));
        assert!(concept.text.contains("Built on by: none."));
        assert!(concept.text.contains("Note: react/effects.md"));
        assert!(concept.text.contains("- 0 → 2: followed along"));
    }

    #[test]
    fn set_level_logs_the_change_in_the_session() {
        let mut f = fixture();
        let effects = f.effects;
        let outcome = call(
            &mut f,
            "set_level",
            json!({ "concept_id": effects, "level": 3, "reason": "explained cleanup" }),
        );
        assert!(outcome.ok);
        assert_eq!(outcome.text, "Effects: level 0 → 3.");
        match outcome.change {
            Some(Change::LevelChanged { change, concept }) => {
                assert_eq!(concept, "Effects");
                assert_eq!(change.session_id, Some(f.session.id));
            }
            other => panic!("unexpected change {other:?}"),
        }

        let again = call(
            &mut f,
            "set_level",
            json!({ "concept_id": effects, "level": 3, "reason": "x" }),
        );
        assert!(again.ok && again.change.is_none());
    }

    #[test]
    fn refusals_are_errors_with_an_explanation() {
        let mut f = fixture();
        let effects = f.effects;
        for (name, input) in [
            (
                "set_level",
                json!({ "concept_id": 999, "level": 3, "reason": "x" }),
            ),
            (
                "set_level",
                json!({ "concept_id": effects, "level": 9, "reason": "x" }),
            ),
            (
                "set_level",
                json!({ "concept_id": effects, "level": 3, "reason": " " }),
            ),
            ("set_level", json!({ "concept_id": effects })),
            ("add_concept", json!({ "area_id": 999, "name": "X" })),
            ("end_session", json!({ "note": "" })),
            ("rate_review", json!({})),
        ] {
            let outcome = call(&mut f, name, input.clone());
            assert!(!outcome.ok, "{name} {input} should be refused");
            assert!(!outcome.text.is_empty());
        }
    }

    #[test]
    fn concepts_of_other_subjects_are_out_of_reach() {
        let mut f = fixture();
        let other = f.library.create_subject("Backend", "").unwrap();
        let area = f
            .library
            .create_area(other.id, "SQL", Level::DEFAULT_TARGET)
            .unwrap();
        let joins = f.library.create_concept(area.id, "Joins", "").unwrap();
        let outcome = call(&mut f, "get_concept", json!({ "concept_id": joins.id }));
        assert!(!outcome.ok);
        assert!(outcome.text.contains("not in this subject"));
    }

    #[test]
    fn add_concept_creates_it_with_prerequisites() {
        let mut f = fixture();
        let (area, closures) = (f.area, f.closures);
        let outcome = call(
            &mut f,
            "add_concept",
            json!({ "area_id": area, "name": "Stale closures", "scope": "Old values in effects", "prerequisite_ids": [closures] }),
        );
        assert!(outcome.ok, "{}", outcome.text);
        assert!(outcome.text.contains("react/stale-closures.md"));
        let Some(Change::ConceptAdded { concept }) = outcome.change else {
            panic!()
        };
        let map = f.library.subject_map(f.session.subject_id).unwrap();
        assert!(
            map.prerequisites
                .iter()
                .any(|e| e.parent_id == closures && e.child_id == concept.id)
        );
    }

    #[test]
    fn rate_review_schedules_a_focus_concept_once() {
        let mut f = fixture();
        let effects = f.effects;
        let refused = call(
            &mut f,
            "rate_review",
            json!({ "concept_id": effects, "rating": "good", "reason": "x" }),
        );
        assert!(
            !refused.ok && refused.text.contains("level 0"),
            "{}",
            refused.text
        );

        f.library
            .set_level(effects, Level::new(3).unwrap(), "taught", None)
            .unwrap();
        let outcome = call(
            &mut f,
            "rate_review",
            json!({ "concept_id": effects, "rating": "again", "reason": "lost the cleanup order" }),
        );
        assert!(outcome.ok, "{}", outcome.text);
        assert!(
            outcome
                .text
                .starts_with("Rated Effects Again. Next check on ")
        );
        assert!(outcome.text.contains("probe whether the gap is real"));
        let Some(Change::Rated { rated }) = outcome.change else {
            panic!()
        };
        assert_eq!(rated.review.session_id, Some(f.session.id));

        let twice = call(
            &mut f,
            "rate_review",
            json!({ "concept_id": effects, "rating": "good", "reason": "x" }),
        );
        assert!(!twice.ok && twice.text.contains("already rated Again"));
    }

    #[test]
    fn rate_review_is_for_focus_concepts_only() {
        let mut f = fixture();
        let closures = f.closures;
        f.library
            .set_level(closures, Level::new(3).unwrap(), "known", None)
            .unwrap();
        let outcome = call(
            &mut f,
            "rate_review",
            json!({ "concept_id": closures, "rating": "good", "reason": "x" }),
        );
        assert!(!outcome.ok && outcome.text.contains("not in this session's focus"));
        let effects = f.effects;
        for rating in ["perfect", "Good"] {
            let outcome = call(
                &mut f,
                "rate_review",
                json!({ "concept_id": effects, "rating": rating, "reason": "x" }),
            );
            assert!(!outcome.ok, "{rating} should be refused");
        }
    }

    #[test]
    fn end_session_waits_until_known_concepts_are_scheduled() {
        let mut f = fixture();
        let effects = f.effects;
        f.library
            .set_level(effects, Level::new(2).unwrap(), "followed", None)
            .unwrap();
        let refused = call(&mut f, "end_session", json!({ "note": "Done." }));
        assert!(!refused.ok);
        assert!(
            refused.text.contains("[2] Effects (level 2)"),
            "{}",
            refused.text
        );

        call(
            &mut f,
            "rate_review",
            json!({ "concept_id": effects, "rating": "hard", "reason": "nudged" }),
        );
        assert!(call(&mut f, "end_session", json!({ "note": "Done." })).ok);
    }

    #[test]
    fn end_session_saves_the_note() {
        let mut f = fixture();
        let outcome = call(&mut f, "end_session", json!({ "note": "Covered cleanup." }));
        assert!(outcome.ok, "{}", outcome.text);
        assert!(outcome.text.contains("sessions/"));
        let Some(Change::SessionEnded { session }) = outcome.change else {
            panic!()
        };
        assert!(session.ended);
    }
}
