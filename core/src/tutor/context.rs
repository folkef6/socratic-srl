//! What Claude is given when a session starts (design.md §8.1): the tutoring
//! instructions, the subject's map, and the notes that matter for this session.
//! Paths shown to Claude are relative to the subject's folder, its working folder.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

use chrono::{Local, TimeZone};

use crate::error::{Error, Result};
use crate::library::{Concept, Library, Message, Role, Session, SessionKind, Subject, SubjectMap};
use crate::notes::parent;

const INSTRUCTIONS: &str = include_str!("instructions.md");

/// How many of a focus concept's latest ratings Claude is shown.
const RECENT_RATINGS: usize = 5;

/// The first message of a new session, from the app, so the tutor speaks first.
pub const OPENING: &str = "(App: The session starts now. Begin as this kind of session asks.)";

/// The first message when an interrupted session is resumed.
pub const RESUMED: &str =
    "(App: The learner is back after an interruption. Pick up where you left off, briefly.)";

/// Sent when the learner presses End session.
pub const END_REQUEST: &str = "(App: The learner wants to end the session now. Wrap up: bring the \
     notes up to date, call end_session with the session note, then say a brief goodbye.)";

/// The system prompt of a session.
pub fn system_prompt(library: &Library, session: &Session) -> Result<String> {
    let map = library.subject_map(session.subject_id)?;
    let concepts = concepts_by_id(&map);
    let mut out = String::new();

    out.push_str(INSTRUCTIONS);
    write_session(&mut out, session, &concepts);
    write_subject(&mut out, library, &map.subject)?;
    out.push_str("\n# Map\n\n");
    out.push_str(&render_map(&map));
    for &concept_id in &session.focus {
        let concept = concepts.get(&concept_id).ok_or(Error::NotFound {
            kind: "concept",
            id: concept_id,
        })?;
        write_focus(&mut out, library, &map, concept)?;
    }
    Ok(out)
}

/// The system prompt for continuing a session from its stored transcript, when the
/// SDK's own conversation can't be resumed (design.md §8.4).
pub fn resume_prompt(
    library: &Library,
    session: &Session,
    transcript: &[Message],
) -> Result<String> {
    let mut out = system_prompt(library, session)?;
    out.push_str(
        "\n# The session so far\n\nThis session was interrupted. Here is what was said before; \
         continue from there. Notes you edited then are already saved.\n",
    );
    for message in transcript {
        let speaker = match message.role {
            Role::User => "Learner",
            Role::Assistant => "You",
        };
        write!(out, "\n**{speaker}:**\n\n{}\n", message.content).unwrap();
    }
    Ok(out)
}

