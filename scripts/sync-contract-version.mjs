#!/usr/bin/env node
// Rewrites geo-llm's CONTRACT_VERSION to the major.minor of the package version.
// Run by the root `version` script after `changeset version`, so the "Version packages" PR
// carries the new value. Fails loudly when the line is missing, so a refactor cannot skip it.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const pkgPath = resolve(root, "packages/openui-geo/package.json");
const libPath = resolve(root, "server/crates/geo-llm/src/lib.rs");

const version = JSON.parse(readFileSync(pkgPath, "utf8")).version;
const match = /^(\d+)\.(\d+)\.\d+/.exec(version ?? "");
if (!match) {
  console.error(`sync-contract-version: ${pkgPath} has no x.y.z version (got ${version})`);
  process.exit(1);
}
const majorMinor = `${match[1]}.${match[2]}`;

const lib = readFileSync(libPath, "utf8");
const line = /^pub const CONTRACT_VERSION: &str = "[^"]*";$/m;
if (!line.test(lib)) {
  console.error(`sync-contract-version: no CONTRACT_VERSION line in ${libPath}`);
  process.exit(1);
}
const next = lib.replace(line, `pub const CONTRACT_VERSION: &str = "${majorMinor}";`);
if (next === lib) {
  console.log(`sync-contract-version: CONTRACT_VERSION is already ${majorMinor}`);
} else {
  writeFileSync(libPath, next);
  console.log(`sync-contract-version: CONTRACT_VERSION set to ${majorMinor}`);
}
