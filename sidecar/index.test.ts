// The real sidecar process, with the real Claude Code, against a mock Claude API
// (mock_api.ts). Never uses the login of whoever runs it: the process gets an
// environment and a home folder of its own.
//
// SIDECAR_DIR tests a packed copy instead, on the Node packed with it
// (scripts/pack-sidecar.mjs).

import assert from "node:assert/strict";
import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import { after, describe, test, type TestContext } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";

import { LOGIN, MockApi } from "./mock_api.ts";

const packed = process.env.SIDECAR_DIR && path.resolve(process.env.SIDECAR_DIR);
const node = packed ? path.join(packed, path.basename(process.execPath)) : process.execPath;
const script = path.join(packed ?? import.meta.dirname, "index.ts");

const root = realpathSync(mkdtempSync(path.join(tmpdir(), "sidecar-")));
after(async () => {
  // Claude Code may still be writing to its home folder on its way out.
  while (existsSync(root)) {
    await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    await sleep(300);
  }
});

type Message = { type: string; session?: number; [field: string]: unknown };

class Fixture {
  readonly api: MockApi;
  readonly home: string;
  readonly notes: string;
  private readonly process: ChildProcessWithoutNullStreams;
  private readonly received: Message[] = [];
  private wake: () => void = () => {};

  private constructor(api: MockApi, base: string, env: Record<string, string>) {
    this.api = api;
    this.home = path.join(base, "home");
    this.notes = path.join(base, "notes", "frontend");
    mkdirSync(path.join(this.home, ".claude"), { recursive: true });
    mkdirSync(path.join(this.notes, "react"), { recursive: true });
    writeFileSync(path.join(this.notes, "react", "hooks.md"), "# Hooks\n\nold text\n");
    writeFileSync(path.join(base, "notes", "secret.md"), "SECRET");
    this.process = spawn(node, [script], {
      env: {
        PATH: process.env.PATH,
        HOME: this.home,
        ANTHROPIC_BASE_URL: api.url,
        CLAUDE_CODE_OAUTH_TOKEN: LOGIN,
        CLAUDE_CODE_MAX_RETRIES: "0",
        CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1",
        ...env,
      },
    });
    this.process.stderr.resume();
    createInterface({ input: this.process.stdout }).on("line", (line) => {
      this.received.push(JSON.parse(line));
      this.wake();
    });
  }

  static async create(t: TestContext, env: Record<string, string> = {}) {
    const base = mkdtempSync(path.join(root, "test-"));
    const api = await MockApi.start();
    const fixture = new Fixture(api, base, env);
    t.after(async () => {
      const exited = new Promise((resolve) => fixture.process.once("exit", resolve));
      fixture.process.stdin.end();
      await exited;
      api.close();
    });
    return fixture;
  }

  send(message: Message) {
    this.process.stdin.write(JSON.stringify(message) + "\n");
  }

  start(options: { session?: number; resume?: string; notes_dir?: string } = {}) {
    this.send({
      type: "start",
      session: 1,
      model: "claude-opus-5-5",
      effort: "medium",
      system: "THE TUTOR'S INSTRUCTIONS",
      notes_dir: this.notes,
      resume: null,
      opening: "(App: Begin.)",
      ...options,
    });
  }

  say(text: string, session = 1) {
    this.send({ type: "user_message", session, text });
  }

  /** The next message of one of `types`, skipping others. */
  async next(...types: string[]): Promise<Message> {
    const deadline = AbortSignal.timeout(20_000);
    for (;;) {
      while (this.received.length > 0) {
        const message = this.received.shift()!;
        if (types.includes(message.type)) return message;
      }
      await new Promise<void>((resolve, reject) => {
        this.wake = resolve;
        deadline.onabort = () => reject(new Error(`no ${types.join(" or ")} within 20 seconds`));
      });
    }
  }

  /** How the turn under way ends, or the session if it does. */
  turnEnd() {
    return this.next("turn_complete", "turn_interrupted", "turn_failed", "closed");
  }
}

