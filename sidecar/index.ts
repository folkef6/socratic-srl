// Long-lived bridge between the Rust backend and the Claude Agent SDK, running tutoring
// sessions on the logged-in Claude subscription (design.md §10).
//
// Protocol: newline-delimited JSON over stdin/stdout. `session` is the session's id in
// the app's database. Several sessions can run at once.
//
// Rust → sidecar:
//   {"type":"start","session":1,"model":"...","effort":"...","system":"...",
//    "notes_dir":"/abs/subject/folder","resume":null|"<sdk session id>","opening":"..."}
//   {"type":"user_message","session":1,"text":"..."}
//   {"type":"tool_result","call":"<id>","ok":true,"text":"..."}
//   {"type":"interrupt","session":1}                         stop the tutor's turn, keep the session
//   {"type":"stop","session":1}
//
// Sidecar → Rust:
//   {"type":"started","session":1,"sdk_session_id":"..."}
//   {"type":"text_delta","session":1,"text":"..."}          the tutor's reply as it streams
//   {"type":"turn_complete","session":1,"text":"..."}       the whole reply of one turn
//   {"type":"turn_interrupted","session":1,"text":"..."}    the learner stopped the turn; what it wrote
//   {"type":"turn_failed","session":1,"error":"..."}
//   {"type":"tool_call","session":1,"call":"<id>","name":"set_level","input":{...}}
//   {"type":"note_edited","session":1,"path":"/abs","old_string":"...","new_string":"..."}
//   {"type":"closed","session":1,"error":null|"...",        the session's query has ended
//    "resume_failed":false}                                 true: Claude refused to continue `resume`
//
// `opening` is sent to Claude as the first user message, so the tutor speaks first. It
// is an instruction from the app, not something the learner said.
// Anything not part of the protocol goes to stderr.

import { realpathSync } from "node:fs";
import { createInterface } from "node:readline";

import {
  query,
  type HookCallback,
  type Query,
  type SDKMessage,
  type SDKUserMessage,
} from "@anthropic-ai/claude-agent-sdk";

import { NOTE_TOOLS, checkNoteTool } from "./guard.ts";
import { TOOL_SERVER, tutorTools, type ToolAnswer } from "./tools.ts";

type Effort = "low" | "medium" | "high" | "xhigh" | "max";

type Incoming =
  | {
      type: "start";
      session: number;
      model: string;
      effort: Effort;
      system: string;
      notes_dir: string;
      resume: string | null;
      opening: string;
    }
  | { type: "user_message"; session: number; text: string }
  | { type: "tool_result"; call: string; ok: boolean; text: string }
  | { type: "interrupt"; session: number }
  | { type: "stop"; session: number };

function send(message: object) {
  process.stdout.write(JSON.stringify(message) + "\n");
}

/** The learner's messages, handed to the SDK as they arrive. */
class Inbox implements AsyncIterable<SDKUserMessage> {
  private queued: SDKUserMessage[] = [];
  private waiting: ((result: IteratorResult<SDKUserMessage>) => void) | null = null;
  private closed = false;

  push(text: string) {
    const message: SDKUserMessage = {
      type: "user",
      message: { role: "user", content: text },
      parent_tool_use_id: null,
    };
    if (this.waiting) {
      this.waiting({ value: message, done: false });
      this.waiting = null;
    } else {
      this.queued.push(message);
    }
  }

  close() {
    this.closed = true;
    this.waiting?.({ value: undefined, done: true });
    this.waiting = null;
  }

  [Symbol.asyncIterator](): AsyncIterator<SDKUserMessage> {
    return {
      next: () => {
        const message = this.queued.shift();
        if (message) return Promise.resolve({ value: message, done: false });
        if (this.closed) return Promise.resolve({ value: undefined, done: true });
        return new Promise((resolve) => (this.waiting = resolve));
      },
    };
  }
}

type Session = {
  inbox: Inbox;
  query: Query;
  /** Whether this continues an earlier conversation. */
  resuming: boolean;
  /** Whether Claude Code took the conversation on, by reporting its first `init`. */
  started: boolean;
  /** Whether the tutor's turn is under way: from a message to the turn's result. */
  busy: boolean;
  /** Whether the learner stopped the turn under way, so its result is no failure. */
  interrupted: boolean;
};
const sessions = new Map<number, Session>();

