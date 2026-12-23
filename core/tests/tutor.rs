//! The tutor end to end through a fake sidecar (`fake_sidecar.mjs`), which speaks the
//! real protocol without calling Claude. Needs `node`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use socratic_srl_core::library::{Effort, Library, ProposedConcept, Role, SessionKind};
use socratic_srl_core::sidecar::SidecarCommand;
use socratic_srl_core::tutor::{
    Change, ProposalAnswer, Tutor, TutorConfig, TutorEvent, TutorEvents,
};
use socratic_srl_core::{Level, Rating};

struct Fixture {
    _dir: tempfile::TempDir,
    library: Arc<Mutex<Library>>,
    tutor: Tutor,
    subject: i64,
    closures: i64,
}

fn fixture() -> Fixture {
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_sidecar.mjs");
    fixture_with(SidecarCommand::node(script))
}

fn fixture_with(sidecar: SidecarCommand) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut library =
        Library::open(&dir.path().join("test.sqlite"), &dir.path().join("notes")).unwrap();
    let subject = library.create_subject("Frontend", "").unwrap();
    let area = library
        .create_area(subject.id, "React", Level::DEFAULT_TARGET)
        .unwrap();
    let closures = library.create_concept(area.id, "Closures", "").unwrap();

    let library = Arc::new(Mutex::new(library));
    let tutor = Tutor::new(library.clone(), TutorConfig::new(sidecar));
    Fixture {
        _dir: dir,
        library,
        tutor,
        subject: subject.id,
        closures: closures.id,
    }
}

async fn next(events: &mut TutorEvents) -> TutorEvent {
    tokio::time::timeout(Duration::from_secs(10), events.recv())
        .await
        .expect("an event within 10 seconds")
        .expect("the session's events continue")
}

