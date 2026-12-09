//! The tutor end to end through a fake sidecar (`fake_sidecar.mjs`), which speaks the
//! real protocol without calling Claude. Needs `node`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use socratic_srl_core::Level;
use socratic_srl_core::library::{Library, Role, SessionKind};
use socratic_srl_core::sidecar::SidecarCommand;
use socratic_srl_core::tutor::{Change, Tutor, TutorConfig, TutorEvent, TutorEvents};

struct Fixture {
    _dir: tempfile::TempDir,
    library: Arc<Mutex<Library>>,
    tutor: Tutor,
    subject: i64,
    closures: i64,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut library =
        Library::open(&dir.path().join("test.sqlite"), &dir.path().join("notes")).unwrap();
    let subject = library.create_subject("Frontend", "").unwrap();
    let area = library
        .create_area(subject.id, "React", Level::DEFAULT_TARGET)
        .unwrap();
    let closures = library.create_concept(area.id, "Closures", "").unwrap();

    let library = Arc::new(Mutex::new(library));
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_sidecar.mjs");
    let tutor = Tutor::new(
        library.clone(),
        TutorConfig::new(SidecarCommand::node(script)),
    );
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
    assert_eq!(transcript.len(), 9);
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
