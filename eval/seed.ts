// Registers the fixtures the evaluation questions use, under stable names. scripts/seed.sh uploads
// testdata/ to the bucket but registers nothing; this step does, and skips any name already present.
// Run it after the files are in the bucket: `pnpm -C eval seed` with GEO_SERVER_URL and GEO_SERVER_TOKEN.
import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { type GeoConnection, connectionFromEnv, getOk, listDatasets, postOk } from "./src/geo";

const TESTDATA = join(dirname(fileURLToPath(import.meta.url)), "..", "testdata");
const BUCKET_PREFIX = "s3://openui-geo/testdata/";
const JOB_TIMEOUT_MS = 120_000;

export interface SeedSpec {
  /** Stable name the questions use (`datasets:` in eval/questions.yaml). */
  name: string;
  kind: "vector" | "points" | "raster";
  /** A URL under an allowed prefix, or a local fixture uploaded as a file part. */
  source: { url: string } | { file: string };
}

/** The five datasets the questions need. GeoJSON cannot be registered by URL, so parcels is uploaded. */
export const SEED: readonly SeedSpec[] = [
  { name: "wards", kind: "vector", source: { url: `${BUCKET_PREFIX}nairobi_wards_sample.geoparquet` } },
  { name: "counties", kind: "vector", source: { url: `${BUCKET_PREFIX}nairobi_counties_sample.geoparquet` } },
  { name: "stages", kind: "points", source: { url: `${BUCKET_PREFIX}stages_sample.geoparquet` } },
  { name: "rainfall", kind: "raster", source: { url: `${BUCKET_PREFIX}rainfall_sample.tif` } },
  { name: "parcels", kind: "vector", source: { file: "parcels_sample.geojson" } },
];

interface JobView {
  id: string;
  status: string;
  dataset_id?: string | null;
  error?: { code?: string; message?: string } | null;
}

/** Waits for an upload job: `succeeded` gives the dataset ID, `failed` throws with the job's error. */
export async function waitForJob(conn: GeoConnection, jobId: string, timeoutMs = JOB_TIMEOUT_MS): Promise<string> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const job = (await getOk(conn, `/v1/jobs/${encodeURIComponent(jobId)}`)) as JobView;
    if (job.status === "succeeded" && job.dataset_id) return job.dataset_id;
    if (job.status === "failed") {
      throw new Error(`job ${jobId} failed: ${job.error?.code ?? "error"}: ${job.error?.message ?? "no message"}`);
    }
    if (Date.now() > deadline) throw new Error(`job ${jobId} did not finish within ${timeoutMs / 1000} seconds`);
    await new Promise((resolve) => setTimeout(resolve, 1000));
  }
}

/** Registers one spec and returns the dataset ID. A `202` answer is an upload job, so it is awaited. */
export async function registerSpec(conn: GeoConnection, spec: SeedSpec): Promise<string> {
  const metadata = { name: spec.name };
  let created: unknown;
  if ("url" in spec.source) {
    created = await postOk(conn, "/v1/datasets", {
      json: { url: spec.source.url, kind: spec.kind, metadata },
    });
  } else {
    const bytes = await readFile(join(TESTDATA, spec.source.file));
    const form = new FormData();
    form.append("file", new Blob([bytes]), spec.source.file);
    form.append("kind", spec.kind);
    form.append("metadata", JSON.stringify(metadata));
    created = await postOk(conn, "/v1/datasets", { form });
  }
  const body = created as { id?: string; job_id?: string };
  if (body.id) return body.id;
  if (body.job_id) return waitForJob(conn, body.job_id);
  throw new Error(`registering ${spec.name} gave no dataset ID or job: ${JSON.stringify(created)}`);
}

export interface SeedOutcome {
  name: string;
  id: string;
  action: "registered" | "already present";
}

/** Registers every spec whose name is not registered yet. Returns the name and ID of each. */
export async function seed(conn: GeoConnection, specs: readonly SeedSpec[] = SEED): Promise<SeedOutcome[]> {
  const existing = new Map((await listDatasets(conn)).map((d) => [d.name, d.id]));
  const outcomes: SeedOutcome[] = [];
  for (const spec of specs) {
    const present = existing.get(spec.name);
    if (present) {
      outcomes.push({ name: spec.name, id: present, action: "already present" });
      continue;
    }
    const id = await registerSpec(conn, spec);
    outcomes.push({ name: spec.name, id, action: "registered" });
  }
  return outcomes;
}

async function main(): Promise<void> {
  const conn = connectionFromEnv();
  const outcomes = await seed(conn);
  for (const o of outcomes) console.log(`${o.name}: ${o.id} (${o.action})`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err: unknown) => {
    console.error(err instanceof Error ? err.message : err);
    process.exit(1);
  });
}
