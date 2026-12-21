// Splices the typechecked integration code into docs/integration.md. A block between
//   <!-- snippet: <repo path> -->
//   <!-- /snippet -->
// is replaced by the file's contents in a code fence. The files are checked by `checks.sh ts`
// (examples/host-app), so the guide's code is the code that compiles.
// `tsx scripts/gen-guide-snippets.ts` writes the guide; `--check` fails when it differs.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
export const INTEGRATION_DOC_PATH = join(repoRoot, "docs", "integration.md");

const SNIPPET = /<!-- snippet: (\S+) -->\n[\s\S]*?<!-- \/snippet -->/g;
const LANGUAGE: Record<string, string> = { ".tsx": "tsx", ".ts": "ts", ".sh": "sh", ".json": "json", ".oui": "text" };

/** Returns the Markdown with every snippet block replaced by the current file contents. */
export function spliceSnippets(markdown: string, readRepoFile: (path: string) => string): string {
  return markdown.replace(SNIPPET, (_block, path: string) => {
    const language = LANGUAGE[extname(path)];
    if (!language) throw new Error(`snippet ${path}: no code language for ${extname(path)}`);
    const code = readRepoFile(path).replace(/\n*$/, "\n");
    return `<!-- snippet: ${path} -->\n\`\`\`${language}\n${code}\`\`\`\n<!-- /snippet -->`;
  });
}

/** Returns an error message when `current` differs from the freshly spliced guide. */
export function checkSnippets(current: string | null, fresh: string): string | null {
  if (current === null) return "docs/integration.md is missing.";
  if (current !== fresh)
    return "docs/integration.md is out of date with its snippet files. Run `pnpm -C packages/openui-geo docs:gen`.";
  return null;
}

const entry = process.argv[1] ? fileURLToPath(import.meta.url) === process.argv[1] : false;
if (entry) {
  if (!existsSync(INTEGRATION_DOC_PATH)) {
    console.log("docs:check: docs/integration.md is not written yet; skipping its snippets");
    process.exit(0);
  }
  const readRepoFile = (path: string): string => {
    const full = join(repoRoot, path);
    if (!existsSync(full)) throw new Error(`snippet file ${path} does not exist`);
    return readFileSync(full, "utf8");
  };
  const current = readFileSync(INTEGRATION_DOC_PATH, "utf8");
  const fresh = spliceSnippets(current, readRepoFile);
  if (process.argv.includes("--check")) {
    const problem = checkSnippets(current, fresh);
    if (problem) {
      console.error(`docs:check: ${problem}`);
      process.exit(1);
    }
    console.log("docs:check: docs/integration.md snippets are up to date");
  } else {
    mkdirSync(dirname(INTEGRATION_DOC_PATH), { recursive: true });
    writeFileSync(INTEGRATION_DOC_PATH, fresh);
    console.log(`wrote ${INTEGRATION_DOC_PATH}`);
  }
}
