//! The desktop app: Tauri commands over the core library and tutor. Session events
//! are sent to the window as `tutor-event`, tagged with their session's id, so a
//! session screen opened (or reloaded) at any time can follow along.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use socratic_srl_core::library::{
    Library, MODELS, Message, Session, SessionKind, SessionRecord, Settings, Subject, SubjectMap,
    Today,
};
use socratic_srl_core::schedule::RETENTION_RANGE;
use socratic_srl_core::sidecar::SidecarCommand;
use socratic_srl_core::tutor::{
    ProposalAnswer, SessionView, Tutor, TutorConfig, TutorEvent, TutorEvents,
};

struct Desktop {
    library: Arc<Mutex<Library>>,
    tutor: Tutor,
}

type Cmd<T> = Result<T, String>;

fn err(error: socratic_srl_core::Error) -> String {
    error.to_string()
}

fn lock(library: &Mutex<Library>) -> MutexGuard<'_, Library> {
    library.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Serialize)]
struct TutorEventPayload {
    session_id: i64,
    event: TutorEvent,
}

/// Sends a session's events to the window until the session's conversation ends.
fn forward(app: AppHandle, session_id: i64, mut events: TutorEvents) {
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            let _ = app.emit("tutor-event", TutorEventPayload { session_id, event });
        }
    });
}

/// An unfinished session, for the home screen.
#[derive(Serialize)]
struct UnendedSession {
    session: Session,
    subject: String,
    focus: Vec<String>,
    running: bool,
}

#[tauri::command]
fn list_subjects(d: State<Desktop>) -> Cmd<Vec<Subject>> {
    lock(&d.library).subjects().map_err(err)
}

#[tauri::command]
fn create_subject(d: State<Desktop>, name: String, goal: String) -> Cmd<Subject> {
    lock(&d.library).create_subject(&name, &goal).map_err(err)
}

#[tauri::command]
fn subject_map(d: State<Desktop>, subject_id: i64) -> Cmd<SubjectMap> {
    lock(&d.library).subject_map(subject_id).map_err(err)
}

#[tauri::command]
fn read_note(d: State<Desktop>, path: String) -> Cmd<String> {
    lock(&d.library).notes().read(&path).map_err(err)
}

#[tauri::command]
fn unended_sessions(d: State<Desktop>) -> Cmd<Vec<UnendedSession>> {
    let library = lock(&d.library);
    let sessions = library.unended_sessions().map_err(err)?;
    sessions
        .into_iter()
        .map(|session| {
            let subject = library.subject(session.subject_id)?.name;
            let focus = session
                .focus
                .iter()
                .map(|&id| library.concept(id).map(|c| c.name))
                .collect::<Result<_, _>>()?;
            let running = d.tutor.is_running(session.id);
            Ok(UnendedSession {
                session,
                subject,
                focus,
                running,
            })
        })
        .collect::<Result<_, _>>()
        .map_err(err)
}

#[tauri::command]
async fn start_session(
    app: AppHandle,
    d: State<'_, Desktop>,
    subject_id: i64,
    kind: SessionKind,
    focus: Vec<i64>,
) -> Cmd<Session> {
    let (session, events) = d.tutor.start(subject_id, kind, &focus).await.map_err(err)?;
    forward(app, session.id, events);
    Ok(session)
}

/// Starts a check of everything due in a subject today, chosen by the backend.
#[tauri::command]
async fn start_check(app: AppHandle, d: State<'_, Desktop>, subject_id: i64) -> Cmd<Session> {
    let (session, events) = d.tutor.start_check(subject_id).await.map_err(err)?;
    forward(app, session.id, events);
    Ok(session)
}

#[tauri::command]
fn today(d: State<Desktop>) -> Cmd<Today> {
    lock(&d.library).today().map_err(err)
}

/// Puts concepts' checks off until tomorrow.
#[tauri::command]
fn put_off(d: State<Desktop>, concept_ids: Vec<i64>) -> Cmd<()> {
    lock(&d.library).put_off(&concept_ids).map_err(err)
}

