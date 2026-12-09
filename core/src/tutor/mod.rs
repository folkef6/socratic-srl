//! Running tutoring sessions (design.md §8): starting and resuming them in the sidecar,
//! keeping their transcripts, carrying out the tutor's tool calls, and reporting what
//! happens as [`TutorEvent`]s for the session screen.

pub mod context;
pub mod tools;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tokio::sync::mpsc;

use crate::error::{Error, Result};
use crate::library::{Library, Message, NoteEdit, Role, Session, SessionKind};
use crate::notes::parent;
use crate::sidecar::{FromSidecar, Sidecar, SidecarCommand, ToSidecar};
pub use tools::Change;

/// The model for sessions: strict, honest judgement of answers is the core of the app.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Medium keeps replies quick in conversation; most turns are short questions.
pub const DEFAULT_EFFORT: &str = "medium";

#[derive(Debug, Clone)]
pub struct TutorConfig {
    pub model: String,
    pub effort: String,
    pub sidecar: SidecarCommand,
}

impl TutorConfig {
    pub fn new(sidecar: SidecarCommand) -> TutorConfig {
        TutorConfig {
            model: DEFAULT_MODEL.to_owned(),
            effort: DEFAULT_EFFORT.to_owned(),
            sidecar,
        }
    }
}

/// What happens in a running session, in order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TutorEvent {
    /// More of the tutor's reply, as it is written.
    TextDelta {
        text: String,
    },
    /// The tutor's turn is over and the learner can answer. `message` is the stored
    /// reply, or `None` if the turn had no text.
    TurnComplete {
        message: Option<Message>,
    },
    TurnFailed {
        error: String,
    },
    /// Something the tutor changed with a tool: a level, a new concept.
    Change {
        change: Change,
    },
    NoteEdited {
        edit: NoteEdit,
    },
    /// The session ended as it should: its note is written and the tutor said goodbye.
    Ended {
        session: Session,
    },
    /// The conversation stopped without the session ending. It can be resumed.
    Closed {
        error: Option<String>,
    },
}

pub type TutorEvents = mpsc::UnboundedReceiver<TutorEvent>;

pub struct Tutor {
    library: Arc<Mutex<Library>>,
    config: TutorConfig,
    sidecar: tokio::sync::Mutex<Option<Arc<Sidecar>>>,
    /// Sessions whose conversation is running.
    running: Arc<Mutex<HashSet<i64>>>,
}

impl Tutor {
    pub fn new(library: Arc<Mutex<Library>>, config: TutorConfig) -> Tutor {
        Tutor {
            library,
            config,
            sidecar: tokio::sync::Mutex::new(None),
            running: Arc::default(),
        }
    }

    /// Starts a new session. The tutor speaks first.
    pub async fn start(
        &self,
        subject_id: i64,
        kind: SessionKind,
        focus: &[i64],
    ) -> Result<(Session, TutorEvents)> {
        let (session, system, notes_dir) = {
            let mut library = lock(&self.library);
            let session = library.create_session(subject_id, kind, focus)?;
            let system = context::system_prompt(&library, &session)?;
            let notes_dir = subject_dir(&library, &session)?;
            (session, system, notes_dir)
        };
        let events = self
            .launch(&session, system, notes_dir, None, context::OPENING)
            .await?;
        Ok((session, events))
    }

    /// Continues a session that hasn't ended, after the app closed or the conversation
    /// stopped. Uses the SDK's stored conversation when there is one, and the stored
    /// transcript otherwise (design.md §8.4).
    pub async fn resume(&self, session_id: i64) -> Result<TutorEvents> {
        let (session, system, notes_dir) = {
            let library = lock(&self.library);
            let session = library.session(session_id)?;
            if session.ended {
                return Err(Error::Invalid("the session has already ended".into()));
            }
            let system = match session.sdk_session_id {
                Some(_) => context::system_prompt(&library, &session)?,
                None => context::resume_prompt(&library, &session, &library.messages(session_id)?)?,
            };
            let notes_dir = subject_dir(&library, &session)?;
            (session, system, notes_dir)
        };
        let resume = session.sdk_session_id.clone();
        self.launch(&session, system, notes_dir, resume, context::RESUMED)
            .await
    }

