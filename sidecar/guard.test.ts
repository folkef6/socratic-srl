import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";

import { checkNoteTool } from "./guard.ts";

/** A notes folder for one subject, with a note, and a secret file next to it. */
function fixture() {
  const base = realpathSync(mkdtempSync(path.join(tmpdir(), "guard-")));
  const root = path.join(base, "frontend");
  mkdirSync(path.join(root, "react"), { recursive: true });
  writeFileSync(path.join(root, "react", "hooks.md"), "notes");
  writeFileSync(path.join(root, "react", "data.json"), "{}");
  writeFileSync(path.join(base, "secret.md"), "secret");
  symlinkSync(path.join(base, "secret.md"), path.join(root, "link.md"));
  return { base, root };
}

const allowed = (verdict: { allow: boolean }) => assert.equal(verdict.allow, true);
const denied = (verdict: { allow: boolean }) => assert.equal(verdict.allow, false);

test("reads notes inside the folder, by relative or absolute path", () => {
  const { root } = fixture();
  allowed(checkNoteTool(root, "Read", { file_path: "react/hooks.md" }));
  allowed(checkNoteTool(root, "Read", { file_path: path.join(root, "react/hooks.md") }));
});

test("refuses reads outside the folder, including through symlinks", () => {
  const { base, root } = fixture();
  denied(checkNoteTool(root, "Read", { file_path: "../secret.md" }));
  denied(checkNoteTool(root, "Read", { file_path: path.join(base, "secret.md") }));
  denied(checkNoteTool(root, "Read", { file_path: "link.md" }));
  denied(checkNoteTool(root, "Read", { file_path: "/etc/passwd" }));
  denied(checkNoteTool(root, "Read", { file_path: "react/missing.md" }));
  denied(checkNoteTool(root, "Read", {}));
});

test("edits only existing markdown notes", () => {
  const { root } = fixture();
  allowed(checkNoteTool(root, "Edit", { file_path: "react/hooks.md" }));
  denied(checkNoteTool(root, "Edit", { file_path: "react/new.md" }));
  denied(checkNoteTool(root, "Edit", { file_path: "react/data.json" }));
  denied(checkNoteTool(root, "Edit", { file_path: "../secret.md" }));
});

test("searches stay inside the folder", () => {
  const { base, root } = fixture();
  allowed(checkNoteTool(root, "Glob", { pattern: "**/*.md" }));
  allowed(checkNoteTool(root, "Glob", { pattern: "*.md", path: "react" }));
  denied(checkNoteTool(root, "Glob", { pattern: "../**/*.md" }));
  denied(checkNoteTool(root, "Glob", { pattern: "/etc/*" }));
  denied(checkNoteTool(root, "Glob", { pattern: "*.md", path: base }));

  allowed(checkNoteTool(root, "Grep", { pattern: "useEffect" }));
  allowed(checkNoteTool(root, "Grep", { pattern: "x", path: "react", glob: "*.md" }));
  denied(checkNoteTool(root, "Grep", { pattern: "x", path: ".." }));
  denied(checkNoteTool(root, "Grep", { pattern: "x", glob: "../*" }));
});

test("refuses every other tool", () => {
  const { root } = fixture();
  for (const tool of ["Bash", "Write", "WebFetch", "Agent", "NotebookEdit"]) {
    denied(checkNoteTool(root, tool, { file_path: "react/hooks.md", command: "ls" }));
  }
});