/// The map as text: each area with its concepts, their ids, levels and prerequisites.
pub fn render_map(map: &SubjectMap) -> String {
    let concepts = concepts_by_id(map);
    let mut out = String::new();
    if map.areas.is_empty() {
        out.push_str("The subject has no areas yet.\n");
    }
    for area_map in &map.areas {
        let area = &area_map.area;
        writeln!(
            out,
            "## {} (area {}, target level {})\n",
            area.name, area.id, area.target_level
        )
        .unwrap();
        if area_map.concepts.is_empty() {
            out.push_str("No concepts yet.\n");
        }
        for concept in &area_map.concepts {
            write!(
                out,
                "- [{}] {}: level {} ({}), {}.",
                concept.id,
                concept.name,
                concept.level,
                concept.level.meaning(),
                schedule(concept)
            )
            .unwrap();
            let parents = prerequisites_of(map, &concepts, concept.id);
            if !parents.is_empty() {
                write!(out, " Builds on: {}.", parents.join(", ")).unwrap();
            }
            if !concept.scope.is_empty() {
                write!(out, " Scope: {}", concept.scope).unwrap();
            }
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

/// A note path as Claude sees it: relative to the subject's folder.
pub(crate) fn in_subject(subject: &Subject, note_path: &str) -> String {
    let prefix = format!("{}/", parent(&subject.note_path));
    note_path
        .strip_prefix(&prefix)
        .unwrap_or(note_path)
        .to_owned()
}

/// "recall 72%, next check due 2026-12-12", or that it isn't scheduled.
pub(crate) fn schedule(concept: &Concept) -> String {
    match (concept.next_check_at, concept.recall) {
        (Some(due), Some(recall)) => format!(
            "recall {:.0}%, next check due {}",
            recall * 100.0,
            local_date(due)
        ),
        (Some(due), None) => format!("next check due {}", local_date(due)),
        (None, _) => "not scheduled for checks yet".to_owned(),
    }
}

fn write_session(out: &mut String, session: &Session, concepts: &HashMap<i64, &Concept>) {
    out.push_str("\n# This session\n\n");
    out.push_str(match session.kind {
        SessionKind::Placement => {
            "This is a **placement** session: map out the subject and find out where the learner \
             stands, without teaching.\n\n\
             1. If the map below doesn't cover what the learner wants to learn, ask one or two short \
             questions about their background and goal. Then propose areas and concepts with \
             `propose_structure`: 3 to 8 areas, each with 3 to 8 concepts, and the prerequisites \
             between them. A concept is one idea that can be taught and checked in a single \
             session. The learner sees your proposal in an editor, and the call returns once they \
             accept it (perhaps edited) or ask for changes. Don't continue before it returns.\n\
             2. Then, area by area, ask three to five diagnostic questions, one at a time, from \
             easy to hard, choosing them to reveal as many concepts' levels as possible.\n\
             3. Give every concept a starting level with `set_level`, saying what the diagnostic \
             showed. Where you infer a level from answers about related concepts, say so in the \
             reason.\n\
             4. Rate every concept you placed at level 2 or above with `rate_review`, by how \
             the diagnostic answers about it went, so it enters the schedule.\n\
             5. Write what you learned about the learner into `subject.md`, then end the session."
        }
        SessionKind::DeepDive => {
            "This is a **deep dive** into the focus concept below. Before teaching anything, ask \
             one cold question about it, and one about an open misconception from its note if \
             there is one: the answers show what stuck since last time. Then teach with the \
             loop above until the learner can do it independently, or wants to stop. Before \
             ending, rate the concept with `rate_review` if it is at level 2 or above: by the \
             cold question if it was scheduled before, otherwise by how well the learner held \
             it at the end."
        }
        SessionKind::Check => {
            "This is a **check** of the focus concepts below: is the understanding still \
             there? They are the concepts due, or, when the learner asked for a check with \
             nothing due, the ones they chose or are least likely to recall now. For each, ask two or three questions the learner hasn't \
             seen, from a new angle, mixing the concepts, without saying which one comes next. \
             Don't teach beyond a short correction. Rate each concept with `rate_review` as soon \
             as its questions are done, by how the first one went. If a concept has clearly \
             slipped, lower its level if the gap is real, and add it to the note's open threads \
             so a deep dive can follow. A concept you don't get to stays due; don't rate it."
        }
    });
    let focus: Vec<String> = session
        .focus
        .iter()
        .filter_map(|id| concepts.get(id))
        .map(|concept| format!("[{}] {}", concept.id, concept.name))
        .collect();
    if !focus.is_empty() {
        write!(out, "\n\nFocus: {}.", focus.join(", ")).unwrap();
    }
    write!(out, "\n\nToday is {}.\n", Local::now().format("%Y-%m-%d")).unwrap();
}

fn write_subject(out: &mut String, library: &Library, subject: &Subject) -> Result<()> {
    write!(out, "\n# Subject: {}\n\n", subject.name).unwrap();
    if !subject.goal.is_empty() {
        writeln!(out, "The learner's goal: {}\n", subject.goal).unwrap();
    }
    write_note(out, library, subject, &subject.note_path)
}

fn write_focus(
    out: &mut String,
    library: &Library,
    map: &SubjectMap,
    concept: &Concept,
) -> Result<()> {
    let concepts = concepts_by_id(map);
    let area = map
        .areas
        .iter()
        .find(|area_map| area_map.area.id == concept.area_id)
        .map(|area_map| &area_map.area)
        .ok_or(Error::NotFound {
            kind: "area",
            id: concept.area_id,
        })?;

    write!(out, "\n# Focus: {} [{}]\n\n", concept.name, concept.id).unwrap();
    writeln!(
        out,
        "Area: {}. Level {} ({}), {}.",
        area.name,
        concept.level,
        concept.level.meaning(),
        schedule(concept)
    )
    .unwrap();
    if !concept.scope.is_empty() {
        writeln!(out, "Scope: {}", concept.scope).unwrap();
    }
    let parents = prerequisites_of(map, &concepts, concept.id);
    if !parents.is_empty() {
        writeln!(out, "Builds on: {}.", parents.join(", ")).unwrap();
    }

    let reviews = library.reviews_of(concept.id)?;
    if !reviews.is_empty() {
        let recent: Vec<String> = reviews
            .iter()
            .rev()
            .take(RECENT_RATINGS)
            .map(|r| format!("{} on {}", r.rating.label(), local_date(r.created_at)))
            .collect();
        writeln!(out, "Latest ratings, newest first: {}.", recent.join(", ")).unwrap();
    }
    out.push('\n');

    write_note(out, library, &map.subject, &concept.note_path)?;
    write_note(out, library, &map.subject, &area.note_path)?;
    if let Some(session) = library.latest_session_with_note(concept.id)? {
        let path = session
            .note_path
            .as_deref()
            .expect("selected for having a note");
        out.push_str("The last session about it:\n\n");
        write_note(out, library, &map.subject, path)?;
    }
    Ok(())
}

/// A note's path and text, marked so Claude can tell where it starts and ends.
fn write_note(
    out: &mut String,
    library: &Library,
    subject: &Subject,
    note_path: &str,
) -> Result<()> {
    let text = match library.notes().read(note_path) {
        Ok(text) if text.trim().is_empty() => "(empty)".to_owned(),
        Ok(text) => text.trim_end().to_owned(),
        Err(Error::NoteNotFound(_)) => "(missing: the file was removed outside the app)".to_owned(),
        Err(e) => return Err(e),
    };
    write!(
        out,
        "<note path=\"{}\">\n{}\n</note>\n\n",
        in_subject(subject, note_path),
        text
    )
    .unwrap();
    Ok(())
}

fn concepts_by_id(map: &SubjectMap) -> HashMap<i64, &Concept> {
    map.areas
        .iter()
        .flat_map(|area_map| &area_map.concepts)
        .map(|concept| (concept.id, concept))
        .collect()
}

/// "[10] Closures (level 3)" for each prerequisite of a concept, in id order.
fn prerequisites_of(
    map: &SubjectMap,
    concepts: &HashMap<i64, &Concept>,
    concept_id: i64,
) -> Vec<String> {
    let parents: BTreeSet<i64> = map
        .prerequisites
        .iter()
        .filter(|edge| edge.child_id == concept_id)
        .map(|edge| edge.parent_id)
        .collect();
    parents
        .into_iter()
        .filter_map(|id| concepts.get(&id))
        .map(|parent| format!("[{}] {} (level {})", parent.id, parent.name, parent.level))
        .collect()
}

/// A moment as the learner's local date: "2026-12-12".
pub(crate) fn local_date(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|time| time.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "an unknown date".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::Level;
    use crate::library::testing::library;

    #[test]
    fn the_prompt_holds_the_map_and_the_focus_notes() {
        let (_dir, mut library) = library();
        let subject = library
            .create_subject("Frontend", "Build React apps")
            .unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let closures = library
            .create_concept(area.id, "Closures", "Functions keep their scope")
            .unwrap();
        let effects = library
            .create_concept(area.id, "useEffect lifecycle", "When effects run")
            .unwrap();
        library.add_prerequisite(closures.id, effects.id).unwrap();
        library
            .set_level(closures.id, Level::new(3).unwrap(), "placed", None)
            .unwrap();
        library
            .notes()
            .write(&subject.note_path, "Prefers examples first.")
            .unwrap();
        library
            .notes()
            .write(
                &effects.note_path,
                "## Misconceptions\n- [ ] Cleanup only on unmount",
            )
            .unwrap();
        library.notes().write(&area.note_path, "").unwrap();

        let earlier = library
            .create_session(subject.id, SessionKind::DeepDive, &[effects.id])
            .unwrap();
        library
            .end_session(earlier.id, "Started on cleanup ordering.")
            .unwrap();

        let session = library
            .create_session(subject.id, SessionKind::DeepDive, &[effects.id])
            .unwrap();
        let prompt = system_prompt(&library, &session).unwrap();

        assert!(prompt.starts_with(INSTRUCTIONS));
        assert!(prompt.contains("**deep dive**"));
        assert!(prompt.contains("Focus: [2] useEffect lifecycle."));
        assert!(prompt.contains("The learner's goal: Build React apps"));
        assert!(prompt.contains("<note path=\"subject.md\">\nPrefers examples first.\n</note>"));
        assert!(prompt.contains(
            "- [1] Closures: level 3 (can do with help), not scheduled for checks yet. Scope: Functions keep their scope"
        ));
        assert!(prompt.contains("Builds on: [1] Closures (level 3)."));
        assert!(prompt.contains(
            "<note path=\"react/useeffect-lifecycle.md\">\n## Misconceptions\n- [ ] Cleanup only on unmount\n</note>"
        ));
        assert!(prompt.contains("<note path=\"react/area.md\">\n(empty)\n</note>"));
        assert!(prompt.contains("The last session about it:"));
        assert!(prompt.contains("Started on cleanup ordering."));
    }

    #[test]
    fn a_missing_note_is_said_to_be_missing() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        let hooks = library.create_concept(area.id, "Hooks", "").unwrap();
        std::fs::remove_file(library.notes().resolve(&hooks.note_path).unwrap()).unwrap();

        let session = library
            .create_session(subject.id, SessionKind::DeepDive, &[hooks.id])
            .unwrap();
        let prompt = system_prompt(&library, &session).unwrap();
        assert!(prompt.contains("<note path=\"react/hooks.md\">\n(missing"));
    }

    #[test]
    fn resuming_from_the_transcript_includes_it() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let session = library
            .create_session(subject.id, SessionKind::Placement, &[])
            .unwrap();
        library
            .add_message(session.id, Role::Assistant, "What is the DOM?")
            .unwrap();
        library
            .add_message(session.id, Role::User, "A tree of nodes")
            .unwrap();

        let prompt =
            resume_prompt(&library, &session, &library.messages(session.id).unwrap()).unwrap();
        assert!(prompt.contains("The subject has no areas yet."));
        assert!(
            prompt.contains("**You:**\n\nWhat is the DOM?\n\n**Learner:**\n\nA tree of nodes\n")
        );
    }
}
