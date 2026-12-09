//! A tutoring session in the terminal, through the real sidecar and Claude, until the
//! app has a session screen.
//!
//!     cargo run --example tutor -- <data folder> [subject] [area] [concept]
//!
//! The data folder holds the database and the notes. The concept (with its subject and
//! area) is created if missing; the default is JavaScript / Functions / Closures. An
//! unfinished session on the concept is resumed, otherwise a deep dive starts. Type
//! your answers; `/stop` stops the session without ending it, so it can be resumed.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use socratic_srl_core::library::{Library, SessionKind};
use socratic_srl_core::sidecar::SidecarCommand;
use socratic_srl_core::tutor::{Change, Tutor, TutorConfig, TutorEvent, TutorEvents};
use socratic_srl_core::{Level, Result};
use tokio::io::{AsyncBufReadExt, BufReader};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(data) = args.next().map(PathBuf::from) else {
        eprintln!("usage: cargo run --example tutor -- <data folder> [subject] [area] [concept]");
        std::process::exit(2);
    };
    let subject = args.next().unwrap_or_else(|| "JavaScript".into());
    let area = args.next().unwrap_or_else(|| "Functions".into());
    let concept = args.next().unwrap_or_else(|| "Closures".into());

    let mut library = Library::open(&data.join("socratic-srl.sqlite"), &data.join("notes"))?;
    let (subject_id, concept_id) = find_or_create(&mut library, &subject, &area, &concept)?;
    let unfinished = library
        .unended_sessions()?
        .into_iter()
        .find(|session| session.focus.contains(&concept_id));
    println!("Notes: {}\n", library.notes().root().display());

    let library = Arc::new(Mutex::new(library));
    let tutor = Tutor::new(library.clone(), TutorConfig::new(SidecarCommand::in_repo()));
    let (session_id, mut events) = match unfinished {
        Some(session) => {
            println!("(resuming session {})\n", session.id);
            (session.id, tutor.resume(session.id).await?)
        }
        None => {
            let (session, events) = tutor
                .start(subject_id, SessionKind::DeepDive, &[concept_id])
                .await?;
            (session.id, events)
        }
    };

    let mut input = BufReader::new(tokio::io::stdin()).lines();
    loop {
        if !print_turn(&mut events).await {
            break;
        }
        if library.lock().unwrap().session(session_id)?.ended {
            // The tutor ended the session in this turn; wait for it to close.
            print_turn(&mut events).await;
            break;
        }
        print!("\n> ");
        std::io::stdout().flush().unwrap();
        let line = input.next_line().await.unwrap_or(None);
        match line.as_deref().map(str::trim) {
            None | Some("/stop") => {
                tutor.stop(session_id).await?;
                print_turn(&mut events).await;
                break;
            }
            Some("") => continue,
            Some(text) => {
                tutor.send(session_id, text).await?;
                println!();
            }
        }
    }
    Ok(())
}

/// Prints events until the tutor's turn is over. Returns false once the session has
/// closed or ended.
async fn print_turn(events: &mut TutorEvents) -> bool {
    while let Some(event) = events.recv().await {
        match event {
            TutorEvent::TextDelta { text } => {
                print!("{text}");
                std::io::stdout().flush().unwrap();
            }
            TutorEvent::TurnComplete { .. } => {
                println!();
                return true;
            }
            TutorEvent::TurnFailed { error } => println!("\n[error: {error}]"),
            TutorEvent::Change { change } => match change {
                Change::LevelChanged { change, concept } => println!(
                    "\n[{concept}: level {} → {}. {}]",
                    change.from_level, change.to_level, change.reason
                ),
                Change::ConceptAdded { concept } => println!("\n[added concept: {}]", concept.name),
                Change::SessionEnded { .. } => {}
            },
            TutorEvent::NoteEdited { edit } => println!("\n[edited {}]", edit.note_path),
            TutorEvent::Ended { session } => {
                println!(
                    "\n[session ended; note: {}]",
                    session.note_path.unwrap_or_default()
                );
                return false;
            }
            TutorEvent::Closed { error } => {
                match error {
                    Some(error) => println!("\n[session closed: {error}]"),
                    None => println!("\n[session stopped; run again to resume it]"),
                }
                return false;
            }
        }
    }
    false
}

/// The ids of the subject and concept with these names, creating what is missing.
fn find_or_create(
    library: &mut Library,
    subject: &str,
    area: &str,
    concept: &str,
) -> Result<(i64, i64)> {
    let subject_id = match library.subjects()?.into_iter().find(|s| s.name == subject) {
        Some(found) => found.id,
        None => library.create_subject(subject, "")?.id,
    };
    let map = library.subject_map(subject_id)?;
    if let Some(found) = map
        .areas
        .iter()
        .flat_map(|a| &a.concepts)
        .find(|c| c.name == concept)
    {
        return Ok((subject_id, found.id));
    }
    let area_id = match map.areas.iter().find(|a| a.area.name == area) {
        Some(found) => found.area.id,
        None => {
            library
                .create_area(subject_id, area, Level::DEFAULT_TARGET)?
                .id
        }
    };
    Ok((subject_id, library.create_concept(area_id, concept, "")?.id))
}