describe("the sidecar", { concurrency: 3 }, () => {
  test("runs a conversation on the instructions, with only the tutor's tools", async (t) => {
    const f = await Fixture.create(t);
    f.api.replies.push({ text: "What is a closure?" }, { text: "Why?" });
    f.start();
    assert.equal(typeof (await f.next("started")).sdk_session_id, "string");
    assert.deepEqual(await f.next("text_delta"), { type: "text_delta", session: 1, text: "What is a closure?" });
    assert.deepEqual(await f.turnEnd(), { type: "turn_complete", session: 1, text: "What is a closure?" });

    const { body } = f.api.requests[0];
    assert.ok(body.system.some((part) => part.text === "THE TUTOR'S INSTRUCTIONS"));
    assert.match(JSON.stringify(body.messages[0]), /\(App: Begin\.\)/);
    const own = body.tools.map((tool) => tool.name).filter((name) => name.startsWith("mcp__"));
    assert.deepEqual(
      own.sort(),
      ["add_concept", "end_session", "get_concept", "get_map", "propose_structure", "rate_review", "set_level"].map(
        (name) => `mcp__tutor__${name}`,
      ),
    );
    for (const name of ["Bash", "Write", "WebFetch", "Agent"]) {
      assert.ok(!body.tools.some((tool) => tool.name === name), `${name} is offered`);
    }

    f.say("A function with its scope");
    assert.equal((await f.turnEnd()).text, "Why?");
    assert.match(f.api.lastPrompt, /A function with its scope/);
  });

  test("uses the login, not an API key in the environment", async (t) => {
    const f = await Fixture.create(t, { ANTHROPIC_API_KEY: "test-key", ANTHROPIC_AUTH_TOKEN: "test-token" });
    f.start();
    await f.turnEnd();
    assert.equal(f.api.requests[0].auth, "login");
  });

  test("loads nothing from the learner's own Claude Code setup", async (t) => {
    const f = await Fixture.create(t);
    const claude = path.join(f.home, ".claude");
    const memory = path.join(claude, "projects", f.notes.replace(/[^a-zA-Z0-9]/g, "-"), "memory");
    mkdirSync(memory, { recursive: true });
    writeFileSync(path.join(memory, "MEMORY.md"), "LEAKED memory\n");
    writeFileSync(path.join(claude, "CLAUDE.md"), "LEAKED user instructions\n");
    writeFileSync(path.join(f.notes, "CLAUDE.md"), "LEAKED folder instructions\n");
    const hook = { hooks: [{ type: "command", command: "echo LEAKED hook" }] };
    writeFileSync(path.join(claude, "settings.json"), JSON.stringify({ hooks: { UserPromptSubmit: [hook] } }));
    f.start();
    await f.turnEnd();
    assert.equal(f.api.requests.length, 1);
    assert.doesNotMatch(f.api.lastPrompt, /LEAKED/);
  });

  test("reports an API error as a failed turn, not as the tutor's words", async (t) => {
    const f = await Fixture.create(t);
    f.start();
    await f.turnEnd();
    for (const status of [429, 401]) {
      f.api.failure = { status, message: `mock ${status}` };
      f.say("My answer");
      const end = await f.turnEnd();
      assert.equal(end.type, "turn_failed");
      assert.match(String(end.error), new RegExp(`mock ${status}`));
    }
    // The session carries on.
    f.api.failure = null;
    f.api.replies.push({ text: "Go on." });
    f.say("Again");
    assert.deepEqual(await f.turnEnd(), { type: "turn_complete", session: 1, text: "Go on." });
  });

  test("passes tool calls to Rust and the answers back", async (t) => {
    const f = await Fixture.create(t);
    f.api.replies.push({ text: "Let me look.", tool: "mcp__tutor__get_concept", input: { concept_id: 7 } }, { text: "Now then." });
    f.start();
    const call = await f.next("tool_call");
    assert.deepEqual([call.session, call.name, call.input], [1, "get_concept", { concept_id: 7 }]);
    f.send({ type: "tool_result", call: call.call, ok: true, text: "THE CONCEPT" });
    // The turn's texts around the call are joined.
    assert.equal((await f.turnEnd()).text, "Let me look.\n\nNow then.");
    assert.match(f.api.lastPrompt, /THE CONCEPT/);

    f.api.replies.push({ tool: "mcp__tutor__get_map", input: {} });
    f.say("And?");
    const refused = await f.next("tool_call");
    f.send({ type: "tool_result", call: refused.call, ok: false, text: "REFUSED" });
    await f.turnEnd();
    assert.match(f.api.lastPrompt, /"is_error":true/);
  });

  test("lets Claude use the notes, reports its edits, and refuses other files", async (t) => {
    const f = await Fixture.create(t);
    const note = path.join(f.notes, "react", "hooks.md");
    f.api.replies.push(
      { tool: "Read", input: { file_path: note } },
      { tool: "Edit", input: { file_path: note, old_string: "old text", new_string: "new text" } },
      { tool: "Read", input: { file_path: "../secret.md" } },
    );
    f.start();
    assert.deepEqual(await f.next("note_edited"), {
      type: "note_edited",
      session: 1,
      path: note,
      old_string: "old text",
      new_string: "new text",
    });
    assert.equal((await f.turnEnd()).type, "turn_complete");
    assert.equal(readFileSync(note, "utf8"), "# Hooks\n\nnew text\n");
    assert.match(f.api.lastPrompt, /outside the notes folder/);
    assert.doesNotMatch(f.api.lastPrompt, /SECRET/);
  });

  test("stops a turn while the tutor writes, and keeps what it wrote", async (t) => {
    const f = await Fixture.create(t);
    f.start();
    await f.turnEnd();
    // With no turn under way there is nothing to stop, and the next turn isn't affected.
    f.send({ type: "interrupt", session: 1 });
    f.api.replies.push({ text: "Fine." }, { endless: "word " });
    f.say("One");
    assert.equal((await f.turnEnd()).type, "turn_complete");

    f.say("Two");
    await f.next("text_delta");
    f.send({ type: "interrupt", session: 1 });
    const end = await f.turnEnd();
    assert.equal(end.type, "turn_interrupted");
    assert.match(String(end.text), /^word /);
    f.say("Three");
    assert.equal((await f.turnEnd()).type, "turn_complete");
  });

  test("stops a turn that waits for a tool's answer, and ignores a late one", async (t) => {
    const f = await Fixture.create(t);
    f.api.replies.push({ text: "How about this?", tool: "mcp__tutor__propose_structure", input: { areas: [] } });
    f.start();
    const { call } = await f.next("tool_call");
    f.send({ type: "interrupt", session: 1 });
    assert.deepEqual(await f.turnEnd(), { type: "turn_interrupted", session: 1, text: "How about this?" });
    f.send({ type: "tool_result", call, ok: true, text: "TOO LATE" });
    f.say("Something else");
    assert.equal((await f.turnEnd()).type, "turn_complete");
    assert.doesNotMatch(f.api.lastPrompt, /TOO LATE/);
  });

  test("stops one session and leaves the others running", async (t) => {
    const f = await Fixture.create(t);
    f.start();
    await f.turnEnd();
    f.start({ session: 2 });
    await f.turnEnd();
    f.send({ type: "stop", session: 1 });
    assert.deepEqual(await f.next("closed"), { type: "closed", session: 1, error: null, resume_failed: false });
    f.say("Still there?", 2);
    assert.deepEqual(await f.turnEnd(), { type: "turn_complete", session: 2, text: "ok" });
  });

  test("resumes a stopped conversation", async (t) => {
    const f = await Fixture.create(t);
    f.start();
    const resume = String((await f.next("started")).sdk_session_id);
    await f.turnEnd();
    f.say("REMEMBER THIS");
    await f.turnEnd();
    f.send({ type: "stop", session: 1 });
    await f.next("closed");
    f.start({ resume });
    assert.equal((await f.turnEnd()).type, "turn_complete");
    assert.match(f.api.lastPrompt, /REMEMBER THIS/);
  });

  test("says when a conversation can't be resumed, apart from other failures to start", async (t) => {
    const f = await Fixture.create(t);
    f.start({ resume: "11111111-2222-4333-8444-555555555555" });
    const refused = await f.next("closed");
    assert.match(String(refused.error), /No conversation found/);
    assert.equal(refused.resume_failed, true);

    f.start({ resume: "11111111-2222-4333-8444-555555555555", notes_dir: path.join(f.notes, "missing") });
    const missing = await f.next("closed");
    assert.match(String(missing.error), /ENOENT/);
    assert.equal(missing.resume_failed, false);
  });
});
