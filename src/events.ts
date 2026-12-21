// Routes the backend's `tutor-event`s to the session screen showing that session.
//
// A session can produce events while its screen isn't listening: right after it is
// started, before the screen has loaded, or while the learner is on another screen.
// Everything up to the last completed turn is in the database, which the screen loads
// first; only the turn in progress has to be kept, so the buffer starts over at every
// turn's end.

import { listen } from "@tauri-apps/api/event";

import type { TutorEvent } from "./api.ts";

type Handler = (event: TutorEvent) => void;

const handlers = new Map<number, Handler>();
const buffered = new Map<number, TutorEvent[]>();

const TURN_ENDS = new Set<TutorEvent["type"]>(["turn_complete", "interrupted", "turn_failed", "ended", "closed"]);

let listening: Promise<unknown> | null = null;

/** Starts listening, once, for the app's lifetime. */
export function startEventRouting() {
  listening ??= listen<{ session_id: number; event: TutorEvent }>("tutor-event", ({ payload }) => {
    const { session_id: sessionId, event } = payload;
    const handler = handlers.get(sessionId);
    if (handler) {
      handler(event);
      return;
    }
    const kept = TURN_ENDS.has(event.type) ? [] : (buffered.get(sessionId) ?? []);
    buffered.set(sessionId, [...kept, event]);
  });
  return listening;
}

/** Sends a session's events to `handler`, starting with those that arrived unheard. */
export function subscribe(sessionId: number, handler: Handler): () => void {
  handlers.set(sessionId, handler);
  const missed = buffered.get(sessionId) ?? [];
  buffered.delete(sessionId);
  missed.forEach(handler);
  return () => {
    if (handlers.get(sessionId) === handler) handlers.delete(sessionId);
  };
}