/// Skips streamed text and returns the completed turn's text.
async fn turn(events: &mut TutorEvents) -> String {
    loop {
        match next(events).await {
            TutorEvent::TextDelta { .. } => continue,
            TutorEvent::TurnComplete { message } => {
                return message.map(|m| m.content).unwrap_or_default();
            }
            other => panic!("expected the turn to complete, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_session_streams_stores_and_carries_out_tools() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::DeepDive, &[f.closures])
        .await
        .unwrap();

    // The tutor speaks first; its reply streams, then is stored.
    assert_eq!(
        next(&mut events).await,
        TutorEvent::TextDelta {
            text: "What is a".into()
        }
    );
    assert_eq!(turn(&mut events).await, "What is a closure?");
    let stored = f.library.lock().unwrap().session(session.id).unwrap();
    assert_eq!(
        stored.sdk_session_id.as_deref(),
        Some(&*format!("fake-{}", session.id))
    );

    // A level change goes through the library and shows up as a change.
    let input = format!(
        r#"{{"concept_id":{},"level":3,"reason":"explained it"}}"#,
        f.closures
    );
    f.tutor
        .send(session.id, &format!("tool:set_level:{input}"))
        .await
        .unwrap();
    match next(&mut events).await {
        TutorEvent::Change {
            change: Change::LevelChanged { change, concept },
        } => {
            assert_eq!(concept, "Closures");
            assert_eq!(change.to_level, Level::new(3).unwrap());
            assert_eq!(change.session_id, Some(session.id));
        }
        other => panic!("expected a level change, got {other:?}"),
    }
    assert_eq!(turn(&mut events).await, "ok: Closures: level 0 → 3.");

    // A refused call reaches the tutor as an error, and changes nothing.
    f.tutor
        .send(
            session.id,
            r#"tool:set_level:{"concept_id":999,"level":3,"reason":"x"}"#,
        )
        .await
        .unwrap();
    assert!(
        turn(&mut events)
            .await
            .starts_with("refused: concept 999 is not in this subject")
    );

    // A note edit is recorded with the note's path in the notes folder.
    f.tutor
        .send(session.id, "edit:react/closures.md")
        .await
        .unwrap();
    match next(&mut events).await {
        TutorEvent::NoteEdited { edit } => {
            assert_eq!(edit.note_path, "frontend/react/closures.md");
            assert_eq!((edit.old_text.as_str(), edit.new_text.as_str()), ("a", "b"));
        }
        other => panic!("expected a note edit, got {other:?}"),
    }
    assert_eq!(turn(&mut events).await, "Edited.");

    // Ending waits until the concept, now at level 3, is rated and so scheduled.
    f.tutor
        .send(
            session.id,
            r#"tool:end_session:{"note":"Covered closures."}"#,
        )
        .await
        .unwrap();
    assert!(
        turn(&mut events)
            .await
            .starts_with("refused: not ended yet: rate these focus concepts")
    );
    let input = format!(
        r#"{{"concept_id":{},"rating":"good","reason":"explained it cold"}}"#,
        f.closures
    );
    f.tutor
        .send(session.id, &format!("tool:rate_review:{input}"))
        .await
        .unwrap();
    match next(&mut events).await {
        TutorEvent::Change {
            change: Change::Rated { rated },
        } => {
            assert_eq!(rated.concept, "Closures");
            assert_eq!(rated.review.rating, Rating::Good);
            assert!(rated.due_at.is_some());
        }
        other => panic!("expected a rating, got {other:?}"),
    }
    assert!(
        turn(&mut events)
            .await
            .starts_with("ok: Rated Closures Good. Next check on ")
    );
    assert_eq!(f.tutor.view(session.id).unwrap().changes.len(), 2);

    // Ending: the note is written, the goodbye turn completes, then the session ends.
    f.tutor
        .send(
            session.id,
            r#"tool:end_session:{"note":"Covered closures."}"#,
        )
        .await
        .unwrap();
    assert!(
        turn(&mut events)
            .await
            .starts_with("ok: The session has ended")
    );
    let TutorEvent::Ended { session: ended } = next(&mut events).await else {
        panic!("expected the session to end");
    };
    assert!(ended.ended);
    let library = f.library.lock().unwrap();
    let note = ended.note_path.unwrap();
    assert_eq!(library.notes().read(&note).unwrap(), "Covered closures.\n");

    // The whole conversation is in the transcript.
    let transcript: Vec<Role> = library
        .messages(session.id)
        .unwrap()
        .iter()
        .map(|m| m.role)
        .collect();
    assert_eq!(transcript.len(), 13);
    assert_eq!(transcript[0], Role::Assistant);
    assert_eq!(transcript[1], Role::User);
    assert_eq!(
        library.concept(f.closures).unwrap().level,
        Level::new(3).unwrap()
    );
    drop(library);
    assert!(!f.tutor.is_running(session.id));
}

#[tokio::test]
async fn a_stopped_session_can_be_resumed() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::DeepDive, &[f.closures])
        .await
        .unwrap();
    turn(&mut events).await;

    f.tutor.stop(session.id).await.unwrap();
    assert_eq!(next(&mut events).await, TutorEvent::Closed { error: None });
    assert!(
        f.tutor.send(session.id, "hello?").await.is_err(),
        "not running"
    );

    let mut events = f.tutor.resume(session.id).await.unwrap();
    assert!(f.tutor.resume(session.id).await.is_err(), "already running");
    assert_eq!(turn(&mut events).await, "Welcome back.");
    f.tutor.send(session.id, "hi").await.unwrap();
    assert_eq!(turn(&mut events).await, "echo: hi");
}

#[tokio::test]
async fn an_unresumable_conversation_falls_back_to_the_transcript() {
    let f = fixture();
    let session = {
        let mut library = f.library.lock().unwrap();
        let session = library
            .create_session(f.subject, SessionKind::DeepDive, &[f.closures])
            .unwrap();
        library
            .set_sdk_session_id(session.id, Some("broken"))
            .unwrap();
        session
    };

    let mut events = f.tutor.resume(session.id).await.unwrap();
    match next(&mut events).await {
        TutorEvent::Closed { error: Some(error) } => {
            assert!(error.contains("continues from the transcript"))
        }
        other => panic!("expected the resume to fail, got {other:?}"),
    }
    assert_eq!(
        f.library
            .lock()
            .unwrap()
            .session(session.id)
            .unwrap()
            .sdk_session_id,
        None
    );

    // The next resume starts a fresh conversation, given the transcript.
    let mut events = f.tutor.resume(session.id).await.unwrap();
    assert_eq!(turn(&mut events).await, "What is a closure?");
}

#[tokio::test]
async fn a_sidecar_that_dies_at_startup_leaves_the_conversation_resumable() {
    // As when its dependencies are missing: it exits without a word about the session.
    let f = fixture_with(SidecarCommand {
        program: "node".into(),
        args: vec![
            "-e".into(),
            "process.stdin.once('data', () => process.exit(1))".into(),
        ],
    });
    let session = {
        let mut library = f.library.lock().unwrap();
        let session = library
            .create_session(f.subject, SessionKind::DeepDive, &[f.closures])
            .unwrap();
        library
            .set_sdk_session_id(session.id, Some("stored"))
            .unwrap();
        session
    };

    let mut events = f.tutor.resume(session.id).await.unwrap();
    assert_eq!(
        next(&mut events).await,
        TutorEvent::Closed {
            error: Some("the sidecar process exited".into())
        }
    );
    let stored = f.library.lock().unwrap().session(session.id).unwrap();
    assert_eq!(stored.sdk_session_id.as_deref(), Some("stored"));
}

#[tokio::test]
async fn a_failed_turn_is_not_the_tutors_reply_and_hands_the_turn_back() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::DeepDive, &[f.closures])
        .await
        .unwrap();
    assert!(f.tutor.view(session.id).unwrap().tutor_turn);
    turn(&mut events).await;
    assert!(!f.tutor.view(session.id).unwrap().tutor_turn);

    f.tutor
        .send(session.id, "fail:usage limit reached")
        .await
        .unwrap();
    assert_eq!(
        next(&mut events).await,
        TutorEvent::TurnFailed {
            error: "usage limit reached".into()
        }
    );
    // The learner's message is the last one stored, but it is their turn again.
    let view = f.tutor.view(session.id).unwrap();
    assert_eq!(view.messages.last().unwrap().role, Role::User);
    assert!(view.running && !view.tutor_turn);

    f.tutor.send(session.id, "slow:Hm").await.unwrap();
    assert!(f.tutor.view(session.id).unwrap().tutor_turn);
    next(&mut events).await;
    f.tutor.interrupt(session.id).await.unwrap();
    next(&mut events).await;
    assert!(!f.tutor.view(session.id).unwrap().tutor_turn);
}

