import { spawnSync } from "node:child_process";
import { existsSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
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

// Release builds bundle the pinned models, the ONNX Runtime library and the
// calibrated liveness bands. Debug builds read them from the app data folder.
if (args[0] === "build" && !args.includes("--debug") && !args.includes("-d")) {
  const end = args.indexOf("--");
  const own = end === -1 ? args : args.slice(0, end);
  const flag = own.findIndex((a) => a === "--target" || a === "-t");
  const target = flag === -1 ? "" : (own[flag + 1] ?? "");
  const platform = target
    ? { "aarch64-apple-darwin": "macos-arm64", "x86_64-apple-darwin": "macos-x86_64", "x86_64-pc-windows-msvc": "windows-x64" }[target]
    : { "darwin-arm64": "macos-arm64", "darwin-x64": "macos-x86_64", "win32-x64": "windows-x64" }[`${process.platform}-${process.arch}`];
  if (!platform) {
    console.error(`No bundled models for ${target || `${process.platform}-${process.arch}`}.`);
    process.exit(1);
  }
  const python = process.platform === "win32" ? "python" : "python3";
  const fetched = spawnSync(python, ["-I", "scripts/fetch_models.py", platform, "target/bundle-models"], { cwd: root, stdio: "inherit" });
  if (fetched.error) throw fetched.error;
  if (fetched.status !== 0) process.exit(fetched.status ?? 1);
  if (platform.startsWith("macos-")) {
    process.env.FS_MAC_STAGED_MODELS = root + "/target/bundle-models";
    for (const name of ["FS_MAC_PROFILE", "FS_MAC_EVALUATION"]) {
      if (process.env[name] && !process.env[name].startsWith("/")) process.env[name] = root + "/" + process.env[name];
    }
  }
  // Paths are relative to src-tauri, where the Tauri config lives.
  const resources = Object.fromEntries(
    readdirSync(`${root}/target/bundle-models`).map((f) => [`../target/bundle-models/${f}`, `models/${f}`]),
  );
  const bundle = { resources };
  if (platform.startsWith("macos-")) {
    const triple = platform === "macos-arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin";
    const staged = process.env.FS_MAC_STAGED_MODELS;
    const store = process.env.FS_MAC_STORE === "1";
    if (store) {
      if (!args.includes("--no-sign") || own[own.indexOf("--bundles") + 1] !== "app") {
        throw new Error("Build the Store package with scripts/mac_store.py.");
      }
      bundle.category = "Utility";
      bundle.macOS = { minimumSystemVersion: "13.0", bundleVersion: process.env.FS_STORE_BUILD_NUMBER ?? "1" };
      resources["PrivacyInfo.xcprivacy"] = "PrivacyInfo.xcprivacy";
    }
    if (process.env.FS_MAC_DISTRIBUTION === "1") {
      const identity = process.env.APPLE_SIGNING_IDENTITY;
      if (!identity?.startsWith(store ? "Apple Distribution:" : "Developer ID Application:") ||
          !/^[A-Z0-9]{10}$/.test(process.env.APPLE_TEAM_ID ?? "") ||
          !identity.endsWith(`(${process.env.APPLE_TEAM_ID})`)) {
        throw new Error("Set APPLE_SIGNING_IDENTITY and its matching APPLE_TEAM_ID.");
      }
      // Hash the final nested signature before Cargo embeds the runtime pin.
      const signed = spawnSync("/usr/bin/codesign", ["--force", "--timestamp", "--options", "runtime",
        "--sign", identity, staged + "/libonnxruntime.dylib"], { stdio: "inherit" });
      if (signed.status !== 0) process.exit(signed.status ?? 1);
    }
    // Seal the entire local bundle so macOS sees the Info.plist identifier
    // when matching Accessibility grants, even without a Developer ID.
    if (!store && process.platform === "darwin" && process.env.FS_MAC_DISTRIBUTION !== "1" &&
        !process.env.APPLE_SIGNING_IDENTITY) {
      process.env.APPLE_SIGNING_IDENTITY = "-";
      // Local ad-hoc apps have no Team ID to match the pinned Microsoft
      // runtime. Keep the local loader policy, leaving distribution hardened.
      bundle.macOS = { hardenedRuntime: false };
    }
    const inventory = spawnSync(python, ["-I", "scripts/release.py", "notices", "--target", triple],
      { cwd: root, stdio: "inherit", env: { ...process.env, FS_MODEL_DIR: staged } });
    if (inventory.status !== 0) process.exit(inventory.status ?? 1);
    for (const name of ["LICENSE", "PRIVACY.md", "sbom.cdx.json", "THIRD-PARTY-NOTICES.txt", "build.json"]) {
      resources[`../target/release-notices/${triple}/${name}`] = `release/${name}`;
    }
  }
  args.splice(1, 0, "--config", JSON.stringify({ bundle }));
}

const result = spawnSync(process.execPath, [cli, ...args], { stdio: "inherit", cwd: root });
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
