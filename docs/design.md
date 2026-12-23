# Socratic SRL - Design Document

Status: draft, being implemented (§15). This is the base for future sessions. Update it as decisions change.

Working name: **Socratic SRL** (Socratic tutoring + spaced repetition learning).

## 1. Motivation

Dynamic Anki works well for facts. But knowing a fact is not the same as understanding it. You can recall "`useEffect` cleanup runs before the next effect" and still be unable to say why React needs a cleanup at all, or predict what a component logs.

The `socratic-tutor` skill does what is missing: it breaks a subject into sub-skills, places you on a 0-5 level per sub-skill, and teaches by asking questions that make you reason, predict and explain. In practice it works very well. Its weakness is that it only lives for one conversation: the skill map, the notes and the misconceptions it found are gone when the chat ends, unless you paste a "save state" block back in by hand. Its "spaced review" only spans a single session.

This app gives the tutor a memory that lasts, and adds real spaced repetition across days and months, so that what you understood in a session stays understood.

The app is there to support learning in the long run, not to police it. It keeps rules light, makes every change visible, and never locks anything: every suggestion is a nudge. Mistakes in levels or ratings are corrected by the next check, not prevented by gates.

## 2. Core idea

- A **subject** (e.g. frontend development) is split into **areas** (React, CSS layout, browser internals), and each area into **concepts** (the `useEffect` lifecycle, stacking contexts).
- Each concept has two separate numbers:
  - a **level** (0-5): how *deep* your understanding is,
  - a **retention state** (FSRS): how *durable* it is, and so when to check it again.
- Each subject, area and concept also has a **markdown note**: what you understand, your misconceptions, open threads. Notes are the tutor's memory in prose. The numbers live in a database.
- You learn in **sessions**: Socratic conversations with Claude inside the app. Claude starts by reading your notes and map, updates them as the session goes, and writes a session note at the end.
- Concepts come back for **checks** on an FSRS schedule. A check is a short, unannounced test of whether the understanding is still there, not a lesson.

## 3. Key decisions

| Decision | Choice | Rationale |
|---|---|---|
| Relation to Dynamic Anki | A separate app. No integration for now. | The unit is different (a conversation about a concept, not a fact). Exporting facts from a session as a Dynamic Anki deck is a possible later feature. |
| App platform | **Tauri 2** desktop app, Rust backend, React + TypeScript frontend | Same stack as Dynamic Anki. A GUI app, not a Claude Code plugin. |
| Claude access | The **Claude Agent SDK** in a long-lived Node sidecar, using the logged-in Claude subscription | No API key, usage comes from the subscription. Same approach as Dynamic Anki's generator. |
| Where sessions happen | In the app's own chat screen | One place for learning, notes and progress. |
| Content vs metadata | **Markdown files** for prose (subject, area, concept and session notes). **SQLite** for what the app computes on (structure, levels, schedule, logs, transcripts). | Claude reads and edits markdown naturally, and you can read and edit the notes in any editor or keep them in git. |
| One place per fact | Every piece of information lives either in a note or in the database, never both | Two copies drift apart, and then neither can be trusted. Levels and due dates are never written into notes. |
| How Claude changes state | Notes: the SDK's built-in `Read`, `Glob`, `Grep` and `Edit`, limited to the notes folder. Metadata: our own tools, forwarded to Rust. | Claude is good at editing markdown with its own tools. All database writes go through Rust. |
| Level vs retention | Stored separately per concept | Depth and durability are different. You can be at level 4 on closures and still have it fade in two months. |
| Level changes | Claude changes levels freely, with a short reason that is logged and shown. No enforced rules. | The spaced checks correct a level set too high. Hard gates would only add friction. "Levels are earned" stays as guidance in the tutor's instructions. |
| Scheduler | FSRS via the `fsrs` crate, one memory state per concept, desired retention **0.8** by default | 80% fits here: "the chance you would pass a check on this concept today". Lower than for facts because a check costs minutes, not seconds. |
| Daily load | No cap: everything due is offered, least likely to be recalled first, and the overview shows the next six days. *Later* puts a check off until tomorrow | You decide how much to do each day. Skipping is always fine: a skipped concept stays due and near the top. Putting one off only clears it from today's list: it is not a review, so the memory state and due date stay as they were. An earlier version had a budget of checks and deep dives a day; it was dropped. |
| Statistics | None for their own sake: no streak, no average level, no chance of recall per concept | They measure the app, not the understanding. The screens show what helps you choose what to do next: levels in words, when a concept was last checked, and when its next check is. |
| Transcripts | Kept in full in the database | To read past sessions, to resume an interrupted one, and to check the tutor's judgement afterwards. |
| Running code | Not in the first version | The SDK can do it (tools plus a working folder), but Claude predicting output is good enough for now. Room is left for it (§12). |
| Model | Claude Opus 5.5 (`claude-opus-5-5`) for sessions at medium effort, both settings | Strict, honest judgement of your answers is the core of the product. Worth the usage. Medium effort keeps replies quick, since most turns are short questions. |

