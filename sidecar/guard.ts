// Decides which built-in tool calls a tutoring session may make. Claude may read the
// subject's notes and edit the existing ones, and nothing else: no other files, no
// new files, no shell (design.md §9).

import { realpathSync } from "node:fs";
import path from "node:path";

export type Verdict = { allow: true } | { allow: false; reason: string };

/** The built-in tools a session gets. Everything else is turned off. */
export const NOTE_TOOLS = ["Read", "Glob", "Grep", "Edit"] as const;

const allow: Verdict = { allow: true };
const deny = (reason: string): Verdict => ({ allow: false, reason });

/**
 * Checks one built-in tool call. `root` is the subject's notes folder, already passed
 * through `realpathSync`. Paths are resolved through symlinks before they are
 * compared, so a link inside the folder can't lead out of it.
 */
export function checkNoteTool(root: string, tool: string, input: Record<string, unknown>): Verdict {
  switch (tool) {
    case "Read":
      return checkExisting(root, input.file_path, "file");
    case "Edit": {
      const file = input.file_path;
      if (typeof file !== "string" || !file.endsWith(".md")) {
        return deny("Only markdown notes can be edited.");
      }
      // Edit can create a file when it doesn't exist. Notes are created by the app,
      // with their database rows, so only existing files may be edited.
      return checkExisting(root, file, "file");
    }
    case "Glob":
      return firstDenial(
        checkOptionalDir(root, input.path),
        checkPattern(input.pattern, "pattern"),
      );
    case "Grep":
      return firstDenial(
        checkOptionalDir(root, input.path),
        input.glob === undefined ? allow : checkPattern(input.glob, "glob"),
      );
    default:
      return deny(`${tool} is not available in a tutoring session.`);
  }
}

function checkOptionalDir(root: string, dir: unknown): Verdict {
  return dir === undefined ? allow : checkExisting(root, dir, "directory");
}

function checkExisting(root: string, given: unknown, kind: "file" | "directory"): Verdict {
  if (typeof given !== "string" || given === "") {
    return deny(`A ${kind} path is required.`);
  }
  let real: string;
  try {
    real = realpathSync(path.resolve(root, given));
  } catch {
    return deny(`There is no ${kind} at ${given} in the notes folder.`);
  }
  if (real !== root && !real.startsWith(root + path.sep)) {
    return deny(`${given} is outside the notes folder. Only the subject's notes can be used.`);
  }
  return allow;
}

/** Glob patterns are relative to a folder already checked; they may not climb out of it. */
function checkPattern(pattern: unknown, name: string): Verdict {
  if (typeof pattern !== "string" || pattern === "") {
    return deny(`A ${name} is required.`);
  }
  if (path.isAbsolute(pattern) || pattern.split(/[\\/]/).includes("..")) {
    return deny(`The ${name} must stay inside the notes folder: no absolute paths or "..".`);
  }
  return allow;
}

function firstDenial(...verdicts: Verdict[]): Verdict {
  return verdicts.find((verdict) => !verdict.allow) ?? allow;
}
