# Evaluation

This package asks a host's model real geographic questions and checks what it answers. A host's
model gets only geo-server's prompt fragment, tool definitions and dataset briefs. Each answer is
validated as OpenUI Lang against the real components (`packages/openui-geo/src/openui`), and the
prompt is measured in tokens (`o200k_base`, js-tiktoken). The questions are in `questions.yaml`
(22 of them, over the fixtures in `testdata/`).

**The recordings in this repository are synthetic.** They were written by hand (`scripted/`) and
run against the real geo-server. They do not measure any model. The first live run replaces them.

## What is where

| Path | What it is |
| --- | --- |
| `questions.yaml` | The question set. `datasets` holds stable names, never IDs. `expect` is a list of components, or `refuse_or_ask`. |
| `run.ts` | The runner: `--mode live`, `--mode scripted` and `--mode replay` (see below). |
| `seed.ts` | Registers the five datasets the questions use, under stable names. Skips names already present. |
| `scripted/<id>.yaml` | Hand-written assistant turns for the seed set. `{{ds:wards}}` stands for a dataset's ID. |
| `recordings/<id>.json` | One conversation per question: messages, tool calls with the results geo-server gave, the final Lang and usage. |
| `baseline.json` | The committed pass rate and prompt sizes that `replay --check` compares with. |
| `report.md` | Pass or fail per question with the reason, token counts, prompt sizes and tool calls. Written by replay. |
| `src/validate.ts` | Checks one answer: schema, unknown dataset, wrong component, should-have-refused, inline coordinates. |
| `src/replay.ts` | Reads the recordings, validates them, measures the prompt, and checks against the baseline. |

Snapshots the replay counts from are in `testdata/llm/`: `eval-fragment.txt`,
`eval-tools-openai.json` and `reference-fragment.txt`. A Rust test (`server/crates/geo-llm/tests/eval_snapshot.rs`)
keeps them equal to what geo-server builds. The fragments keep the contract version as `{contract_version}`, so a release that only bumps the version needs no refresh; another test checks that the real fragment states the right one.

## Replay (CI, no model, no network)

```sh
pnpm -C eval run replay --check
```

Replay needs no endpoint, no model and no server. It validates every recording again, counts the
input tokens from the committed snapshots, and fails if:

- the pass rate drops below the baseline,
- the eval fragment or the tool JSON, or the mean input tokens, grow past the baseline plus 5%,
- a recording is missing or does not belong to a question.

The 2000-character budget on the reference fragment is checked separately by
`server/crates/geo-llm/tests/budget.rs`, not here.

## Live run (manual, for a person)

A live run needs three things a person must supply: the host's OpenAI-compatible endpoint (vLLM in
production), its key, and the geo-server URL with the host's bearer token. None of them has a default.

```sh
export EVAL_LLM_BASE_URL=https://<the team's vLLM>/v1
export EVAL_LLM_MODEL=<the model name>
export EVAL_LLM_API_KEY=<key, optional>
export GEO_SERVER_URL=<geo-server base URL>
export GEO_SERVER_TOKEN=<the host's token>
pnpm -C eval run live                  # all 22 questions, writes recordings/
pnpm -C eval run live --only q05-stages-top10-table
pnpm -C eval run replay --write-baseline   # refresh report.md and baseline.json
pnpm -C eval run replay --check
```

Live mode fetches the fragment, tools and `list_datasets` from geo-server, sends the briefs of the
datasets each question names, runs the tool calls through geo-server, and writes each conversation
to `recordings/<id>.json` with the endpoint's own usage (`usage_source: "provider"`). Dataset names
are resolved to IDs on the server it runs against, so run the seed step there first.

To draw each answer on the host app as well, start the host app (`pnpm -C examples/host-app dev`),
install a browser once (`pnpm -C eval exec playwright install chromium`), and add `--screenshots`.
The screenshots go to `eval/screenshots/` (git-ignored). `EVAL_HOST_URL` is the host app's address
(default `http://localhost:5173`). `VITE_GEO_SERVER_URL` and `VITE_GEO_SERVER_TOKEN` tell the render
page which geo-server to read from.

The PR that carries a live run should include `eval/report.md` from that run and say which endpoint,
model and geo-server it used.

## Seed set (scripted)

```sh
pnpm -C eval seed                     # needs GEO_SERVER_URL and GEO_SERVER_TOKEN
GEO_SERVER_URL=... GEO_SERVER_TOKEN=... pnpm -C eval run scripted
pnpm -C eval run replay --write-baseline
```

`seed.ts` registers `wards`, `counties`, `stages` and `rainfall` by URL under
`s3://openui-geo/testdata/`, so the server's `GEO_ALLOWED_SOURCE_PREFIXES` must include that prefix.
`parcels` is uploaded from the local `testdata/parcels_sample.geojson`, because URL registration
accepts only GeoParquet, PMTiles and COG. A live seed against a team server therefore needs the
repository checkout for that file, not S3 access. The prefix note covers the four URL fixtures only.

`scripts/seed.sh` uploads `testdata/` to the bucket. It does not register datasets; `seed.ts` does.

Seed scripts use `FeatureTable` with `sortBy` and `limit` for top-N answers, not `run_sql`. Before
geo-server copied `s3://` files into a local query cache it refused `run_sql` on these datasets ("only
local datasets can be queried for now"), so the scripts never call it. The SQL inside `PointLayer` and `HexLayer` `query` props is
checked as text by the validator, and it is not executed by the eval.

## Refreshing the snapshots

The prompt snapshots are kept equal to geo-server's output by a Rust test. After a change to the
fragment or the tool definitions:

```sh
GEO_UPDATE_EVAL_SNAPSHOTS=1 cargo test --manifest-path server/Cargo.toml -p geo-llm --test eval_snapshot
pnpm -C eval run replay --write-baseline
```

Commit the snapshots, the baseline and the report together. A snapshot that grows without a
baseline refresh fails `replay --check`.

The recordings do not need to be made again for this. Replay counts the fragment and the tool JSON
from the snapshots, and takes only the dataset briefs and the rest of the conversation from each
recording (the part of the system message from "Datasets you can use" on). So the refreshed
`mean_input_tokens` is the new prompt's size, even though the recordings were made with the old
fragment. The answers themselves are still the old model's, so re-record (scripted or live) when the
change could alter what a model writes.
