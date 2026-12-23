// Splices the typechecked integration code into the guides. A block between
//   <!-- snippet: <repo path> -->
//   <!-- /snippet -->
// is replaced by the file's contents in a code fence. The files are checked by `checks.sh ts`
// (examples/host-app), so the guide's code is the code that compiles.
// `tsx scripts/gen-guide-snippets.ts` writes the guides; `--check` fails when one differs.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const GUIDES = ["docs/integration.md", "docs/use-with-agents.md"];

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

const entry = process.argv[1] ? fileURLToPath(import.meta.url) === process.argv[1] : false;
if (entry) {
  const readRepoFile = (path: string): string => {
    const full = join(repoRoot, path);
    if (!existsSync(full)) throw new Error(`snippet file ${path} does not exist`);
    return readFileSync(full, "utf8");
  };
  const check = process.argv.includes("--check");
  for (const guide of GUIDES) {
    const path = join(repoRoot, guide);
    const current = readFileSync(path, "utf8");
    const fresh = spliceSnippets(current, readRepoFile);
    if (!check) {
      writeFileSync(path, fresh);
      console.log(`wrote ${path}`);
    } else if (current === fresh) {
      console.log(`docs:check: ${guide} snippets are up to date`);
    } else {
      console.error(
        `docs:check: ${guide} is out of date with its snippet files. Run \`pnpm -C packages/openui-geo docs:gen\`.`,
      );
      process.exitCode = 1;
    }
  }
}
