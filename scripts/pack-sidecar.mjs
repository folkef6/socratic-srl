// Packs the sidecar into src-tauri/sidecar, for tauri.bundle.conf.json to include in an
// installed app: the scripts, their dependencies (Claude Code among them), and the Node
// running this script, so the app needs neither the repository nor Node on the PATH.
// Packs for the platform it runs on. Run by `npm run bundle`.

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, rmSync } from "node:fs";
import path from "node:path";

const repo = path.join(import.meta.dirname, "..");
const from = path.join(repo, "sidecar");
const to = path.join(repo, "src-tauri", "sidecar");

if (!process.features.typescript) {
  throw new Error(`Node ${process.version} can't run the sidecar's TypeScript. Use Node 24.`);
}

rmSync(to, { recursive: true, force: true });
mkdirSync(to, { recursive: true });
for (const file of ["index.ts", "guard.ts", "tools.ts", "package.json", "package-lock.json"]) {
  copyFileSync(path.join(from, file), path.join(to, file));
}
execFileSync("npm", ["ci", "--omit=dev", "--no-audit", "--no-fund"], {
  cwd: to,
  stdio: "inherit",
  shell: process.platform === "win32",
});
copyFileSync(process.execPath, path.join(to, path.basename(process.execPath)));
console.log(`Packed the sidecar with Node ${process.version} into ${path.relative(repo, to)}.`);
