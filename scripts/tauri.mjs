import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const cli = fileURLToPath(new URL("../frontend/node_modules/@tauri-apps/cli/tauri.js", import.meta.url));
if (!existsSync(cli)) {
  console.error("Install the pinned frontend dependencies with npm --prefix frontend ci.");
  process.exit(1);
}

const args = process.argv.slice(2);
// pnpm forwards the separator. Tauri treats everything after it as Cargo arguments.
if (args[0] === "build" && args[1] === "--" && args[2] === "--bundles") {
  args.splice(1, 1);
}
const result = spawnSync(process.execPath, [cli, ...args], { stdio: "inherit" });
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
