import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

const electronPath = createRequire(import.meta.url)("electron");

const scriptsDir = path.dirname(fileURLToPath(import.meta.url));
const repositoryRoot = path.dirname(scriptsDir);
// The bundle keeps better-sqlite3 external, and Node resolves it from the bundle's own
// folder upward. A folder under the system temp dir has no node_modules above it.
const cacheDirectory = path.join(repositoryRoot, "node_modules", ".cache");
fs.mkdirSync(cacheDirectory, { recursive: true });
const temporaryDirectory = fs.mkdtempSync(path.join(cacheDirectory, "lizmeter-real-db-bundle-"));
const outputFile = path.join(temporaryDirectory, "harness.mjs");

try {
  await build({
    entryPoints: [path.join(scriptsDir, "real-better-sqlite3-harness.ts")],
    outfile: outputFile,
    bundle: true,
    platform: "node",
    format: "esm",
    target: "node22",
    absWorkingDir: repositoryRoot,
    alias: { electron: path.join(scriptsDir, "electron-stub.mjs") },
    external: ["better-sqlite3"],
    logLevel: "warning",
  });

  // better-sqlite3 is compiled for Electron's ABI (`bun run rebuild`), so plain Node cannot
  // load it. Electron's own Node runtime can.
  const result = spawnSync(electronPath, [outputFile], {
    cwd: repositoryRoot,
    stdio: "inherit",
    env: { ...process.env, ELECTRON_RUN_AS_NODE: "1" },
  });
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
} finally {
  fs.rmSync(temporaryDirectory, { recursive: true, force: true });
}