/** Tool calls waiting for Rust's answer, by call id. */
const pendingCalls = new Map<string, { session: number; resolve: (answer: ToolAnswer) => void }>();
let nextCall = 0;

function callRust(session: number, name: string, input: Record<string, unknown>) {
  const call = String(nextCall++);
  send({ type: "tool_call", session, call, name, input });
  return new Promise<ToolAnswer>((resolve) => pendingCalls.set(call, { session, resolve }));
}

/** Forgets a session's calls still waiting when its turn ends: Claude no longer is. */
function dropPendingCalls(session: number) {
  for (const [call, pending] of pendingCalls) {
    if (pending.session === session) pendingCalls.delete(call);
  }
}

/** Reports a session that has ended, or that never got going. */
function sendClosed(session: number, error: string | null, resumeFailed = false) {
  send({ type: "closed", session, error, resume_failed: resumeFailed });
}

const errorText = (err: unknown) => (err instanceof Error ? err.message : String(err));

/**
 * The environment Claude Code runs in: this process's, without what would take a session
 * off the learner's subscription, or bring in their own Claude Code memory.
 */
function claudeEnv() {
  // Either of these is used ahead of the login when it is set.
  const { ANTHROPIC_API_KEY, ANTHROPIC_AUTH_TOKEN, ...env } = process.env;
  return {
    ...env,
    // Auto-memory is loaded whatever `settingSources` says.
    CLAUDE_CODE_DISABLE_AUTO_MEMORY: "1",
    CLAUDE_AGENT_SDK_CLIENT_APP: "socratic-srl/0.1.0",
  };
}

function start(req: Extract<Incoming, { type: "start" }>) {
  if (sessions.has(req.session)) {
    sendClosed(req.session, "the session is already running");
    return;
  }
  const notesRoot = realpathSync(req.notes_dir);

  // Runs before every tool call and makes every permission decision: the tutor's own
  // tools go through, built-in note tools only inside the notes folder (guard.ts).
  const guard: HookCallback = async (input) => {
    if (input.hook_event_name !== "PreToolUse") return {};
    const verdict = input.tool_name.startsWith(`mcp__${TOOL_SERVER}__`)
      ? ({ allow: true } as const)
      : checkNoteTool(notesRoot, input.tool_name, input.tool_input as Record<string, unknown>);
    return {
      hookSpecificOutput: {
        hookEventName: "PreToolUse",
        permissionDecision: verdict.allow ? "allow" : "deny",
        permissionDecisionReason: verdict.allow ? undefined : verdict.reason,
      },
    };
  };

  // Reports each successful note edit, so the app can show what Claude changed.
  const reportEdit: HookCallback = async (input) => {
    if (input.hook_event_name === "PostToolUse" && input.tool_name === "Edit") {
      const edit = input.tool_input as { file_path: string; old_string: string; new_string: string };
      send({
        type: "note_edited",
        session: req.session,
        path: edit.file_path,
        old_string: edit.old_string,
        new_string: edit.new_string,
      });
    }
    return {};
  };

  const inbox = new Inbox();
  inbox.push(req.opening);
  const q = query({
    prompt: inbox,
    options: {
      model: req.model,
      effort: req.effort,
      systemPrompt: req.system,
      cwd: notesRoot,
      tools: [...NOTE_TOOLS],
      mcpServers: { [TOOL_SERVER]: tutorTools((name, input) => callRust(req.session, name, input)) },
      strictMcpConfig: true,
      // Nothing from the user's own Claude Code setup (settings, CLAUDE.md, hooks,
      // plugins) leaks into a tutoring session.
      settingSources: [],
      hooks: {
        PreToolUse: [{ hooks: [guard] }],
        PostToolUse: [{ matcher: "Edit", hooks: [reportEdit] }],
      },
      // Anything the hook didn't decide is refused rather than prompted for.
      canUseTool: async (toolName) => ({
        behavior: "deny",
        message: `${toolName} is not available in a tutoring session.`,
      }),
      includePartialMessages: true,
      resume: req.resume ?? undefined,
      env: claudeEnv(),
    },
  });
  const session: Session = {
    inbox,
    query: q,
    resuming: req.resume !== null,
    started: false,
    busy: true,
    interrupted: false,
  };
  sessions.set(req.session, session);
  void run(req.session, session);
}

