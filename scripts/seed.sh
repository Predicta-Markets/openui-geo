#!/bin/sh
# Uploads testdata/ to the local S3, then registers the sample datasets with a running geo-server
# and writes their IDs to examples/host-app/fixtures/datasets.json (name to ID).
# Prerequisite: the stack is up (`docker compose up -d`) and `rustfs-init` has exited 0, so the
# bucket exists, and geo-server is running with GEO_SERVER_TOKEN set (every /v1 route needs it).
# The upload is idempotent (`aws s3 sync` only uploads what changed). Registration is not: each run
# registers the datasets again under new IDs, unless datasets.json already names a dataset that
# geo-server still has. datasets.json is local to each machine and gitignored.
# Settings come from .env when present; defaults match .env.example.
set -eu
cd "$(dirname "$0")/.."
[ -f .env ] && { set -a; . ./.env; set +a; }
ENDPOINT=${GEO_S3_ENDPOINT_URL:-http://localhost:9000}
BUCKET=${GEO_S3_BUCKET:-openui-geo}
GEO_URL=${GEO_SERVER_URL:-http://localhost:8080}
TOKEN=${GEO_SERVER_TOKEN:-}
DATASETS=examples/host-app/fixtures/datasets.json
export AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID:-openui-geo}
export AWS_SECRET_ACCESS_KEY=${AWS_SECRET_ACCESS_KEY:-openui-geo-secret}
export AWS_DEFAULT_REGION=${GEO_S3_REGION:-us-east-1}

[ -n "$TOKEN" ] || { echo "seed: GEO_SERVER_TOKEN is not set. Every /v1 route needs it; set it in .env (see .env.example)." >&2; exit 1; }

if command -v aws >/dev/null 2>&1; then
  s3() { aws --endpoint-url "$ENDPOINT" "$@"; }
  SRC=testdata
else
  # No aws CLI: use the image, on the host network so localhost:9000 reaches the published port.
  s3() {
    docker run --rm --network host -v "$PWD/testdata:/testdata:ro" \
      -e AWS_ACCESS_KEY_ID -e AWS_SECRET_ACCESS_KEY -e AWS_DEFAULT_REGION \
      amazon/aws-cli:2.44.0 --endpoint-url "$ENDPOINT" "$@"
  }
  SRC=/testdata
fi

i=0
until s3 s3api head-bucket --bucket "$BUCKET" >/dev/null 2>&1; do
  i=$((i + 1))
  [ "$i" -lt 30 ] || { echo "seed: bucket $BUCKET not reachable at $ENDPOINT. Start the stack with 'docker compose up -d' and wait for rustfs-init to exit 0." >&2; exit 1; }
  sleep 1
done

s3 s3 sync "$SRC" "s3://$BUCKET/testdata/" --exclude README.md
echo "seed: uploaded to s3://$BUCKET/testdata/."

# json_field KEY: reads a JSON object on stdin and prints one top-level field ("" when absent).
json_field() { python3 -I -c 'import json,sys; v=json.load(sys.stdin).get(sys.argv[1]); print("" if v is None else v)' "$1"; }

# known_id NAME: the dataset ID that datasets.json already holds for NAME, if geo-server still has it.
known_id() {
  [ -f "$DATASETS" ] || return 0
  id=$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1])).get(sys.argv[2], ""))' "$DATASETS" "$1")
  [ -n "$id" ] || return 0
  code=$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $TOKEN" "$GEO_URL/v1/datasets/$id")
  [ "$code" = "200" ] && echo "$id"
  return 0
}

# register NAME FILE: uploads FILE as dataset NAME and prints its ID. Fails with the server's message.
register() {
  name=$1
  file=$2
  body=$(mktemp)
  code=$(curl -sS -o "$body" -w '%{http_code}' -H "Authorization: Bearer $TOKEN" \
    -F "file=@$file" --form-string "metadata={\"name\":\"$name\"}" "$GEO_URL/v1/datasets") \
    || { rm -f "$body"; echo "seed: could not reach geo-server at $GEO_URL. Start it and check GEO_SERVER_URL." >&2; exit 1; }
  case "$code" in
    201) id=$(json_field id < "$body") ;;
    202) id=$(poll_job "$(json_field job_id < "$body")" "$name") ;;
    *) echo "seed: upload of $name failed with HTTP $code: $(cat "$body")" >&2; rm -f "$body"; exit 1 ;;
  esac
  rm -f "$body"
  echo "$id"
}

# poll_job JOB NAME: waits for a background registration (GET /v1/jobs/{id}) and prints its dataset ID.
poll_job() {
  job=$1
  name=$2
  tries=0
  while [ "$tries" -lt 300 ]; do
    out=$(curl -sS -H "Authorization: Bearer $TOKEN" "$GEO_URL/v1/jobs/$job") || exit 1
    status=$(printf '%s' "$out" | json_field status)
    case "$status" in
      succeeded) printf '%s' "$out" | json_field dataset_id; return 0 ;;
      failed) echo "seed: registering $name failed: $(printf '%s' "$out" | json_field error)" >&2; exit 1 ;;
    esac
    tries=$((tries + 1))
    sleep 1
  done
  echo "seed: registering $name did not finish within 300 seconds (job $job)." >&2
  exit 1
}

# The three sample datasets. The name is the file stem, and the examples refer to it by that name.
ids=""
for pair in stages_sample:testdata/stages_sample.geoparquet wards_sample:testdata/wards_sample.pmtiles rainfall_sample:testdata/rainfall_sample.tif; do
  name=${pair%%:*}
  file=${pair#*:}
  id=$(known_id "$name")
  if [ -z "$id" ]; then
    id=$(register "$name" "$file")
    echo "seed: registered $name as $id"
  else
    echo "seed: $name already registered as $id, kept"
  fi
  ids="$ids $name=$id"
done

# Write name to ID, keeping names this run did not touch.
python3 -I - "$DATASETS" $ids <<'PY'
import json, os, sys
path, pairs = sys.argv[1], sys.argv[2:]
data = json.load(open(path)) if os.path.exists(path) else {}
for pair in pairs:
    name, _, id_ = pair.partition("=")
    data[name] = id_
os.makedirs(os.path.dirname(path), exist_ok=True)
with open(path, "w") as f:
    json.dump(data, f, indent=2, sort_keys=True)
    f.write("\n")
print(f"seed: wrote {path}")
PY
