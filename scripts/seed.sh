#!/bin/sh
# Uploads testdata/ to the local S3 and registers the datasets with a running geo-server.
# Prerequisite: the stack is up (`docker compose up -d`) and `rustfs-init` has exited 0, so the
# bucket exists. Idempotent: `aws s3 sync` only uploads what changed.
# Settings come from .env when present; defaults match .env.example.
set -eu
cd "$(dirname "$0")/.."
[ -f .env ] && { set -a; . ./.env; set +a; }
ENDPOINT=${GEO_S3_ENDPOINT_URL:-http://localhost:9000}
BUCKET=${GEO_S3_BUCKET:-openui-geo}
export AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID:-openui-geo}
export AWS_SECRET_ACCESS_KEY=${AWS_SECRET_ACCESS_KEY:-openui-geo-secret}
export AWS_DEFAULT_REGION=${GEO_S3_REGION:-us-east-1}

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

# Registration: no-op until the registry endpoint (POST /v1/datasets) exists.
echo "seed: uploaded to s3://$BUCKET/testdata/. Dataset registration skipped (registry not built yet)."