    /// Sends the learner's message, and stores it in the transcript.
    pub async fn send(&self, session_id: i64, text: &str) -> Result<Message> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid("the message is empty".into()));
        }
        let sidecar = self.running_sidecar(session_id).await?;
        let message = lock(&self.library).add_message(session_id, Role::User, text)?;
        sidecar
            .send(&ToSidecar::UserMessage {
                session: session_id,
                text: text.to_owned(),
            })
            .await?;
        Ok(message)
    }

    /// Stops a session's conversation without ending the session, which can then be
    /// resumed. Ending a session is the tutor's job, with its session note.
    pub async fn stop(&self, session_id: i64) -> Result<()> {
        let sidecar = self.running_sidecar(session_id).await?;
        sidecar
            .send(&ToSidecar::Stop {
                session: session_id,
            })
            .await
    }

    pub fn is_running(&self, session_id: i64) -> bool {
        lock(&self.running).contains(&session_id)
    }

    async fn launch(
        &self,
        session: &Session,
        system: String,
        notes_dir: PathBuf,
        resume: Option<String>,
        opening: &str,
    ) -> Result<TutorEvents> {
        if !lock(&self.running).insert(session.id) {
            return Err(Error::Invalid("the session is already running".into()));
        }
        let sidecar = match self.sidecar().await {
            Ok(sidecar) => sidecar,
            Err(error) => {
                lock(&self.running).remove(&session.id);
                return Err(error);
            }
        };

        let from_sidecar = sidecar.subscribe(session.id);
        let (to_ui, events) = mpsc::unbounded_channel();
        let runner = Runner {
            library: self.library.clone(),
            sidecar: sidecar.clone(),
            running: self.running.clone(),
            session: session.clone(),
            notes_dir: notes_dir.clone(),
            resuming: resume.is_some(),
            to_ui,
        };
        tokio::spawn(runner.run(from_sidecar));

        let start = ToSidecar::Start {
            session: session.id,
            model: self.config.model.clone(),
            effort: self.config.effort.clone(),
            system,
            notes_dir,
            resume,
            opening: opening.to_owned(),
        };
        if let Err(error) = sidecar.send(&start).await {
            // Dropping the route ends the runner, which cleans up after itself.
            sidecar.unsubscribe(session.id);
            return Err(error);
        }
        Ok(events)
    }

    /// The sidecar process, started (again) if it isn't running.
    async fn sidecar(&self) -> Result<Arc<Sidecar>> {
        let mut slot = self.sidecar.lock().await;
        if let Some(sidecar) = slot.as_ref().filter(|sidecar| sidecar.is_alive()) {
            return Ok(sidecar.clone());
        }
        let sidecar = Sidecar::spawn(&self.config.sidecar)?;
        *slot = Some(sidecar.clone());
        Ok(sidecar)
    }

    async fn running_sidecar(&self, session_id: i64) -> Result<Arc<Sidecar>> {
        let not_running = || Error::Invalid("the session isn't running; resume it first".into());
        if !self.is_running(session_id) {
            return Err(not_running());
        }
        self.sidecar.lock().await.clone().ok_or_else(not_running)
    }
}

/// Handles one session's messages from the sidecar until its conversation closes.
struct Runner {
    library: Arc<Mutex<Library>>,
    sidecar: Arc<Sidecar>,
    running: Arc<Mutex<HashSet<i64>>>,
    session: Session,
    notes_dir: PathBuf,
    resuming: bool,
    to_ui: mpsc::UnboundedSender<TutorEvent>,
}