## 4. Concepts

- **Subject** - a broad thing you want to learn, with a goal ("frontend development, to build production React apps").
- **Area** - a group of related concepts within a subject. Has a **target level** (default 4).
- **Concept** - the unit of learning and scheduling. A name, a scope, a level, a retention state, and prerequisites (other concepts).
- **Level** - 0 unaware, 1 heard of it, 2 can follow along, 3 can do with help, 4 can do independently, 5 can teach it and handle edge cases. Same scale as the skill.
- **Note** - a markdown file belonging to a subject, area, concept or session (§5).
- **Misconception** - a specific wrong belief, such as "thinks `useMemo` guarantees the value is kept". Kept as a checklist item in the concept's note, ticked when fixed, with the date it was fixed and the date a later check confirmed it.
- **Session** - one conversation, of one kind (§8), with its transcript, the concepts it focused on, and its session note.
- **Review** - one FSRS rating of a concept, written at most once per concept per session.

## 5. Notes

### 5.1 Layout

Notes live in a folder, by default `~/.local/share/<app identifier>/notes/`, which can be changed in settings (for example to a folder in git or an Obsidian vault).

```
notes/
  frontend-development/
    subject.md                         goal, Claude's overall picture of you in this subject
    react/
      area.md                          scope of the area, how its concepts connect
      useeffect-lifecycle.md           a concept note
      rendering-and-reconciliation.md
    css-layout/
      area.md
      ...
    sessions/
      2026-12-09-deep-dive-useeffect-lifecycle.md
```

The app owns file names and folders. Creating, renaming, moving and deleting subjects, areas and concepts happens in the app, which moves the files to match. The database stores each note's path.

- **File names** come from names: lowercase words joined by `-` ("useEffect lifecycle" → `useeffect-lifecycle.md`), with `+` and `#` spelled out so C, C++ and C# stay apart. A taken name gets a number (`hooks-2.md`). An area can't be called `sessions`, and a concept can't be called `area`, as file names; they get a number instead.
- **Names** are unique per subject for areas, and per *subject* (not just per area) for concepts, so a concept's name always means one concept when Claude uses it.
- **Notes have no title heading.** The name lives in the database; the file name and the app show it. Otherwise a rename would leave a stale heading in the note.
- **Deleting** moves the note or folder to `.trash/` in the notes folder instead of removing it, since notes are hard to recreate.
- **Staying in step.** Every change makes the file change first, then the database change in one transaction. If the database refuses, the file change is undone, so a row never points at a missing note and a note never lacks its row.

### 5.2 What goes in each note

A **concept note**, written by Claude and editable by you:

```markdown
# useEffect lifecycle

## What you understand
You can explain why cleanup exists, using the subscription example, and you predicted
the order of cleanup and effect correctly when the dependency changed.

## Misconceptions
- [ ] Thinks the cleanup runs only on unmount
- [x] Thought effects run during render (fixed 2026-12-09, confirmed 2026-12-15)

## Open threads
- Stale closures in effects not covered yet.

## What worked
- The chat-room subscription example made cleanup click.
```

