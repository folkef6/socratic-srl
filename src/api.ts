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

export type Concept = {
  id: number;
  area_id: number;
  name: string;
  scope: string;
  level: number;
  due_at: number | null;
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

export type Change =
  | { kind: "level_changed"; change: LevelChange; concept: string }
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
  /** The areas the focus concepts belong to, in the map's order. */
  areas: Area[];
  messages: Message[];
  changes: Change[];
  note_edits: NoteEdit[];
  note: string | null;
  running: boolean;
  proposal: Structure | null;
};

export type Effort = "low" | "medium" | "high" | "xhigh" | "max";
export type Settings = { model: string; effort: Effort };
export type SettingsView = { settings: Settings; models: { id: string; label: string }[] };

export type UnendedSession = { session: Session; subject: string; focus: string[]; running: boolean };

export const api = {
  listSubjects: () => invoke<Subject[]>("list_subjects"),
  createSubject: (name: string, goal: string) => invoke<Subject>("create_subject", { name, goal }),
  subjectMap: (subjectId: number) => invoke<SubjectMap>("subject_map", { subjectId }),
  readNote: (path: string) => invoke<string>("read_note", { path }),
  unendedSessions: () => invoke<UnendedSession[]>("unended_sessions"),
  startSession: (subjectId: number, kind: SessionKind, focus: number[]) =>
    invoke<Session>("start_session", { subjectId, kind, focus }),
  resumeSession: (sessionId: number) => invoke<void>("resume_session", { sessionId }),
  sendMessage: (sessionId: number, text: string) => invoke<Message>("send_message", { sessionId, text }),
  requestEnd: (sessionId: number) => invoke<Message>("request_end", { sessionId }),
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

export const LEVEL_MEANINGS = [
  "unaware",
  "heard of it",
  "can follow along",
  "can do with help",
  "can do independently",
  "can teach it",
];

export function errorText(error: unknown): string {
  return typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
}

export function formatDate(ms: number): string {
  return new Date(ms).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });
}
