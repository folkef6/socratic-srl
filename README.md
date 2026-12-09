# Socratic SRL

A desktop app for learning to understand a subject, not just remember its facts: Socratic tutoring sessions with Claude, a map of your level per concept, notes that last between sessions, and spaced repetition that brings concepts back for checks. Design: [docs/design.md](docs/design.md).

Status: early. The core library and live tutoring sessions are built, and a session can be run in the terminal. The session screen, scheduling and the rest of the app are next (design.md §15).

## Layout

- `core/` - the Rust library everything else builds on. Testable without Tauri.
  - `db.rs` and `schema/` - the SQLite database and its migrations.
  - `notes.rs` - the notes folder: file names, safe paths, the trash.
  - `library/` - subjects, areas and concepts with their notes, prerequisites, levels and sessions, keeping the database and the notes folder in step.
  - `sidecar.rs` - runs the Node sidecar and routes its messages to sessions.
  - `tutor/` - running sessions: the tutor's instructions, the context it is given, its tools.
- `sidecar/` - the Node process that runs Claude through the Agent SDK, on your Claude subscription.
- `docs/` - the design.

## Development

Requires Rust (edition 2024), Node 24 (it runs the sidecar's TypeScript directly), and a logged-in Claude Code (`claude`), whose subscription the sidecar uses.

```sh
npm --prefix sidecar install
cargo test                          # the tutor tests use a fake sidecar, no Claude needed
cargo clippy --all-targets
npm --prefix sidecar run check      # type-check the sidecar
npm --prefix sidecar test           # its path guard
```

To try a real session in the terminal (it uses your subscription):

```sh
cargo run --example tutor -- ~/socratic-srl-try            # JavaScript / Functions / Closures
cargo run --example tutor -- ~/socratic-srl-try "Frontend" "React" "useEffect lifecycle"
```

Type `/stop` to stop without ending the session; running the same command again resumes it.