- **Subject note** - Claude's picture of you as a learner in this subject: background, how you like to be taught, recurring patterns. Your goal is not in it: it is set in the app and kept in the database.
- **Area note** - what the area covers, and how its concepts relate.
- **Session note** - a short summary of the session: what was covered, how it went, what to pick up next time. Created by the app when the session ends (§8.2), from what Claude writes.

Every new note starts with its sections as empty headings. A note must never start empty, because Claude's `Edit` tool replaces existing text and can't write into an empty file (found in the first live session). The sections are a convention, given to Claude in its instructions, not something the app parses. The app only shows notes as rendered markdown, so the structure can evolve without code changes.

### 5.3 What does not go in notes

Levels, level history, due dates, retention, ratings and the session index. These live in the database (§11). When Claude needs them, they are put in its context or returned by a tool.

## 6. Two numbers per concept

**Level** answers "how well do you understand it". Claude changes it during sessions, with a reason. It never decays by itself.

**Retention** answers "will it still be there". It is FSRS's stability and retrievability for the concept, and decays with time like a card's.

They meet in two places:

- A failed check (rating *Again*) is a lapse in FSRS. It does not lower the level by itself, but Claude is told the check failed and is expected to probe and lower the level if the gap is real. A forgotten detail is not the same as a lost understanding.
- A concept at level 0-1 has no retention state. It enters the schedule the first time it is rated, usually at the end of the deep dive that taught it, or at the end of placement if you already knew it (level 2 or above). The app refuses a rating below level 2, and refuses `end_session` while a focus concept at level 2 or above has never been rated, so a known concept can't silently fall out of the schedule.

## 7. Level changes

Claude changes a level with the `set_level` tool, giving the new level and a one-sentence reason ("Raised to 3: explained cleanup ordering without hints"). Every change is logged with its session and reason, and shown in the session summary. Changing a level by hand is for later (§13); the schema already allows it (`level_changes.session_id` is null for one).

The app enforces nothing beyond a valid level and a non-empty reason. The tutor's instructions carry the skill's guidance as advice: levels are earned through answers you gave, not through what you were just told; a cold question is better evidence than one right after teaching; level 5 means you handled an edge case and could explain it to someone else.

If levels turn out to inflate in practice, the first response is better instructions, not rules in code.

## 8. Sessions

Three kinds:

1. **Placement** - for a new subject, or a new area within one. Claude proposes areas and concepts (you edit them), then asks 3-5 diagnostic questions per area, one at a time, easy to hard, and sets starting levels. Teaches nothing.
2. **Deep dive** - one concept (sometimes two closely related ones). Starts with a cold question about it (and about one open misconception, if any), then teaches with the Socratic loop from the skill.
3. **Check** - a subject's due concepts, interleaved. With nothing due, you can still ask for one: it covers the 3 concepts you're least likely to recall now, or a single concept you pick. For each: 2-3 questions you haven't seen, from a new angle, without warning which concept is next. No teaching beyond a short correction. A failed check suggests a deep dive on that concept.

### 8.1 What Claude is given at the start

The app builds the starting context in Rust and sends it as part of the system prompt:

