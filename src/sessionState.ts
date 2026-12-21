// The session screen's state: built from the stored session (SessionView), then kept
// current by the tutor's events. Events can repeat what the stored session already
// holds (see events.ts), so everything with an id is added once.

import type { Change, Concept, Message, NoteEdit, Rated, Session, SessionView, Structure, TutorEvent } from "./api.ts";

export type ActivityItem =
  | { key: string; at: number; kind: "change"; change: Change }
  | { key: string; at: number; kind: "edit"; edit: NoteEdit };

/** `stopped`: the conversation with Claude broke off; reconnecting continues it. */
export type Status = "running" | "stopped" | "ended";

export type SessionState = {
  view: SessionView | null;
  messages: Message[];
  /** The tutor's reply as it is being written. */
  streaming: string;
  /** Whether it is the tutor's turn: writing, thinking, or using tools. */
  tutorTurn: boolean;
  /** Whether the learner asked to stop the tutor's turn, and it hasn't stopped yet. */
  stopping: boolean;
  /** The message after which the learner stopped the tutor, until they answer. Not stored. */
  stoppedAfter: number | null;
  focus: Concept[];
  /** What the tutor changed, oldest first. */
  activity: ActivityItem[];
  proposal: Structure | null;
  status: Status;
  /** Why the conversation broke off, if it said. */
  stoppedReason: string | null;
  note: string | null;
  error: string | null;
};

export type Action =
  | { type: "loaded"; view: SessionView }
  | { type: "refreshed"; view: SessionView }
  | { type: "event"; event: TutorEvent }
  | { type: "sent"; message: Message }
  | { type: "waiting" }
  | { type: "stopping" }
  | { type: "resumed" }
  | { type: "proposal_answered" }
  | { type: "failed"; error: string }
  | { type: "dismiss_error" };

export const initialState: SessionState = {
  view: null,
  messages: [],
  streaming: "",
  tutorTurn: false,
  stopping: false,
  stoppedAfter: null,
  focus: [],
  activity: [],
  proposal: null,
  status: "running",
  stoppedReason: null,
  note: null,
  error: null,
};

export function reduce(state: SessionState, action: Action): SessionState {
  switch (action.type) {
    case "loaded": {
      const { view } = action;
      const status = statusOf(view.session, view.running);
      const last = view.messages.at(-1);
      return {
        ...state,
        view,
        messages: view.messages,
        focus: view.focus,
        activity: activityOf(view),
        proposal: view.proposal,
        status,
        note: view.note,
        // A running session whose last word was the learner's is waiting for the tutor.
        tutorTurn: status === "running" && !view.proposal && (!last || last.role === "user"),
      };
    }
    case "refreshed":
      return {
        ...state,
        view: action.view,
        focus: action.view.focus,
        note: action.view.note,
        status: statusOf(action.view.session, state.status === "running" || action.view.running),
      };
    case "sent":
      return {
        ...state,
        messages: addMessage(state.messages, action.message),
        tutorTurn: true,
        stoppedAfter: null,
        error: null,
      };
    case "waiting":
      return { ...state, tutorTurn: true, error: null };
    case "stopping":
      return { ...state, stopping: true };
    case "resumed":
      return { ...state, status: "running", tutorTurn: true, stoppedReason: null, error: null };
    case "proposal_answered":
      return { ...state, proposal: null, tutorTurn: true, error: null };
    case "failed":
      return { ...state, tutorTurn: false, stopping: false, error: action.error };
    case "dismiss_error":
      return { ...state, error: null };
    case "event":
      return applyEvent(state, action.event);
  }
}

function applyEvent(state: SessionState, event: TutorEvent): SessionState {
  switch (event.type) {
    case "text_delta":
      return { ...state, streaming: state.streaming + event.text, tutorTurn: true };
    case "turn_complete":
      return {
        ...state,
        messages: event.message ? addMessage(state.messages, event.message) : state.messages,
        streaming: "",
        tutorTurn: false,
        stopping: false,
      };
    case "interrupted": {
      const messages = event.message ? addMessage(state.messages, event.message) : state.messages;
      return {
        ...state,
        messages,
        stoppedAfter: messages.at(-1)?.id ?? null,
        streaming: "",
        tutorTurn: false,
        stopping: false,
      };
    }
    case "turn_failed":
      return { ...state, streaming: "", tutorTurn: false, stopping: false, error: event.error };
    case "error":
      return { ...state, error: event.error };
    case "change": {
      const { change } = event;
      const focus =
        change.kind === "level_changed"
          ? state.focus.map((c) => (c.id === change.change.concept_id ? { ...c, level: change.change.to_level } : c))
          : change.kind === "rated"
            ? withSchedule(state.focus, change.rated)
            : state.focus;
      return { ...state, focus, activity: addItem(state.activity, changeItem(change, Date.now())) };
    }
    case "note_edited":
      return { ...state, activity: addItem(state.activity, editItem(event.edit)) };
    case "proposal":
      return { ...state, proposal: event.structure, streaming: "", tutorTurn: false };
    case "ended":
      return { ...state, status: "ended", streaming: "", tutorTurn: false, stopping: false, proposal: null };
    case "closed":
      // The conversation also closes after a session ends; that is no breakdown.
      if (state.status === "ended") return state;
      return {
        ...state,
        status: "stopped",
        stoppedReason: event.error,
        streaming: "",
        tutorTurn: false,
        stopping: false,
        proposal: null,
      };
  }
}

/** The focus with a rated concept's new due date. Just rated, its recall is all but certain. */
function withSchedule(focus: Concept[], rated: Rated): Concept[] {
  return focus.map((c) => (c.id === rated.review.concept_id ? { ...c, due_at: rated.due_at, recall: 1 } : c));
}

function statusOf(session: Session, running: boolean): Status {
  return session.ended ? "ended" : running ? "running" : "stopped";
}

function addMessage(messages: Message[], message: Message): Message[] {
  return messages.some((m) => m.id === message.id) ? messages : [...messages, message];
}

function addItem(activity: ActivityItem[], item: ActivityItem): ActivityItem[] {
  return activity.some((i) => i.key === item.key) ? activity : [...activity, item];
}

function changeItem(change: Change, now: number): ActivityItem {
  switch (change.kind) {
    case "level_changed":
      return { key: `level-${change.change.id}`, at: change.change.created_at, kind: "change", change };
    case "concept_added":
      return { key: `concept-${change.concept.id}`, at: change.concept.created_at, kind: "change", change };
    case "rated":
      return { key: `rated-${change.rated.review.id}`, at: change.rated.review.created_at, kind: "change", change };
    default:
      return { key: `${change.kind}-${now}`, at: now, kind: "change", change };
  }
}

function editItem(edit: NoteEdit): ActivityItem {
  return { key: `edit-${edit.id}`, at: edit.created_at, kind: "edit", edit };
}

function activityOf(view: SessionView): ActivityItem[] {
  return [...view.changes.map((c) => changeItem(c, 0)), ...view.note_edits.map(editItem)].sort((a, b) => a.at - b.at);
}
