# Socratic SRL

A desktop app for learning to understand a subject, not just remember its facts: Socratic tutoring sessions with Claude, a map of your level per concept, notes that last between sessions, and spaced repetition that brings concepts back for checks. Design: [docs/design.md](docs/design.md).

Status: early. Placement and deep-dive sessions work in the app, with the live side panel. Scheduling and check sessions are next (design.md §15).

## Layout

- `core/` - the Rust library everything else builds on. Testable without Tauri.
  - `db.rs` and `schema/` - the SQLite database and its migrations.
  - `notes.rs` - the notes folder: file names, safe paths, the trash.
  - `library/` - subjects, areas and concepts with their notes, prerequisites, levels and sessions, keeping the database and the notes folder in step.
  - `sidecar.rs` - runs the Node sidecar and routes its messages to sessions.
  - `tutor/` - running sessions: the tutor's instructions, the context it is given, its tools.
- `src-tauri/` - the desktop app: Tauri commands over the core library, and tutor events forwarded to the frontend.
- `src/` - the React frontend: home, subject and session screens, and the editor for proposed maps.
- `sidecar/` - the Node process that runs Claude through the Agent SDK, on your Claude subscription.
- `docs/` - the design.

## Development

Requires Rust (edition 2024), Node 24 (it runs the sidecar's TypeScript directly), and a logged-in Claude Code (`claude`), whose subscription the sidecar uses.

```sh
npm install
npm --prefix sidecar install
npm run tauri dev                   # the app, with live reload; sessions use your subscription
```

Checks:

```sh
cargo test                          # the tutor tests use a fake sidecar, no Claude needed
cargo clippy --all-targets
npm run build                       # type-check and build the frontend
npm --prefix sidecar run check      # type-check the sidecar
npm --prefix sidecar test           # its path guard
```

Data lives in `~/.local/share/no.folkesson.socraticsrl/`: the database and the notes folder.