- the tutoring instructions (adapted from the skill: one question at a time, no answers before 2-3 failed attempts, devil's advocate, no flattery), plus how to keep notes (§5.2),
- the subject note, and the map of areas and concepts with levels and due dates, rendered from the database,
- for each focus concept: its note, its area's note, its level and retention, its prerequisites with their levels,
- the most recent session note that touched each focus concept,
- the session kind and what it should produce.

Claude can read any other note in the subject with `Read`, `Glob` and `Grep`, and fetch metadata with the read tools (§9).

### 8.2 Ending

You end a session with a button, or Claude ends it when its goal is done. Either way Claude:

1. updates the notes of the concepts it worked on (what you understand, misconceptions, open threads),
2. rates every focus concept that hasn't had a rating,
3. calls `end_session` with the session note's text.

The app saves the session note and shows a summary screen: ratings with their reasons and when each concept comes back, level changes with reasons, how many notes Claude changed, and the session note.

### 8.3 Review ratings

A session's rating for a concept reflects the **first, cold** question on it, since that is the honest test of retention. Teaching afterwards can raise the level, but not the rating.

| Rating | Meaning |
|---|---|
| Again | Could not reconstruct the idea without being taught again |
| Hard | Got there, but with nudges or after a wrong start |
| Good | Solid and unprompted |
| Easy | Solid, fast, and handled a twist or edge case |

For a concept the learner meets for the first time in the session, there is no cold question to go by, so the rating is how well they held it at the end.

No same-day learning steps: a concept rated *Again* comes back the next day at the earliest. Review days start at 04:00 local time, as in Dynamic Anki, so a session past midnight counts as the evening's. Your own FSRS parameters can be fitted once there are enough reviews, but at about 3 a day that takes months, so the default parameters are used until then.

A concept's memory state follows from its ratings alone. Rating it moves the stored state on by one review; overriding a rating (only the latest of a concept, since later ones were given on the schedule it set) replays the history with the new rating. The `reviews` row keeps the tutor's rating as `proposed_rating` and the one that counts as `rating`.

### 8.5 The day's work

`Library::today` builds the overview. Every concept due before the end of today's review day is offered for a check, grouped by subject, least likely to be recalled first; nothing caps the number. Concepts already in an unfinished session are left out, since that session covers them. A check session covers everything due in its subject, chosen by the backend from this list (`Tutor::start_check`), not by the screen. With nothing due it covers the 3 learned concepts (level 2 or above) with the lowest recall, never-rated ones first; checking early is fine for FSRS, which counts the shorter gap. `Library::today` also lists what falls due on each of the seven review days from today; the overview shows the six after today.

*Later* puts concepts off until tomorrow (`Library::put_off`): it sets `put_off_until` to the end of today's review day and leaves `due_at` and the memory state alone, since putting a check off is not a review. A concept's next check (`Concept::next_check_at`) is the later of the two dates, and every list and screen goes by it. What is put off today is returned with the rest of the day, so it can be brought back (`Library::bring_back`) for as long as the day lasts. A check asked for with nothing else due leaves out the concepts put off, unless no others have been learned.

Each subject also gets one suggested deep dive: a concept whose latest check failed, or else the first concept below its area's target whose prerequisites are at level 3 or above, in map order. Where every concept left builds on something below level 3, it is the one with the fewest such prerequisites; the reason shown says "you already know what it builds on" only when that is so. Concepts in an unfinished session, deep-dived today or put off are skipped. When the concept it lands on is due today, there is no deep dive to suggest: the check covers it. So a failed concept has its deep dive suggested from the failure until its check is due, which is a day for a new or weak concept and longer for one that was well known. A deep dive into any concept can always be started from its subject's page.

### 8.4 Interrupted sessions

Every message is stored in the database as it arrives, so nothing is lost if the app closes. The SDK's session id is stored too. Reopening an unfinished session resumes it with the SDK's `resume`. If that fails, the stored id is cleared and the learner is told, and the next resume starts a new SDK session with the stored transcript in its system prompt.

Leaving a session is not ending it: only the tutor ends a session, with its session note, when it decides to or when you press *End session*. There is no pause button: leaving the screen or closing the app is pausing. Opening an unfinished session that isn't running continues it straight away. If the conversation breaks off while you are in it, the screen says so and offers *Reconnect*.

## 9. Claude's tools

**Notes:** the SDK's built-in `Read`, `Glob`, `Grep` and `Edit`, with the working folder set to the subject's notes folder. All other built-in tools (`Bash`, `Write`, web access) are off, and none of the learner's own Claude Code setup (settings, CLAUDE.md, MCP servers) is loaded.

A `PreToolUse` hook makes every permission decision (`sidecar/guard.ts`). A hook rather than a permission handler, because the hook runs for every call, while reads inside the working folder never ask for permission. It allows the tutor's own tools, and the note tools only on paths inside the subject's folder, resolved through symlinks so a link can't lead out. `Edit` only works on existing `.md` files: Claude does not create or delete files, since new concepts and the session note come through the app's tools, so every file has its database row. A `PostToolUse` hook reports each successful edit, which is stored in `note_edits`.

**Metadata:** our own tools, defined in the sidecar with the SDK's `tool()` and `createSdkMcpServer()`. Each handler only forwards the call to Rust and returns Rust's answer (§10).

Read:

- `get_map()` - areas, concepts, levels, due dates for the session's subject.
- `get_concept(concept_id)` - one concept's scope, level and level history, prerequisites and dependents, note path, and past session notes.

Write:

- `set_level(concept_id, level, reason)`.
- `add_concept(area_id, name, scope, prerequisite_ids)` - creates the database row and the note.
- `end_session(note)` - saves the session note and ends the session. The conversation stops after that turn, so the goodbye still arrives.
- `propose_structure(areas)` - placement only: areas, each with concepts (name, scope, prerequisites by name). The app checks it (names, duplicates, unknown prerequisites, cycles) and shows it to you in an editor. The call waits until you answer: *Save this map* applies your edited version (matching existing areas and concepts by name, adding the rest to the session's focus) and tells Claude the saved map and whether you changed it; *Ask for changes* sends your feedback back as the tool's answer, and Claude proposes again.
- `rate_review(concept_id, rating, reason)` - rates a focus concept (again, hard, good, easy) and schedules its next check (§8.3). Once per concept per session, and only from level 2. An *Again* answer reminds Claude that a failed check doesn't lower the level by itself.
- `end_session` is refused, with the list, while a focus concept at level 2 or above has never been rated (§6). A concept that was scheduled before and isn't reached in a check simply stays due.

Concepts and areas are named by id: the map shows `[12] useEffect lifecycle`. A refused call (a concept from another subject, a level of 9, an empty reason) comes back to Claude as a tool error that explains what to do instead.

What Claude changes (level changes, ratings, note edits) is stored as it happens and shown in the session summary. During a check, the session header counts the concepts rated so far. The first version keeps the session screen to the conversation: an earlier live side panel was dropped, together with correcting the tutor during a session.

## 10. Architecture

```
┌──────────────── Tauri app ──────────────────┐
│ Frontend (React + TS)                        │
│   home · subject map · concept · session     │
│            │ tauri commands / events         │
│ Rust backend                                 │
│   ├─ SQLite (rusqlite)                       │
│   ├─ Notes folder (markdown files)           │
│   ├─ Scheduler (fsrs crate)                  │
│   ├─ Session orchestration, context builder  │
│   └─ Sidecar client ──────────────┐          │
└───────────────────────────────────┼──────────┘
                                    │ JSON lines over stdin/stdout, both ways
                      Node sidecar: Claude Agent SDK → Claude
                      (built-in note tools on the notes folder,
                       in-process MCP tools forward to Rust)
```

- **Workspace.** A Cargo workspace like Dynamic Anki: `core` (database, notes, scheduler, context building, all testable without Tauri) and `src-tauri` (commands, sidecar process). The frontend in `src/`, the sidecar in `sidecar/`.
- **Sidecar protocol.** Newline-delimited JSON, like Dynamic Anki's generator, but a session is a conversation, not a single request, and messages flow both ways:
  - Rust → sidecar: `start` (system prompt, model, effort, notes folder, optional resume id, opening message), `user_message`, `tool_result` (call id, ok, text), `stop`.
  - Sidecar → Rust: `started` (the SDK's session id), `text_delta` (streamed text), `turn_complete` (the whole reply of a turn, text blocks around tool calls joined), `turn_failed`, `tool_call` (call id, name, input), `note_edited` (path, old and new text), `closed` (optional error).
  The full protocol is at the top of `sidecar/index.ts`. A session is one live `query()` whose `prompt` is an async queue the sidecar pushes your messages into. `includePartialMessages` gives the streamed text. The tutor speaks first: `start` carries an opening message from the app, marked "(App: ...)", which is not stored in the transcript.
- **Scheduler.** `core/src/schedule.rs` wraps the `fsrs` crate: ratings, memory states, recall, and the review-day calendar. `core/src/library/reviews.rs` stores ratings and keeps each concept's state and due date in step with them; `core/src/library/today.rs` works out the day's checks and suggestions (§8.5).
- **Rust side.** `core/src/sidecar.rs` runs the process and routes each session's messages to its own channel. `core/src/tutor/` builds the system prompt (`context.rs`, with the instructions in `instructions.md`), carries out tool calls (`tools.rs`), and runs each session (`mod.rs`): storing the transcript, applying tool calls, and reporting `TutorEvent`s for the session screen. `core/tests/fake_sidecar.mjs` speaks the protocol without Claude, for tests.
- **Tauri side.** `src-tauri/src/lib.rs` holds the library and the tutor, exposes them as commands (subjects, maps, notes, starting, resuming, sending, ending, answering a proposal, and a `session_view` with everything the session screen needs), and forwards each session's `TutorEvent`s to the frontend as one `tutor-event` event. A `TutorEvent::Error` reports something that went wrong without stopping the turn (a reply that could not be stored, say); `turn_failed` and `closed` end the turn or the conversation.
- **Frontend.** React in `src/`. `events.ts` listens once and keeps events per session until the session screen subscribes, so nothing is lost while it loads; the screen loads the stored session and then applies events, dropping repeats by id (`sessionState.ts`).
- **Rust owns all state.** The sidecar holds no data. It can be restarted at any time, and the session resumed (§8.4).
- **Database location.** `~/.local/share/<app identifier>/socratic-srl.sqlite`.

## 11. Data model (first sketch)

```
subjects         id, name, goal, note_path, created_at
areas            id, subject_id, name, target_level, position, note_path
concepts         id, area_id, name, scope, level, fsrs_state (json, null = not scheduled),
                 due_at, put_off_until (null = not put off), position, note_path, created_at
concept_edges    parent_id, child_id                       -- parent is a prerequisite
sessions         id, subject_id, kind, status (active/ended), sdk_session_id,
                 started_at, ended_at, note_path
session_focus    session_id, concept_id
messages         id, session_id, role, content, created_at -- the full transcript
level_changes    id, concept_id, session_id (null = by hand), from_level, to_level,
                 reason, created_at
reviews          id, concept_id, session_id, proposed_rating, rating, reason,
                 stability_before, stability_after, created_at  -- kept for fitting FSRS later;
                                                                -- one per concept per session
note_edits       id, session_id, note_path, diff, created_at    -- what Claude changed, for the summary
settings         key, value                                     -- missing rows mean the default
```

## 12. Screens

The look follows a design made on a canvas (December 2026): a sidebar with the subjects, cool grey surfaces, one indigo accent, a small accent dot for what is due today, Space Grotesk headings over Inter text, in light and dark.

- **Sidebar** - on every screen but a session: *New subject*, the overview with the number due, each subject with when its next check is, *How it works* and *Settings*.
- **Overview** - a greeting with the date; unfinished sessions to continue; *Due today*, one row per subject with its due concepts, when the weakest was last checked, and *Later* and *Check* buttons, with *Undo* below for what is put off; *Coming up*, the next six review days with what falls due on each; *All subjects*, a table with a column per level (0 and 1 share *Not learned yet*) and the concepts' names in the cells, those due today first, three to a cell until it is opened. Checks start from *Due today* only.
- **Subject** - when it was started, its sessions and the last one; *Quick check* (only when nothing is due, greyed out until a concept reaches level 2) and *Extend the map*. *Suggested* has a check of what is due and the suggested deep dive, each with its reason in view. The map: areas as headings with how many concepts reach the target, each concept's level as a bar and in words, and its next check. A concept row opens to its scope, prerequisites, when it was last checked, note, and buttons for a deep dive or a check of that concept alone, and *Later* when it is due today. Then the subject's sessions, newest first, each with what came of it. Later: a prerequisite graph view, the subject note, editing the structure.
- **Concept** - later, if the opened row on the subject page turns out not to be enough: the level history with reasons, reviews, past sessions.
- **Session** - the chat with avatars (markdown, code blocks with highlighting, a monospace input for code answers). The header names the session; a check counts its concepts rated ("Concept 2 of 3") and a deep dive shows the concept's level and when it was last checked. The model and effort the session runs on (chosen in *Settings*, which apply when a session starts or reconnects). An *End session* button. Three dots show the tutor is working for its whole turn, also after text it already wrote while it updates levels or notes. *Esc*, or *Stop* in place of *Send*, stops the turn: what the tutor wrote so far is kept, it is told it was stopped, and changes it made before stopping stay. The skill's commands (*harder*, *easier*, *just tell me*) work when typed; they had buttons until December 2026, removed to keep the input plain.
- **Session summary** - shown when a session ends (§8.2), and when an ended session is opened from the subject page, with the full transcript a click away. Level changes are shown in words ("Can follow along → Can do with help").
- **How it works** - the forgetting curve (every check comes at the same recall, and only the gaps grow), the levels, the ratings, and that every suggestion is a nudge.
- **Settings** - the model and effort for sessions, and the desired retention (stored in the `settings` table, read whenever a session starts or continues, or a rating is given). Later: notes folder.

## 13. Later

- Running code: give Claude `Bash` and `Write` in a scratch folder per session, so it can set exercises and check what your code actually does.
- Area assessments: the skill's final mixed test once every concept in an area reaches its target level.
- Unlocking by prerequisites, as in Dynamic Anki's learning graph. In the first version prerequisites only order suggestions and give Claude context.
- Credit to prerequisites from checks of the concepts built on them.
- Exporting facts from sessions as a Dynamic Anki deck file.
- Fitting FSRS parameters to your own reviews.
- Correcting the tutor by hand: changing a rating (replaying the concept's ratings with the new one, so its schedule is as if it had been rated that way; `reviews.proposed_rating` keeps the tutor's) and changing a level.

## 14. Open questions

- How many concepts per check session, and how many questions each, before it feels like a chore?
- Should a deep dive's teaching also give a small boost to retention, or does only the cold question count (as decided in §8.3)?
- Can Claude be trusted to call the tools and update notes reliably over a long conversation, or does the app need to remind it (e.g. "no notes updated in the last 15 turns")?
- How long can a session get before the context needs compacting, and does the tutor lose track when it does?
- Notes edited outside the app while a session is running: does Claude see stale text? Probably fine, since it reads files when it needs them, but worth checking.
- Do concept notes grow too long over months? Claude may need to condense them now and then.

## 15. First version

In order, each step usable before the next:

1. Workspace, database, notes folder, and the core types with tests (subjects, areas, concepts, notes on disk, level changes). **Done:** `core/`. The full schema of §11 is in place; sessions, messages, reviews and note edits have tables but no code yet.
2. The sidecar with a live session, the note tools limited to the notes folder, and the tool round trip to Rust. **Done:** `sidecar/`, `core/src/sidecar.rs`, `core/src/tutor/`. Tried in two live sessions from the terminal.
3. Session screen: placement and deep dive, with the live side panel and the summary. **Done:** `src-tauri/`, `src/`. A home screen (unfinished sessions, subjects, a new subject starts a placement), a subject screen (areas, level bars, each concept's note, a deep dive per concept), the session screen (streamed markdown with highlighted code, a code input mode, *harder* / *easier* / *just tell me*, *End session*, unfinished sessions continuing when opened, the live side panel with the focus concepts grouped by area, level changes and note edits as diffs), the editor for proposed maps, the session note when a session ends, and a settings screen for the model and effort. The terminal example is gone.
4. Scheduling: FSRS per concept, ratings, check sessions. **Done:** `core/src/schedule.rs`, `core/src/library/reviews.rs`, `core/src/library/today.rs`, the `rate_review` tool. Not yet tried in a live session.
5. Overview, subject and session screens to the canvas design (§12). **Done:** `src/`, `core/src/library/today.rs` (the week ahead and the levels per subject), `core/src/library/history.rs` (a subject's sessions). The daily budget, the live side panel and changing ratings were dropped along the way (§3, §9, §13), and later the streak, the progress rings and each concept's chance of recall (§3). The concept screen waits until the subject page's opened rows prove too little.
