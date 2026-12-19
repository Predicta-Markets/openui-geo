// Renders docs/api.md from docs/openapi.json (the geo-server OpenAPI document).
// `tsx scripts/gen-api-doc.ts` writes it; `--check` fails when the file differs.
// Until docs/openapi.json exists, both modes exit 0 with a message (Phase 1 stub).
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export const OPENAPI_PATH = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "docs", "openapi.json");

const entry = process.argv[1] ? fileURLToPath(import.meta.url) === process.argv[1] : false;
if (entry) {
  if (!existsSync(OPENAPI_PATH)) {
    console.log("docs:check: docs/openapi.json is not committed yet; skipping docs/api.md");
    process.exit(0);
  }
  console.error("docs:check: rendering docs/api.md is not implemented yet");
  process.exit(1);
}
