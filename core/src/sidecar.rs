//! The Node sidecar that runs Claude sessions through the Agent SDK, on the learner's
//! Claude subscription (`sidecar/index.ts`, design.md §10). One process serves every
//! session; messages carry the session's id, and each session gets its own channel.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;

use crate::error::{Error, Result};

/// A message to the sidecar.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToSidecar {
    Start {
        session: i64,
        model: String,
        effort: String,
        system: String,
        /// The subject's notes folder, absolute. Claude works in it and only in it.
        notes_dir: PathBuf,
        /// The SDK's session id, to continue an earlier conversation.
        resume: Option<String>,
        /// The first user message, from the app: it makes the tutor speak first.
        opening: String,
    },
    UserMessage {
        session: i64,
        text: String,
    },
    ToolResult {
        call: String,
        ok: bool,
        text: String,
    },
    /// Stops the tutor's turn under way, if there is one, and keeps the session.
    Interrupt {
        session: i64,
    },
    Stop {
        session: i64,
    },
}

/// A message from the sidecar about one session.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromSidecar {
    Started {
        session: i64,
        sdk_session_id: String,
    },
    TextDelta {
        session: i64,
        text: String,
    },
    TurnComplete {
        session: i64,
        text: String,
    },
    /// The learner stopped the turn. `text` is what the tutor wrote before it stopped.
    TurnInterrupted {
        session: i64,
        text: String,
    },
    TurnFailed {
        session: i64,
        error: String,
    },
    ToolCall {
        session: i64,
        call: String,
        name: String,
        input: serde_json::Value,
    },
    NoteEdited {
        session: i64,
        path: String,
        old_string: String,
        new_string: String,
    },
    /// The session's conversation has ended, by `Stop`, by an error, or because the
    /// sidecar process exited.
    Closed {
        session: i64,
        error: Option<String>,
        /// Whether it ended because Claude refused to continue the conversation named by
        /// `Start::resume`. Not set when something else kept it from starting.
        resume_failed: bool,
    },
}

impl FromSidecar {
    pub fn session(&self) -> i64 {
        match self {
            FromSidecar::Started { session, .. }
            | FromSidecar::TextDelta { session, .. }
            | FromSidecar::TurnComplete { session, .. }
            | FromSidecar::TurnInterrupted { session, .. }
            | FromSidecar::TurnFailed { session, .. }
            | FromSidecar::ToolCall { session, .. }
            | FromSidecar::NoteEdited { session, .. }
            | FromSidecar::Closed { session, .. } => *session,
        }
    }
}

/// How to start the sidecar process.
#[derive(Debug, Clone)]
pub struct SidecarCommand {
    pub program: OsString,
    pub args: Vec<OsString>,
}

impl SidecarCommand {
    /// `node <script>`: Node runs the TypeScript sidecar directly.
    pub fn node(script: impl Into<OsString>) -> SidecarCommand {
        SidecarCommand {
            program: "node".into(),
            args: vec![script.into()],
        }
    }

    /// The in-repo `sidecar/index.ts`, for development.
    pub fn in_repo() -> SidecarCommand {
        SidecarCommand::node(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../sidecar/index.ts"))
    }

    /// The copy an installed app carries in `dir`, along with the Node that runs it
    /// (`scripts/pack-sidecar.mjs`). `None` if it isn't there.
    pub fn packed(dir: &Path) -> Option<SidecarCommand> {
        let node = dir.join(if cfg!(windows) { "node.exe" } else { "node" });
        let script = dir.join("index.ts");
        (node.is_file() && script.is_file()).then(|| SidecarCommand {
            program: node.into(),
            args: vec![script.into()],
        })
    }
}

type Routes = Arc<Mutex<HashMap<i64, mpsc::UnboundedSender<FromSidecar>>>>;

pub struct Sidecar {
    stdin: tokio::sync::Mutex<ChildStdin>,
    routes: Routes,
    alive: Arc<AtomicBool>,
    /// Kept so the process is killed when the sidecar is dropped.
    _child: Mutex<Child>,
}

impl Sidecar {
    /// Starts the process. Must be called inside a Tokio runtime.
    pub fn spawn(command: &SidecarCommand) -> Result<Arc<Sidecar>> {
        let mut child = Command::new(&command.program)
            .args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| Error::Sidecar(format!("couldn't start {:?}: {e}", command.program)))?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");