const PROPOSAL: &str = r#"tool:propose_structure:{"areas":[{"name":"JavaScript","concepts":[{"name":"Scope"},{"name":"Closures","prerequisites":["Scope"]}]}]}"#;

#[tokio::test]
async fn a_proposed_structure_waits_for_the_learner() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::Placement, &[])
        .await
        .unwrap();
    turn(&mut events).await;

    f.tutor.send(session.id, PROPOSAL).await.unwrap();
    let TutorEvent::Proposal { structure } = next(&mut events).await else {
        panic!("expected a proposal");
    };
    assert_eq!(
        f.tutor.view(session.id).unwrap().proposal,
        Some(structure.clone())
    );

    // Asking for changes saves nothing and tells the tutor.
    f.tutor
        .answer_proposal(
            session.id,
            ProposalAnswer::Revise {
                feedback: "Add async".into(),
            },
        )
        .await
        .unwrap();
    assert!(turn(&mut events).await.contains("Add async"));
    assert_eq!(f.tutor.view(session.id).unwrap().proposal, None);

    // An edited proposal is saved, and becomes the session's focus.
    f.tutor.send(session.id, PROPOSAL).await.unwrap();
    let TutorEvent::Proposal { mut structure } = next(&mut events).await else {
        panic!("expected a proposal");
    };
    structure.areas[0].concepts.push(ProposedConcept {
        name: "Promises".into(),
        scope: String::new(),
        prerequisites: vec![],
    });
    // A broken edit is refused and the proposal keeps waiting.
    let mut broken = structure.clone();
    broken.areas[0].concepts[0].prerequisites = vec!["Closures".into()];
    assert!(
        f.tutor
            .answer_proposal(session.id, ProposalAnswer::Accept { structure: broken })
            .await
            .is_err()
    );

    f.tutor
        .answer_proposal(session.id, ProposalAnswer::Accept { structure })
        .await
        .unwrap();
    assert_eq!(
        next(&mut events).await,
        TutorEvent::Change {
            change: Change::MapExtended {
                new_areas: 1,
                new_concepts: 2
            }
        }
    );
    let reply = turn(&mut events).await;
    assert!(
        reply.contains("The learner edited your structure"),
        "{reply}"
    );
    assert!(reply.contains("Promises"));

    let view = f.tutor.view(session.id).unwrap();
    let focus: Vec<&str> = view.focus.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(focus, ["Scope", "Closures", "Promises"]);
    // Closures was already on the map, in React; the new concepts share the new area.
    let areas: Vec<i64> = view.focus.iter().map(|c| c.area_id).collect();
    assert_eq!(areas[0], areas[2]);
    assert_ne!(areas[0], areas[1]);
}

#[tokio::test]
async fn stopping_the_turn_withdraws_the_proposal() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::Placement, &[])
        .await
        .unwrap();
    turn(&mut events).await;
    f.tutor.send(session.id, PROPOSAL).await.unwrap();
    let TutorEvent::Proposal { structure } = next(&mut events).await else {
        panic!("expected a proposal");
    };

    // The stop was asked for just before the proposal arrived.
    f.tutor.interrupt(session.id).await.unwrap();
    assert_eq!(
        next(&mut events).await,
        TutorEvent::Interrupted { message: None }
    );
    assert_eq!(f.tutor.view(session.id).unwrap().proposal, None);
    // The tutor wouldn't hear of it, so it can't be accepted, and nothing is saved.
    assert!(
        f.tutor
            .answer_proposal(session.id, ProposalAnswer::Accept { structure })
            .await
            .is_err()
    );
    let map = f.library.lock().unwrap().subject_map(f.subject).unwrap();
    assert_eq!(map.areas.len(), 1);

    f.tutor.send(session.id, "hello").await.unwrap();
    assert_eq!(turn(&mut events).await, "echo: hello");
}

