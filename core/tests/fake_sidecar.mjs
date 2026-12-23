// A stand-in for sidecar/index.ts that speaks the same protocol without calling Claude,
// so the Rust side can be tested end to end. Scripted by the learner's messages:
//   "tool:<name>:<json input>"  calls a tool and replies with its result
//   "edit:<path>"               reports a note edit at <path>, relative to the notes folder
//   "slow:<text>"               writes <text>, then keeps the turn going until interrupted
//   "fail:<error>"              fails the turn, as an API error does
//   anything else               is echoed back
// A start with resume "broken" fails the way an unresumable conversation would.

import { createInterface } from "node:readline";

const send = (message) => process.stdout.write(JSON.stringify(message) + "\n");
const notesDirs = new Map();
const pendingCalls = new Map();
/** Sessions whose turn is under way, with the text written so far. */
const slow = new Map();
let nextCall = 0;

function reply(session, text) {
  const half = Math.ceil(text.length / 2);
  send({ type: "text_delta", session, text: text.slice(0, half) });
  send({ type: "text_delta", session, text: text.slice(half) });
  send({ type: "turn_complete", session, text });
}

createInterface({ input: process.stdin }).on("line", (line) => {
  const req = JSON.parse(line);
  switch (req.type) {
    case "start":
      if (req.resume === "broken") {
        send({ type: "closed", session: req.session, error: "no conversation found", resume_failed: true });
        return;
      }
      notesDirs.set(req.session, req.notes_dir);
      send({ type: "started", session: req.session, sdk_session_id: `fake-${req.session}` });
      reply(req.session, req.resume ? "Welcome back." : "What is a closure?");
      break;
    case "user_message": {
      const { session, text } = req;
      if (text.startsWith("tool:")) {
        const [, name, ...rest] = text.split(":");
        const call = String(nextCall++);
        pendingCalls.set(call, session);
        send({ type: "tool_call", session, call, name, input: JSON.parse(rest.join(":")) });
      } else if (text.startsWith("slow:")) {
        slow.set(session, text.slice(5));
        send({ type: "text_delta", session, text: text.slice(5) });
      } else if (text.startsWith("fail:")) {
        send({ type: "turn_failed", session, error: text.slice(5) });
      } else if (text.startsWith("edit:")) {
        const path = `${notesDirs.get(session)}/${text.slice(5)}`;
        send({ type: "note_edited", session, path, old_string: "a", new_string: "b" });
        reply(session, "Edited.");
      } else {
        reply(session, `echo: ${text}`);
      }
      break;
    }
    case "tool_result": {
      const session = pendingCalls.get(req.call);
      // An answer to a call whose turn was stopped goes nowhere.
      if (!pendingCalls.delete(req.call)) return;
      reply(session, `${req.ok ? "ok" : "refused"}: ${req.text}`);
      break;
    }
    case "interrupt":
      // Like the real sidecar, only a turn under way is stopped.
      if (slow.has(req.session)) {
        send({ type: "turn_interrupted", session: req.session, text: slow.get(req.session) });
        slow.delete(req.session);
      }
      for (const [call, session] of pendingCalls) {
        if (session !== req.session) continue;
        pendingCalls.delete(call);
        send({ type: "turn_interrupted", session, text: "" });
      }
      break;
    case "stop":
      send({ type: "closed", session: req.session, error: null, resume_failed: false });
      break;
  }
});