/** Forwards one session's SDK messages to Rust until its query ends. */
async function run(id: number, session: Session) {
  let parts: string[] = [];
  let error: string | null = null;
  try {
    for await (const message of session.query) {
      parts = handle(id, session, message, parts);
    }
  } catch (err) {
    error = errorText(err);
  } finally {
    sessions.delete(id);
    dropPendingCalls(id);
    sendClosed(id, error, error !== null && session.resuming && !session.started);
  }
}

/** Handles one SDK message, given the text of the turn so far, and returns it updated. */
function handle(session: number, state: Session, message: SDKMessage, parts: string[]): string[] {
  switch (message.type) {
    case "system":
      if (message.subtype === "init") {
        state.started = true;
        send({ type: "started", session, sdk_session_id: message.session_id });
      }
      return parts;
    case "stream_event": {
      if (message.parent_tool_use_id !== null) return parts;
      const event = message.event;
      // A turn can hold several text blocks, around tool calls. Separate them in the
      // stream the same way they are joined in turn_complete.
      if (event.type === "content_block_start" && event.content_block.type === "text" && parts.length > 0) {
        send({ type: "text_delta", session, text: "\n\n" });
      }
      if (event.type === "content_block_delta" && event.delta.type === "text_delta") {
        send({ type: "text_delta", session, text: event.delta.text });
      }
      return parts;
    }
    case "assistant": {
      if (message.parent_tool_use_id !== null) return parts;
      const texts = message.message.content.flatMap((block) => (block.type === "text" ? [block.text] : []));
      return [...parts, ...texts.filter((text) => text.trim() !== "")];
    }
    case "result":
      state.busy = false;
      dropPendingCalls(session);
      if (state.interrupted) {
        // An interrupt ends the turn with an error result. The text written so far
        // arrived as an assistant message first, and Claude is told it was stopped.
        state.interrupted = false;
        send({ type: "turn_interrupted", session, text: parts.join("\n\n") });
      } else if (message.subtype !== "success") {
        send({ type: "turn_failed", session, error: message.errors.join("; ") || message.subtype });
      } else if (message.is_error) {
        // An API error (a usage limit, an expired login) also ends the turn with
        // "success", with the error as its text. It is not something the tutor said.
        send({ type: "turn_failed", session, error: message.result });
      } else {
        send({ type: "turn_complete", session, text: parts.join("\n\n") });
      }
      return [];
    default:
      return parts;
  }
}

function dispatch(line: string) {
  let req: Incoming;
  try {
    req = JSON.parse(line);
  } catch {
    console.error(`ignoring malformed request: ${line}`);
    return;
  }
  switch (req.type) {
    case "start":
      try {
        start(req);
      } catch (err) {
        sendClosed(req.session, errorText(err));
      }
      break;
    case "user_message": {
      const session = sessions.get(req.session);
      if (session) {
        session.busy = true;
        session.inbox.push(req.text);
      } else sendClosed(req.session, "the session is not running");
      break;
    }
    case "tool_result":
      pendingCalls.get(req.call)?.resolve({ ok: req.ok, text: req.text });
      pendingCalls.delete(req.call);
      break;
    case "interrupt": {
      // Only a turn under way can be stopped: one that just ended has nothing to stop,
      // and marking it would wrongly mark the next turn.
      const session = sessions.get(req.session);
      if (session?.busy && !session.interrupted) {
        session.interrupted = true;
        session.query.interrupt().catch((err) => {
          session.interrupted = false;
          console.error(`interrupt failed: ${errorText(err)}`);
        });
      }
      break;
    }
    case "stop": {
      const session = sessions.get(req.session);
      session?.inbox.close();
      session?.query.close();
      break;
    }
    default:
      console.error(`ignoring unknown request: ${line}`);
  }
}

const lines = createInterface({ input: process.stdin });
lines.on("line", (line) => {
  if (line.trim()) dispatch(line);
});
lines.on("close", () => {
  for (const session of sessions.values()) {
    session.inbox.close();
    session.query.close();
  }
  process.exit(0);
});