#[tokio::test]
async fn only_placement_sessions_propose_structures() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::DeepDive, &[f.closures])
        .await
        .unwrap();
    turn(&mut events).await;
    f.tutor.send(session.id, PROPOSAL).await.unwrap();
    assert!(
        turn(&mut events)
            .await
            .starts_with("refused: propose_structure is only for placement")
    );
}

#[tokio::test]
async fn the_view_rebuilds_the_screen_and_end_requests_are_app_messages() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::DeepDive, &[f.closures])
        .await
        .unwrap();
    turn(&mut events).await;
    let input = format!(
        r#"{{"concept_id":{},"level":2,"reason":"followed along"}}"#,
        f.closures
    );
    f.tutor
        .send(session.id, &format!("tool:set_level:{input}"))
        .await
        .unwrap();
    next(&mut events).await;
    turn(&mut events).await;

    let message = f.tutor.request_end(session.id).await.unwrap();
    assert!(
        message
            .content
            .starts_with("(App: The learner wants to end the session")
    );
    turn(&mut events).await;

    let view = f.tutor.view(session.id).unwrap();
    assert!(view.running);
    assert_eq!(view.subject.name, "Frontend");
    assert_eq!(view.focus[0].level, Level::new(2).unwrap());
    assert_eq!(view.messages.len(), 5);
    assert!(
        matches!(&view.changes[..], [Change::LevelChanged { concept, .. }] if concept == "Closures")
    );
    assert_eq!(view.note, None);
}

#[tokio::test]
async fn interrupting_stops_the_turn_and_keeps_the_session() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::DeepDive, &[f.closures])
        .await
        .unwrap();
    turn(&mut events).await;

    // The tutor has written something and is still going; the learner stops it.
    f.tutor.send(session.id, "slow:Let me think").await.unwrap();
    assert_eq!(
        next(&mut events).await,
        TutorEvent::TextDelta {
            text: "Let me think".into()
        }
    );
    f.tutor.interrupt(session.id).await.unwrap();
    match next(&mut events).await {
        TutorEvent::Interrupted {
            message: Some(message),
        } => {
            assert_eq!(message.content, "Let me think");
            assert_eq!(message.role, Role::Assistant);
        }
        other => panic!("expected the turn to be interrupted, got {other:?}"),
    }
    // What it wrote is kept in the transcript.
    let stored = f.library.lock().unwrap().messages(session.id).unwrap();
    assert_eq!(stored.last().unwrap().content, "Let me think");

    // With no turn under way, an interrupt does nothing, and the session carries on.
    f.tutor.interrupt(session.id).await.unwrap();
    f.tutor.send(session.id, "hello").await.unwrap();
    assert_eq!(turn(&mut events).await, "echo: hello");
    assert!(f.tutor.is_running(session.id));
}

#[tokio::test]
async fn a_session_shows_the_model_it_was_started_with() {
    let f = fixture();
    let (session, mut events) = f
        .tutor
        .start(f.subject, SessionKind::DeepDive, &[f.closures])
        .await
        .unwrap();
    turn(&mut events).await;
    let model = f.tutor.view(session.id).unwrap().model.unwrap();
    assert_eq!(
        (model.id.as_str(), model.label.as_str()),
        ("claude-opus-5-5", "Opus 5.5")
    );
    assert_eq!(model.effort, Effort::Medium);

    // A changed setting leaves the running session alone; it applies on resume.
    {
        let mut library = f.library.lock().unwrap();
        let mut settings = library.settings().unwrap();
        settings.model = "claude-sonnet-5-5".into();
        settings.effort = Effort::High;
        library.set_settings(&settings).unwrap();
    }
    assert_eq!(
        f.tutor.view(session.id).unwrap().model.unwrap().label,
        "Opus 5.5"
    );

    f.tutor.stop(session.id).await.unwrap();
    assert_eq!(next(&mut events).await, TutorEvent::Closed { error: None });
    assert_eq!(f.tutor.view(session.id).unwrap().model, None, "not running");

    let mut events = f.tutor.resume(session.id).await.unwrap();
    turn(&mut events).await;
    let model = f.tutor.view(session.id).unwrap().model.unwrap();
    assert_eq!(
        (model.label.as_str(), model.effort),
        ("Sonnet 5.5", Effort::High)
    );
}