/// Makes concepts put off due again as their ratings say.
#[tauri::command]
fn bring_back(d: State<Desktop>, concept_ids: Vec<i64>) -> Cmd<()> {
    lock(&d.library).bring_back(&concept_ids).map_err(err)
}

/// A subject's sessions, newest first, each with what came of it.
#[tauri::command]
fn session_history(d: State<Desktop>, subject_id: i64) -> Cmd<Vec<SessionRecord>> {
    lock(&d.library).session_history(subject_id).map_err(err)
}

#[tauri::command]
async fn resume_session(app: AppHandle, d: State<'_, Desktop>, session_id: i64) -> Cmd<()> {
    let events = d.tutor.resume(session_id).await.map_err(err)?;
    forward(app, session_id, events);
    Ok(())
}

#[tauri::command]
async fn send_message(d: State<'_, Desktop>, session_id: i64, text: String) -> Cmd<Message> {
    d.tutor.send(session_id, &text).await.map_err(err)
}

#[tauri::command]
async fn request_end(d: State<'_, Desktop>, session_id: i64) -> Cmd<Message> {
    d.tutor.request_end(session_id).await.map_err(err)
}

/// Stops the tutor's turn under way; the session carries on (Tutor::interrupt).
#[tauri::command]
async fn interrupt_session(d: State<'_, Desktop>, session_id: i64) -> Cmd<()> {
    d.tutor.interrupt(session_id).await.map_err(err)
}

#[tauri::command]
async fn answer_proposal(
    d: State<'_, Desktop>,
    session_id: i64,
    answer: ProposalAnswer,
) -> Cmd<()> {
    d.tutor
        .answer_proposal(session_id, answer)
        .await
        .map_err(err)
}

#[derive(Serialize)]
struct SettingsView {
    settings: Settings,
    /// The models to choose from: `{id, label}`.
    models: Vec<ModelOption>,
    /// The desired retention allowed: `[lowest, highest]`.
    retention_range: [f32; 2],
}

#[derive(Serialize)]
struct ModelOption {
    id: &'static str,
    label: &'static str,
}

#[tauri::command]
fn settings(d: State<Desktop>) -> Cmd<SettingsView> {
    Ok(SettingsView {
        settings: lock(&d.library).settings().map_err(err)?,
        models: MODELS
            .iter()
            .map(|&(id, label)| ModelOption { id, label })
            .collect(),
        retention_range: [*RETENTION_RANGE.start(), *RETENTION_RANGE.end()],
    })
}

#[tauri::command]
fn save_settings(d: State<Desktop>, settings: Settings) -> Cmd<Settings> {
    lock(&d.library).set_settings(&settings).map_err(err)
}

#[tauri::command]
fn session_view(d: State<Desktop>, session_id: i64) -> Cmd<SessionView> {
    d.tutor.view(session_id).map_err(err)
}

/// `SOCRATIC_SRL_SIDECAR` names the sidecar script; the default is the in-repo
/// `sidecar/index.ts`, which is what `tauri dev` needs.
fn sidecar_command() -> SidecarCommand {
    match std::env::var_os("SOCRATIC_SRL_SIDECAR") {
        Some(script) => SidecarCommand::node(script),
        None => SidecarCommand::in_repo(),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data: PathBuf = app.path().app_data_dir()?;
            let library = Library::open(&data.join("socratic-srl.sqlite"), &data.join("notes"))?;
            let library = Arc::new(Mutex::new(library));
            let tutor = Tutor::new(library.clone(), TutorConfig::new(sidecar_command()));
            app.manage(Desktop { library, tutor });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_subjects,
            create_subject,
            subject_map,
            read_note,
            unended_sessions,
            start_session,
            start_check,
            today,
            put_off,
            bring_back,
            session_history,
            resume_session,
            send_message,
            request_end,
            interrupt_session,
            settings,
            save_settings,
            answer_proposal,
            session_view,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the app");
}