        let routes: Routes = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        tokio::spawn(read_events(stdout, routes.clone(), alive.clone()));

        Ok(Arc::new(Sidecar {
            stdin: tokio::sync::Mutex::new(stdin),
            routes,
            alive,
            _child: Mutex::new(child),
        }))
    }

    /// Whether the process is still running, as far as its output tells.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// The messages about `session` from now on. Replaces an earlier subscription.
    pub fn subscribe(&self, session: i64) -> mpsc::UnboundedReceiver<FromSidecar> {
        let (sender, receiver) = mpsc::unbounded_channel();
        lock(&self.routes).insert(session, sender);
        receiver
    }

    pub fn unsubscribe(&self, session: i64) {
        lock(&self.routes).remove(&session);
    }

    pub async fn send(&self, message: &ToSidecar) -> Result<()> {
        let mut line = serde_json::to_string(message).expect("messages always serialize");
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        let written = async {
            stdin.write_all(line.as_bytes()).await?;
            stdin.flush().await
        };
        written
            .await
            .map_err(|e| Error::Sidecar(format!("couldn't write to the sidecar: {e}")))
    }
}

/// Routes each line of the sidecar's output to its session. When the output ends, the
/// process has exited: every subscribed session is told it closed.
async fn read_events(stdout: tokio::process::ChildStdout, routes: Routes, alive: Arc<AtomicBool>) {
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let event: FromSidecar = match serde_json::from_str(&line) {
            Ok(event) => event,
            Err(e) => {
                eprintln!("sidecar: unexpected output ({e}): {line}");
                continue;
            }
        };
        if let Some(route) = lock(&routes).get(&event.session()) {
            // A closed receiver means the session's runner is gone; nothing to do.
            let _ = route.send(event);
        }
    }
    alive.store(false, Ordering::SeqCst);
    for (session, route) in lock(&routes).drain() {
        let _ = route.send(FromSidecar::Closed {
            session,
            error: Some("the sidecar process exited".into()),
            resume_failed: false,
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packed_sidecar_runs_on_its_own_node() {
        let dir = tempfile::tempdir().unwrap();
        assert!(SidecarCommand::packed(dir.path()).is_none());
        let node = dir
            .path()
            .join(if cfg!(windows) { "node.exe" } else { "node" });
        let script = dir.path().join("index.ts");
        std::fs::write(&script, "").unwrap();
        assert!(SidecarCommand::packed(dir.path()).is_none(), "no Node");
        std::fs::write(&node, "").unwrap();
        let command = SidecarCommand::packed(dir.path()).unwrap();
        assert_eq!(command.program, node);
        assert_eq!(command.args, [script]);
    }

    #[test]
    fn messages_use_the_sidecars_field_names() {
        let start = ToSidecar::Start {
            session: 1,
            model: "m".into(),
            effort: "medium".into(),
            system: "s".into(),
            notes_dir: "/notes/frontend".into(),
            resume: None,
            opening: "o".into(),
        };
        assert_eq!(
            serde_json::to_value(&start).unwrap(),
            serde_json::json!({
                "type": "start", "session": 1, "model": "m", "effort": "medium", "system": "s",
                "notes_dir": "/notes/frontend", "resume": null, "opening": "o"
            })
        );

        let call: FromSidecar = serde_json::from_str(
            r#"{"type":"tool_call","session":2,"call":"7","name":"get_map","input":{}}"#,
        )
        .unwrap();
        assert_eq!(call.session(), 2);
        let closed: FromSidecar = serde_json::from_str(
            r#"{"type":"closed","session":2,"error":null,"resume_failed":false}"#,
        )
        .unwrap();
        assert_eq!(
            closed,
            FromSidecar::Closed {
                session: 2,
                error: None,
                resume_failed: false,
            }
        );
    }
}
