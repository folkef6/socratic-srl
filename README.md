# Socratic SRL

A desktop app for learning to understand a subject, not just remember its facts: Socratic tutoring sessions with Claude, a map of your level per concept, notes that last between sessions, and spaced repetition that brings concepts back for checks. Design: [docs/design.md](docs/design.md).

Status: early. Placement, deep-dive and check sessions work in the app, concepts are scheduled for checks with FSRS, and the overview shows what is due and the week ahead. The steps of design.md §15 are done; next is trying it in real sessions.

## Layout

- `core/` - the Rust library everything else builds on. Testable without Tauri.
  - `db.rs` and `schema/` - the SQLite database and its migrations.
  - `notes.rs` - the notes folder: file names, safe paths, the trash.
  - `library/` - subjects, areas and concepts with their notes, prerequisites, levels, ratings and sessions, keeping the database and the notes folder in step, the overview of what is due (`today.rs`), and each subject's past sessions (`history.rs`).
  - `schedule.rs` - FSRS scheduling: ratings, memory states, recall, and review days that start at 04:00.
  - `sidecar.rs` - runs the Node sidecar and routes its messages to sessions.
  - `tutor/` - running sessions: the tutor's instructions, the context it is given, its tools.
- `src-tauri/` - the desktop app: Tauri commands over the core library, and tutor events forwarded to the frontend.
- `src/` - the React frontend: the sidebar (`Shell.tsx`), the overview, subject, session, new subject, how-it-works and settings screens, the session summary, and the editor for proposed maps. `ui.tsx` holds the shared pieces; `App.css` the design tokens and styles.
- `sidecar/` - the Node process that runs Claude through the Agent SDK, on your Claude subscription.
- `scripts/` - packing the sidecar into an installed app.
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
npm --prefix sidecar test           # its path guard, and the real sidecar against a mock Claude API
```

None of the checks use your subscription.

## Installing

```sh
npm run bundle                      # an installable app for this platform
```

This packs the sidecar into the app, with its dependencies and the Node that runs the command (`scripts/pack-sidecar.mjs`), so the installed app needs neither this repository nor Node. It still uses the login of your Claude Code. To check the packed copy: `SIDECAR_DIR=$PWD/src-tauri/sidecar npm --prefix sidecar test`. A plain `npm run tauri build` leaves the sidecar out, and the app then runs the one in this repository.

Data lives in `~/.local/share/no.folkesson.socraticsrl/`: the database and the notes folder.
