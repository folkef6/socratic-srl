//! Running tutoring sessions (design.md §8): starting and resuming them in the sidecar,
//! keeping their transcripts, carrying out the tutor's tool calls, and reporting what
//! happens as [`TutorEvent`]s for the session screen.

pub mod context;
pub mod tools;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::error::{Error, Result};
use crate::library::{
    Concept, Effort, Library, Message, NoteEdit, Role, Session, SessionKind, Structure, Subject,
    model_label,
};
use crate::notes::parent;
use crate::sidecar::{FromSidecar, Sidecar, SidecarCommand, ToSidecar};
pub use tools::Change;

/// How the tutor reaches Claude. The model and effort come from the library's settings,
/// read whenever a session starts or resumes.
#[derive(Debug, Clone)]
pub struct TutorConfig {
    pub sidecar: SidecarCommand,
}

impl TutorConfig {
    pub fn new(sidecar: SidecarCommand) -> TutorConfig {
        TutorConfig { sidecar }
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
    /// The learner stopped the tutor's turn ([`Tutor::interrupt`]) and can answer.
    /// `message` is what the tutor wrote before it stopped, stored, or `None`.
    Interrupted {
        message: Option<Message>,
    },
    /// The tutor's turn ended in an error. The learner can answer or try again.
    TurnFailed {
        error: String,
    },
    /// A problem that didn't stop the turn, such as a failed database write.
    Error {
        error: String,
    },
    /// Something the tutor changed with a tool: a level, a new concept, the map.
    Change {
        change: Change,
    },
    NoteEdited {
        edit: NoteEdit,
    },
    /// The tutor proposed a structure for the subject. It waits until the learner
    /// accepts it or asks for changes ([`Tutor::answer_proposal`]).
    Proposal {
        structure: Structure,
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

/// The learner's answer to a proposed structure.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposalAnswer {
    /// Save this structure: the proposal, possibly edited.
    Accept { structure: Structure },
    /// Don't save anything; the tutor should propose again with this in mind.
    Revise { feedback: String },
}

/// Everything the session screen shows, to build it when it opens. Later changes
/// arrive as [`TutorEvent`]s.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionView {
    pub session: Session,
    pub subject: Subject,
    pub focus: Vec<Concept>,
    pub messages: Vec<Message>,
    /// The level changes and ratings made in the session so far, in order.
    pub changes: Vec<Change>,
    pub note_edits: Vec<NoteEdit>,
    /// The session note, once the session has ended.
    pub note: Option<String>,
    /// Whether the conversation is running. A session that hasn't ended and isn't
    /// running can be resumed.
    pub running: bool,
    /// Whether the tutor's turn is under way, rather than the learner's.
    pub tutor_turn: bool,
    /// A proposed structure waiting for the learner.
    pub proposal: Option<Structure>,
    /// The model the running conversation was started with. Settings changed since
    /// apply from the next start or resume.
    pub model: Option<SessionModel>,
}

/// The model and effort a running session uses.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionModel {
    pub id: String,
    /// The model's name for the screen, such as "Opus 5.5".
    pub label: String,
    pub effort: Effort,
}

/// A session whose conversation is running.
struct Live {
    to_ui: mpsc::UnboundedSender<TutorEvent>,
    /// Whether the tutor's turn is under way: from a message to the end of the turn.
    tutor_turn: bool,
    /// A proposed structure waiting for the learner, with the tool call to answer.
    proposal: Option<(String, Structure)>,
    model: SessionModel,
}

type LiveSessions = Arc<Mutex<HashMap<i64, Live>>>;

pub struct Tutor {
    library: Arc<Mutex<Library>>,
    config: TutorConfig,
    sidecar: tokio::sync::Mutex<Option<Arc<Sidecar>>>,
    live: LiveSessions,
}

