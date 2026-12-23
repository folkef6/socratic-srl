// The backend's commands and types. The types mirror the Rust structs as serde writes
// them (core/src/library, core/src/tutor); keep the two in step.

import { invoke } from "@tauri-apps/api/core";

export type Subject = { id: number; name: string; goal: string; note_path: string; created_at: number };

export type Area = {
  id: number;
  subject_id: number;
  name: string;
  target_level: number;
  position: number;
  note_path: string;
  created_at: number;
};

export type Memory = { stability: number; difficulty: number; last_review_at: number };

export type Concept = {
  id: number;
  area_id: number;
  name: string;
  scope: string;
  level: number;
  /** The memory state from the concept's ratings; null until it is first rated. */
  memory: Memory | null;
  /** The chance of passing a check on it now, 0 to 1; null while it isn't scheduled. */
  recall: number | null;
  /** When its ratings make it due; null while it isn't scheduled. */
  due_at: number | null;
  /** When its next check is: `due_at`, or later if the check was put off. */
  next_check_at: number | null;
  position: number;
  note_path: string;
  created_at: number;
};

export type AreaMap = Area & { concepts: Concept[] };
export type Prerequisite = { parent_id: number; child_id: number };
export type SubjectMap = { subject: Subject; areas: AreaMap[]; prerequisites: Prerequisite[] };

export type SessionKind = "placement" | "deep_dive" | "check";

export type Session = {
  id: number;
  subject_id: number;
  kind: SessionKind;
  ended: boolean;
  sdk_session_id: string | null;
  started_at: number;
  ended_at: number | null;
  note_path: string | null;
  focus: number[];
};

export type Message = {
  id: number;
  session_id: number;
  role: "user" | "assistant";
  content: string;
  created_at: number;
};

export type NoteEdit = {
  id: number;
  session_id: number;
  note_path: string;
  old_text: string;
  new_text: string;
  created_at: number;
};

export type LevelChange = {
  id: number;
  concept_id: number;
  session_id: number | null;
  from_level: number;
  to_level: number;
  reason: string;
  created_at: number;
};

export type Rating = "again" | "hard" | "good" | "easy";

export type Review = {
  id: number;
  concept_id: number;
  session_id: number | null;
  /** The tutor's rating. */
  proposed_rating: Rating;
  /** The rating that counts; the same as the tutor's until ratings can be changed. */
  rating: Rating;
  reason: string;
  stability_before: number | null;
  stability_after: number;
  created_at: number;
};

export type Rated = { review: Review; concept: string; due_at: number | null };

export type Change =
  | { kind: "level_changed"; change: LevelChange; concept: string }
  | { kind: "rated"; rated: Rated }
  | { kind: "concept_added"; concept: Concept }
  | { kind: "map_extended"; new_areas: number; new_concepts: number }
  | { kind: "session_ended"; session: Session };

export type ProposedConcept = { name: string; scope: string; prerequisites: string[] };
export type ProposedArea = { name: string; concepts: ProposedConcept[] };
export type Structure = { areas: ProposedArea[] };

export type ProposalAnswer =
  | { kind: "accept"; structure: Structure }
  | { kind: "revise"; feedback: string };

export type TutorEvent =
  | { type: "text_delta"; text: string }
  | { type: "turn_complete"; message: Message | null }
  | { type: "interrupted"; message: Message | null }
  | { type: "turn_failed"; error: string }
  | { type: "error"; error: string }
  | { type: "change"; change: Change }
  | { type: "note_edited"; edit: NoteEdit }
  | { type: "proposal"; structure: Structure }
  | { type: "ended"; session: Session }
  | { type: "closed"; error: string | null };

export type SessionView = {
  session: Session;
  subject: Subject;
  focus: Concept[];
  messages: Message[];
  /** Level changes and ratings, in order. */
  changes: Change[];
  note_edits: NoteEdit[];
  note: string | null;
  running: boolean;
  proposal: Structure | null;
  /** The model the running conversation was started with; null when it isn't running. */
  model: SessionModel | null;
};

export type SessionModel = { id: string; label: string; effort: Effort };

export type Effort = "low" | "medium" | "high" | "xhigh" | "max";
export type Settings = { model: string; effort: Effort; desired_retention: number };
export type SettingsView = {
  settings: Settings;
  models: { id: string; label: string }[];
  retention_range: [number, number];
};

export type SubjectChecks = {
  subject: Subject;
  concepts: Concept[];
  /** Which of the concepts failed their latest check. */
  failed: number[];
};
export type Suggestion = {
  subject: Subject;
  concept: Concept;
  why: "failed_check" | "next_up";
  /** Whether it builds on other concepts, all of them at "can do with help" or above. */
  knows_prerequisites: boolean;
};
/** A concept in the overview's table. `due`: its check is due today, or overdue. */
export type ConceptLevel = { id: number; name: string; level: number; due: boolean };
export type SubjectProgress = {
  subject: Subject;
  /** Every concept, in map order. */
  concepts: ConceptLevel[];
  at_target: number;
  /** Concepts due for a check today. */
  due: number;
  /** When the next check falls due; in the past when something is overdue. */
  next_due_at: number | null;
  sessions: number;
  last_session_at: number | null;
};
export type DueConcept = { subject_id: number; subject: string; concept_id: number; concept: string };
export type DueDay = { starts_at: number; concepts: DueConcept[] };
export type Today = {
  /** Everything due for a check, by subject, weakest first. */
  checks: SubjectChecks[];
  /** What would be due today but is put off until tomorrow, by subject. */
  put_off: DueConcept[];
  suggestions: Suggestion[];
  subjects: SubjectProgress[];
  /** The next seven review days, today first. Today's includes what is overdue. */
  week: DueDay[];
};