impl Runner {
    async fn run(self, mut from_sidecar: mpsc::UnboundedReceiver<FromSidecar>) {
        let mut started = false;
        // Set once the tutor has ended the session; the conversation stops after the
        // turn that did it, so the goodbye still arrives.
        let mut ended: Option<Session> = None;

        while let Some(event) = from_sidecar.recv().await {
            match event {
                FromSidecar::Started { sdk_session_id, .. } => {
                    started = true;
                    let stored = lock(&self.library)
                        .set_sdk_session_id(self.session.id, Some(&sdk_session_id));
                    self.report(stored);
                }
                FromSidecar::TextDelta { text, .. } => self.emit(TutorEvent::TextDelta { text }),
                FromSidecar::TurnComplete { text, .. } => {
                    let message = match text.trim() {
                        "" => Ok(None),
                        text => lock(&self.library)
                            .add_message(self.session.id, Role::Assistant, text)
                            .map(Some),
                    };
                    match message {
                        Ok(message) => self.emit(TutorEvent::TurnComplete { message }),
                        Err(error) => self.report::<()>(Err(error)),
                    }
                    if ended.is_some() {
                        self.stop().await;
                    }
                }
                FromSidecar::TurnFailed { error, .. } => {
                    self.emit(TutorEvent::TurnFailed { error });
                    if ended.is_some() {
                        self.stop().await;
                    }
                }
                FromSidecar::ToolCall {
                    call, name, input, ..
                } => {
                    let outcome =
                        tools::handle(&mut lock(&self.library), &self.session, &name, input);
                    match outcome.change {
                        Some(Change::SessionEnded { session }) => ended = Some(session),
                        Some(change) => self.emit(TutorEvent::Change { change }),
                        None => {}
                    }
                    let result = ToSidecar::ToolResult {
                        call,
                        ok: outcome.ok,
                        text: outcome.text,
                    };
                    let sent = self.sidecar.send(&result).await;
                    self.report(sent);
                }
                FromSidecar::NoteEdited {
                    path,
                    old_string,
                    new_string,
                    ..
                } => {
                    let note_path = self.note_path(&path);
                    let edit = lock(&self.library).record_note_edit(
                        self.session.id,
                        &note_path,
                        &old_string,
                        &new_string,
                    );
                    match edit {
                        Ok(edit) => self.emit(TutorEvent::NoteEdited { edit }),
                        Err(error) => self.report::<()>(Err(error)),
                    }
                }
                FromSidecar::Closed { error, .. } => {
                    match ended.take() {
                        Some(session) => self.emit(TutorEvent::Ended { session }),
                        None => {
                            let error = match error {
                                Some(error) if self.resuming && !started => {
                                    Some(self.resume_failed(error))
                                }
                                error => error,
                            };
                            self.emit(TutorEvent::Closed { error });
                        }
                    }
                    break;
                }
            }
        }
        self.sidecar.unsubscribe(self.session.id);
        lock(&self.running).remove(&self.session.id);
    }

    /// The SDK couldn't continue its stored conversation. Forget it, so the next resume
    /// continues from the transcript instead.
    fn resume_failed(&self, error: String) -> String {
        let cleared = lock(&self.library).set_sdk_session_id(self.session.id, None);
        self.report(cleared);
        format!(
            "{error}. The conversation couldn't be resumed; resuming again continues from the transcript."
        )
    }

    async fn stop(&self) {
        let stopped = self
            .sidecar
            .send(&ToSidecar::Stop {
                session: self.session.id,
            })
            .await;
        self.report(stopped);
    }

    /// A note path from the sidecar (absolute, or relative to the subject's folder) as
    /// stored: relative to the notes folder. Kept as given if it isn't inside it.
    fn note_path(&self, path: &str) -> String {
        let absolute = self.notes_dir.join(path);
        lock(&self.library)
            .notes()
            .relative(&absolute)
            .unwrap_or_else(|| path.to_owned())
    }

    fn emit(&self, event: TutorEvent) {
        // Nobody listening (the window closed) is fine: the session still runs and
        // everything is stored.
        let _ = self.to_ui.send(event);
    }

    /// Shows an error that doesn't stop the session, such as a failed database write.
    fn report<T>(&self, result: Result<T>) {
        if let Err(error) = result {
            self.emit(TutorEvent::TurnFailed {
                error: error.to_string(),
            });
        }
    }
}

/// The absolute path of a session's subject folder: Claude's working folder.
fn subject_dir(library: &Library, session: &Session) -> Result<PathBuf> {
    let subject = library.subject(session.subject_id)?;
    library.notes().resolve(parent(&subject.note_path))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
