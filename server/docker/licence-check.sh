#!/usr/bin/env bash
# Licence gate for the geo-server image. Reads the Rust crates (cargo metadata, from Cargo.lock) and the
# Python packages of the sidecar venv (from the image), then runs server/docker/licence_check.py.
# OS packages from the base image are written to the report, not gated.
#
#   bash server/docker/licence-check.sh IMAGE OUTDIR
#
# Writes OUTDIR/licence-report.md (and the inputs next to it). Exits 1 on a licence that is not allowed.
set -euo pipefail

image="${1:?usage: bash server/docker/licence-check.sh IMAGE OUTDIR}"
out="${2:?usage: bash server/docker/licence-check.sh IMAGE OUTDIR}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
mkdir -p "$out"

cargo metadata --manifest-path "$root/server/Cargo.toml" --locked --format-version 1 >"$out/cargo-metadata.json"

# The venv's own interpreter, so the list is the sidecar's packages and not the base image's.
docker run --rm --entrypoint /opt/raster/.venv/bin/python "$image" -c '
import json
from importlib.metadata import distributions
rows = []
for d in distributions():
    m = d.metadata
    if not m.get("Name"):
        continue
    rows.append({
        "name": m["Name"],
        "version": m.get("Version"),
        "license_expression": m.get("License-Expression"),
        "license": m.get("License"),
        "classifiers": [c for c in (m.get_all("Classifier") or []) if c.startswith("License ::")],
    })
print(json.dumps(sorted(rows, key=lambda r: r["name"].lower())))
' >"$out/python-packages.json"

docker run --rm --entrypoint sh "$image" -c "dpkg-query -W -f='\${Package} \${Version}\n'" >"$out/os-packages.txt"

python3 "$here/licence_check.py" \
  --cargo "$out/cargo-metadata.json" \
  --python "$out/python-packages.json" \
  --exceptions "$here/licence-exceptions.txt" \
  --os-packages "$out/os-packages.txt" \
  --report "$out/licence-report.md"