export type SessionRecord = {
  session: Session;
  focus: string[];
  /** Concepts rated in the session, and how many were recalled (rated above Again). */
  rated: number;
  recalled: number;
};

export type UnendedSession = { session: Session; subject: string; focus: string[]; running: boolean };

export const api = {
  listSubjects: () => invoke<Subject[]>("list_subjects"),
  createSubject: (name: string, goal: string) => invoke<Subject>("create_subject", { name, goal }),
  subjectMap: (subjectId: number) => invoke<SubjectMap>("subject_map", { subjectId }),
  readNote: (path: string) => invoke<string>("read_note", { path }),
  unendedSessions: () => invoke<UnendedSession[]>("unended_sessions"),
  startSession: (subjectId: number, kind: SessionKind, focus: number[]) =>
    invoke<Session>("start_session", { subjectId, kind, focus }),
  startCheck: (subjectId: number) => invoke<Session>("start_check", { subjectId }),
  today: () => invoke<Today>("today"),
  putOff: (conceptIds: number[]) => invoke<void>("put_off", { conceptIds }),
  bringBack: (conceptIds: number[]) => invoke<void>("bring_back", { conceptIds }),
  sessionHistory: (subjectId: number) => invoke<SessionRecord[]>("session_history", { subjectId }),
  resumeSession: (sessionId: number) => invoke<void>("resume_session", { sessionId }),
  sendMessage: (sessionId: number, text: string) => invoke<Message>("send_message", { sessionId, text }),
  requestEnd: (sessionId: number) => invoke<Message>("request_end", { sessionId }),
  interruptSession: (sessionId: number) => invoke<void>("interrupt_session", { sessionId }),
  answerProposal: (sessionId: number, answer: ProposalAnswer) =>
    invoke<void>("answer_proposal", { sessionId, answer }),
  sessionView: (sessionId: number) => invoke<SessionView>("session_view", { sessionId }),
  settings: () => invoke<SettingsView>("settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
};

/** Messages the app sends on the learner's behalf, such as "end the session". */
export const isAppMessage = (message: Message) => message.role === "user" && message.content.startsWith("(App:");

export const KIND_LABELS: Record<SessionKind, string> = {
  placement: "Placement",
  deep_dive: "Deep dive",
  check: "Check",
};

export const RATINGS: { value: Rating; label: string; meaning: string }[] = [
  { value: "again", label: "Again", meaning: "Couldn't reconstruct it without being taught again" },
  { value: "hard", label: "Hard", meaning: "Got there, with nudges or after a wrong start" },
  { value: "good", label: "Good", meaning: "Solid and unprompted" },
  { value: "easy", label: "Easy", meaning: "Solid, fast, and handled a twist" },
];

export const ratingLabel = (rating: Rating) => RATINGS.find((r) => r.value === rating)?.label ?? rating;

/** The lowest level a concept is checked and scheduled at (`Level::SCHEDULED_FROM`). */
export const SCHEDULED_FROM = 2;

/** What each level means, as the tutor uses it (core/src/level.rs). */
export const LEVEL_MEANINGS = [
  "Unaware",
  "Heard of it",
  "Can follow along",
  "Can do with help",
  "Can do independently",
  "Can teach it",
];

export function errorText(error: unknown): string {
  return typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
}

/** Review days start at 04:00, so a session after midnight counts as the evening's (core/src/schedule.rs). */
const ROLLOVER_HOURS = 4;

/** The review day a moment falls on, as a day number. */
function reviewDay(ms: number): number {
  const d = new Date(ms - ROLLOVER_HOURS * 3_600_000);
  return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 86_400_000;
}

/** Review days from now to a moment: negative for the past. */
export const daysFromToday = (ms: number, now = Date.now()) => reviewDay(ms) - reviewDay(now);

/** A due date as people say it: "today", "tomorrow", "in 5 days", "Mar 3". Overdue is "today". */
export function formatDue(ms: number, now = Date.now()): string {
  const days = daysFromToday(ms, now);
  if (days <= 0) return "today";
  if (days === 1) return "tomorrow";
  if (days < 14) return `in ${days} days`;
  return shortDate(ms);
}

/** A past moment as people say it: "today", "yesterday", "9 days ago", "Mar 3". */
export function formatAgo(ms: number, now = Date.now()): string {
  const days = -daysFromToday(ms, now);
  if (days <= 0) return "today";
  if (days === 1) return "yesterday";
  if (days < 30) return `${days} days ago`;
  return shortDate(ms);
}

export const shortDate = (ms: number) => new Date(ms).toLocaleDateString(undefined, { month: "short", day: "numeric" });

export function greeting(now = new Date()): string {
  const hour = now.getHours();
  return hour < 5 ? "Good evening" : hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening";
}

export const capitalize = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** "A", "A and B", "A, B and C", "A, B, C and 2 more". */
export function listNames(names: string[]): string {
  const shown = names.slice(0, 3);
  const last = names.length > shown.length ? `${names.length - shown.length} more` : shown.pop();
  return shown.length > 0 ? `${shown.join(", ")} and ${last}` : (last ?? "");
}

export const plural = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;

export const percent = (fraction: number) => `${Math.round(fraction * 100)}%`;