impl Tutor {
    pub fn new(library: Arc<Mutex<Library>>, config: TutorConfig) -> Tutor {
        Tutor {
            library,
            config,
            sidecar: tokio::sync::Mutex::new(None),
            live: Arc::default(),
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

    /// Starts a check in a subject: of everything due today, or with nothing due, of the
    /// concepts the learner is least likely to recall now ([`Library::check_focus`]).
    pub async fn start_check(&self, subject_id: i64) -> Result<(Session, TutorEvents)> {
        let focus = lock(&self.library).check_focus(subject_id)?;
        if focus.is_empty() {
            return Err(Error::Invalid(
                "nothing in this subject has been learned to level 2 yet, so there is nothing to \
                 check: start with a deep dive"
                    .into(),
            ));
        }
        self.start(subject_id, SessionKind::Check, &focus).await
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
        set_tutor_turn(&self.live, session_id, true);
        let sent = sidecar
            .send(&ToSidecar::UserMessage {
                session: session_id,
                text: text.to_owned(),
            })
            .await;
        if sent.is_err() {
            set_tutor_turn(&self.live, session_id, false);
        }
        sent.map(|()| message)
    }

    /// Asks the tutor to wrap up: update the notes, end the session with its note, and
    /// say goodbye. The request is part of the transcript, as an app message.
    pub async fn request_end(&self, session_id: i64) -> Result<Message> {
        self.send(session_id, context::END_REQUEST).await
    }

    /// Stops the tutor's turn under way, keeping the session: what it wrote so far is
    /// kept, Claude is told it was stopped, and the learner can answer. Changes it made
    /// before it stopped stay, but a structure it was proposing is withdrawn: nothing
    /// waits for the answer any more. Does nothing if the turn is already over.
    pub async fn interrupt(&self, session_id: i64) -> Result<()> {
        let sidecar = self.running_sidecar(session_id).await?;
        sidecar
            .send(&ToSidecar::Interrupt {
                session: session_id,
            })
            .await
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

    /// Answers the structure the tutor proposed. Accepting saves it (refused, with the
    /// proposal still waiting, if it doesn't check out) and makes its concepts the
    /// session's focus; the tutor is then shown the map with their ids.
    pub async fn answer_proposal(&self, session_id: i64, answer: ProposalAnswer) -> Result<()> {
        let sidecar = self.running_sidecar(session_id).await?;
        let (call, proposed, to_ui) = {
            let mut live = lock(&self.live);
            let session = live
                .get_mut(&session_id)
                .ok_or_else(|| Error::Invalid("the session isn't running".into()))?;
            let (call, proposed) = session
                .proposal
                .take()
                .ok_or_else(|| Error::Invalid("there is no proposal waiting".into()))?;
            (call, proposed, session.to_ui.clone())
        };

        let text = match answer {
            ProposalAnswer::Accept { structure } => {
                let applied = {
                    let mut library = lock(&self.library);
                    apply_proposal(&mut library, session_id, &structure)
                };
                match applied {
                    Ok((change, map)) => {
                        let _ = to_ui.send(TutorEvent::Change { change });
                        let edited = if structure == proposed {
                            "The learner accepted your structure as proposed."
                        } else {
                            "The learner edited your structure, then accepted it. Go by the map \
                             below, not by your proposal."
                        };
                        format!(
                            "{edited} It is saved, and its concepts are this session's focus. The map, \
                             with the ids to use:\n\n{map}"
                        )
                    }
                    Err(error) => {
                        // Still waiting, unless the turn was stopped meanwhile: the
                        // learner can fix it and accept again.
                        if let Some(session) = lock(&self.live).get_mut(&session_id)
                            && session.tutor_turn
                        {
                            session.proposal = Some((call, proposed));
                        }
                        return Err(error);
                    }
                }
            }
            ProposalAnswer::Revise { feedback } => format!(
                "The learner wants changes before accepting anything. Their feedback:\n\n{}\n\n\
                 Propose the structure again with propose_structure.",
                feedback.trim()
            ),
        };
        sidecar
            .send(&ToSidecar::ToolResult {
                call,
                ok: true,
                text,
            })
            .await
    }

    /// Everything the session screen needs to show a session.
    pub fn view(&self, session_id: i64) -> Result<SessionView> {
        let library = lock(&self.library);
        let session = library.session(session_id)?;
        let subject = library.subject(session.subject_id)?;
        let focus: Vec<Concept> = session
            .focus
            .iter()
            .map(|&id| library.concept(id))
            .collect::<Result<_>>()?;
        let mut changes: Vec<(i64, Change)> = library
            .level_changes_in_session(session_id)?
            .into_iter()
            .map(|(change, concept)| (change.created_at, Change::LevelChanged { change, concept }))
            .collect();
        changes.extend(
            library
                .reviews_in_session(session_id)?
                .into_iter()
                .map(|rated| (rated.review.created_at, Change::Rated { rated })),
        );
        changes.sort_by_key(|(at, _)| *at);
        let changes = changes.into_iter().map(|(_, change)| change).collect();
        let note = match &session.note_path {
            Some(path) => Some(library.notes().read(path)?),
            None => None,
        };
        let (running, tutor_turn, proposal, model) = match lock(&self.live).get(&session_id) {
            Some(live) => (
                true,
                live.tutor_turn,
                live.proposal.as_ref().map(|(_, s)| s.clone()),
                Some(live.model.clone()),
            ),
            None => (false, false, None, None),
        };
        Ok(SessionView {
            messages: library.messages(session_id)?,
            note_edits: library.note_edits(session_id)?,
            session,
            subject,
            focus,
            changes,
            note,
            running,
            tutor_turn,
            proposal,
            model,
        })
    }

    pub fn is_running(&self, session_id: i64) -> bool {
        lock(&self.live).contains_key(&session_id)
    }

    async fn launch(
        &self,
        session: &Session,
        system: String,
        notes_dir: PathBuf,
        resume: Option<String>,
        opening: &str,
    ) -> Result<TutorEvents> {
        let settings = lock(&self.library).settings()?;
        let (to_ui, events) = mpsc::unbounded_channel();
        {
            let mut live = lock(&self.live);
            if live.contains_key(&session.id) {
                return Err(Error::Invalid("the session is already running".into()));
            }
            live.insert(
                session.id,
                Live {
                    to_ui: to_ui.clone(),
                    tutor_turn: true,
                    proposal: None,
                    model: SessionModel {
                        label: model_label(&settings.model).to_owned(),
                        id: settings.model.clone(),
                        effort: settings.effort,
                    },
                },
            );
        }
        let sidecar = match self.sidecar().await {
            Ok(sidecar) => sidecar,
            Err(error) => {
                lock(&self.live).remove(&session.id);
                return Err(error);
            }
        };

        let from_sidecar = sidecar.subscribe(session.id);
        let runner = Runner {
            library: self.library.clone(),
            sidecar: sidecar.clone(),
            live: self.live.clone(),
            session: session.clone(),
            notes_dir: notes_dir.clone(),
            to_ui,
        };
        tokio::spawn(runner.run(from_sidecar));

        let start = ToSidecar::Start {
            session: session.id,
            model: settings.model,
            effort: settings.effort.as_str().to_owned(),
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

/// Saves an accepted structure and makes its concepts the session's focus. Returns the
/// change to show and the map to give the tutor.
fn apply_proposal(
    library: &mut Library,
    session_id: i64,
    structure: &Structure,
) -> Result<(Change, String)> {
    let subject_id = library.session(session_id)?.subject_id;
    let applied = library.apply_structure(subject_id, structure)?;
    library.add_session_focus(session_id, &applied.concept_ids)?;
    let change = Change::MapExtended {
        new_areas: applied.new_areas,
        new_concepts: applied.new_concepts,
    };
    Ok((
        change,
        context::render_map(&library.subject_map(subject_id)?),
    ))
}

/// Handles one session's messages from the sidecar until its conversation closes.
struct Runner {
    library: Arc<Mutex<Library>>,
    sidecar: Arc<Sidecar>,
    live: LiveSessions,
    session: Session,
    notes_dir: PathBuf,
    to_ui: mpsc::UnboundedSender<TutorEvent>,
}

impl Runner {
    async fn run(self, mut from_sidecar: mpsc::UnboundedReceiver<FromSidecar>) {
        // Set once the tutor has ended the session; the conversation stops after the
        // turn that did it, so the goodbye still arrives.
        let mut ended: Option<Session> = None;

        while let Some(event) = from_sidecar.recv().await {
            match event {
                FromSidecar::Started { sdk_session_id, .. } => {
                    let stored = lock(&self.library)
                        .set_sdk_session_id(self.session.id, Some(&sdk_session_id));
                    self.report(stored);
                }
                FromSidecar::TextDelta { text, .. } => self.emit(TutorEvent::TextDelta { text }),
                FromSidecar::TurnComplete { text, .. } => {
                    let message = self.store_reply(&text);
                    self.turn_over();
                    self.emit(TutorEvent::TurnComplete { message });
                    if ended.is_some() {
                        self.stop().await;
                    }
                }
                FromSidecar::TurnInterrupted { text, .. } => {
                    let message = self.store_reply(&text);
                    self.turn_over();
                    self.emit(TutorEvent::Interrupted { message });
                    // Stopped after it ended the session: the goodbye is cut short, but
                    // the session has still ended.
                    if ended.is_some() {
                        self.stop().await;
                    }
                }
                FromSidecar::TurnFailed { error, .. } => {
                    self.turn_over();
                    self.emit(TutorEvent::TurnFailed { error });
                    if ended.is_some() {
                        self.stop().await;
                    }
                }
                FromSidecar::ToolCall {
                    call, name, input, ..
                } => {
                    let outcome = if name == "propose_structure" {
                        match self.propose(&call, input) {
                            // Waiting for the learner; answered by Tutor::answer_proposal.
                            None => continue,
                            Some(refusal) => refusal,
                        }
                    } else {
                        tools::handle(&mut lock(&self.library), &self.session, &name, input)
                    };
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
                FromSidecar::Closed {
                    error,
                    resume_failed,
                    ..
                } => {
                    match ended.take() {
                        Some(session) => self.emit(TutorEvent::Ended { session }),
                        None => {
                            let error = match error {
                                Some(error) if resume_failed => Some(self.resume_failed(error)),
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
        lock(&self.live).remove(&self.session.id);
    }

    /// The tutor's turn has ended, one way or another: it is the learner's, and a
    /// structure still waiting for them has no tool call left to answer.
    fn turn_over(&self) {
        if let Some(live) = lock(&self.live).get_mut(&self.session.id) {
            live.tutor_turn = false;
            live.proposal = None;
        }
    }

    /// A proposed structure: refused at once if it can't be used, otherwise kept until
    /// the learner answers it. Returns the refusal, or `None` when it is waiting.
    fn propose(&self, call: &str, input: serde_json::Value) -> Option<tools::ToolOutcome> {
        let refuse = |text: String| {
            Some(tools::ToolOutcome {
                ok: false,
                text,
                change: None,
            })
        };
        if self.session.kind != SessionKind::Placement {
            return refuse(
                "propose_structure is only for placement sessions; add a single concept with add_concept".into(),
            );
        }
        let structure: Structure = match serde_json::from_value(input) {
            Ok(structure) => structure,
            Err(error) => return refuse(format!("invalid input: {error}")),
        };
        if let Err(error) = lock(&self.library).check_structure(self.session.subject_id, &structure)
        {
            return refuse(format!("{error}. Fix it and propose again."));
        }
        if let Some(live) = lock(&self.live).get_mut(&self.session.id) {
            live.proposal = Some((call.to_owned(), structure.clone()));
        }
        self.emit(TutorEvent::Proposal { structure });
        None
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

    /// Stores the tutor's reply of a turn, if it wrote anything. A reply that couldn't be
    /// stored is reported, and the turn is still over.
    fn store_reply(&self, text: &str) -> Option<Message> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let stored = lock(&self.library).add_message(self.session.id, Role::Assistant, text);
        match stored {
            Ok(message) => Some(message),
            Err(error) => {
                self.report::<()>(Err(error));
                None
            }
        }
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
            self.emit(TutorEvent::Error {
                error: error.to_string(),
            });
        }
    }
}

fn set_tutor_turn(live: &LiveSessions, session_id: i64, tutor_turn: bool) {
    if let Some(session) = lock(live).get_mut(&session_id) {
        session.tutor_turn = tutor_turn;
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
