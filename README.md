# Socratic SRL

A desktop app for learning to understand a subject, not just remember its facts: Socratic tutoring sessions with Claude, a map of your level per concept, notes that last between sessions, and spaced repetition that brings concepts back for checks. Design: [docs/design.md](docs/design.md).

Status: early. The core library (subjects, areas, concepts, notes on disk, prerequisites, levels) is built. Sessions, scheduling and the app itself are next (design.md §15).

## Layout

- `core/` - the Rust library everything else builds on. Testable without Tauri.
  - `db.rs` and `schema/` - the SQLite database and its migrations.
  - `notes.rs` - the notes folder: file names, safe paths, the trash.
  - `library/` - subjects, areas and concepts with their notes, prerequisites and levels, keeping the database and the notes folder in step.
- `docs/` - the design.

## Development

Requires Rust (edition 2024).

```sh
cargo test
cargo clippy --all-targets
```
