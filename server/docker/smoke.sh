#!/usr/bin/env bash
# Smoke test for the geo-server image. Self-contained: it starts PostGIS and the image on a private
# network with only -e settings, then checks the ticket's acceptance criteria from the outside.
#
#   bash server/docker/smoke.sh IMAGE
#
# Needs a Docker daemon and bash. It pulls the PostGIS image on first use: POSTGIS_IMAGE, by default
# postgis/postgis:17-3.5. That tag is amd64 only, so arm64 hosts set POSTGIS_IMAGE to a multi-arch build of
# the same versions (CI uses imresamu/postgis:17-3.5). It runs in the Arya DinD daemon and in CI. No bind
# mounts: the daemon may not see this filesystem.
set -euo pipefail

image="${1:?usage: bash server/docker/smoke.sh IMAGE}"
postgis_image="${POSTGIS_IMAGE:-postgis/postgis:17-3.5}"
run="geo-smoke-$$"
net="$run-net"
pg="$run-pg"
app="$run-app"
work="$(mktemp -d)"
# A per-run token in the host=token form that GEO_SERVER_TOKEN reads.
token="$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')"
# A per-run tile signing key: the server does not start without GEO_TILE_SIGNING_SECRET.
signing_secret="$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')"
host_name=levdex

cleanup() {
  local status=$?
  docker rm -f "$app" "$pg" >/dev/null 2>&1 || true
  docker network rm "$net" >/dev/null 2>&1 || true
  rm -rf "$work"
  exit "$status"
}
trap cleanup EXIT

step() { echo "smoke: $*"; }
die() {
  echo "smoke: FAIL: $*" >&2
  docker logs "$app" 2>&1 | tail -n 60 >&2 || true
  exit 1
}

# GET or POST (when a JSON body is given) from inside the network, through the image's Python.
# Writes the body to $work/NAME.body; STATUS and CTYPE are set from the response.
FETCH_PY='
import sys, urllib.request, urllib.error
url, token = sys.argv[1], sys.argv[2]
data = sys.argv[3].encode() if len(sys.argv) > 3 else None
headers = {"Authorization": "Bearer " + token} if token else {}
if data is not None:
    headers["Content-Type"] = "application/json"
req = urllib.request.Request(url, data=data, headers=headers)
try:
    with urllib.request.urlopen(req, timeout=30) as r:
        status, ctype, body = r.status, r.headers.get("Content-Type", ""), r.read()
except urllib.error.HTTPError as e:
    status, ctype, body = e.code, e.headers.get("Content-Type", ""), e.read()
except OSError as e:
    status, ctype, body = 0, "", str(e).encode()
sys.stderr.write(f"{status} {ctype}\n")
sys.stdout.buffer.write(body)
'

fetch() { # NAME URL TOKEN [JSON_BODY]
  local name=$1 url=$2 tok=$3
  shift 3
  docker run --rm --network "$net" --entrypoint python3 "$image" -c "$FETCH_PY" "$url" "$tok" "$@" \
    >"$work/$name.body" 2>"$work/$name.meta" || true
  read -r STATUS CTYPE <"$work/$name.meta" || true
  STATUS=${STATUS:-0}
  CTYPE=${CTYPE:-}
}

# Reads the TileJSON centre and minzoom and prints the tile that holds the centre, as z/x/y.
TILE_PY='
import json, math, sys
tj = json.loads(sys.argv[1])
lon, lat = tj["center"][0], tj["center"][1]
z = int(tj.get("minzoom", 0))
n = 2 ** z
x = int(math.floor((lon + 180.0) / 360.0 * n))
lat_r = math.radians(lat)
y = int(math.floor((1.0 - math.log(math.tan(lat_r) + 1.0 / math.cos(lat_r)) / math.pi) / 2.0 * n))
print(f"{z}/{x}/{y}")
'

PORTS_PY='
import socket, sys
host = sys.argv[1]
def reachable(port):
    try:
        socket.create_connection((host, port), timeout=5).close()
        return True
    except OSError:
        return False
public, sidecar = reachable(8080), reachable(8081)
print(f"8080 reachable={public} 8081 reachable={sidecar}")
sys.exit(0 if public and not sidecar else 1)
'

start_app() {
  docker run -d --name "$app" --network "$net" \
    -e GEO_SERVER_TOKEN="$host_name=$token" \
    -e GEO_TILE_SIGNING_SECRET="$signing_secret" \
    -e GEO_DATABASE_URL="postgres://geo:geo@$pg:5432/geo" \
    -e GEO_PUBLIC_URL=http://localhost:8080 \
    "$image" >/dev/null
}

# Waits until /health is 200 with the raster sidecar up. /health is open; it is 200 only once serve runs.
wait_health() {
  local i running
  for i in $(seq 1 60); do
    running="$(docker inspect -f '{{.State.Running}}' "$app" 2>/dev/null || echo false)"
    [ "$running" = true ] || die "the container stopped before /health was up"
    fetch health "http://$app:8080/health" ""
    if [ "$STATUS" = 200 ] && grep -Eq '"raster": ?"up"' "$work/health.body"; then
      return 0
    fi
    sleep 2
  done
  die "/health was not 200 with raster up after 120 s (last status $STATUS)"
}

step "PostGIS ($postgis_image) on a private network"
docker network create "$net" >/dev/null
docker run -d --name "$pg" --network "$net" \
  -e POSTGRES_USER=geo -e POSTGRES_PASSWORD=geo -e POSTGRES_DB=geo \
  "$postgis_image" >/dev/null
ready=0
for _ in $(seq 1 90); do
  # Over TCP inside the container: the init server listens on the socket only, so this waits for the real one.
  if docker exec "$pg" psql -h 127.0.0.1 -U geo -d geo -tAc 'SELECT 1' >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 2
done
[ "$ready" = 1 ] || die "PostGIS did not accept connections"

step "geo-server image with only environment variables"
start_app
wait_health

step "docs"
fetch docs "http://$app:8080/docs" ""
[ "$STATUS" = 200 ] || die "/docs returned $STATUS"

step "register the sample raster (direct insert: no raster registration route yet)"
docker exec -i "$pg" psql -h 127.0.0.1 -U geo -d geo -v ON_ERROR_STOP=1 -q <<'SQL'
INSERT INTO datasets (id, kind, source, name, location, crs_source, owner_host, pinned, managed)
VALUES ('ds_smoke_rainfall', 'raster', 'titiler', 'Rainfall sample',
        '/opt/geo/fixtures/rainfall_sample.tif', 'EPSG:4326', 'levdex', false, false);
SQL

step "raster tiles: TileJSON, then one PNG tile"
fetch tilejson "http://$app:8080/v1/tiles/ds_smoke_rainfall.json" "$token"
[ "$STATUS" = 200 ] || die "TileJSON returned $STATUS: $(cat "$work/tilejson.body")"
tile="$(docker run --rm --entrypoint python3 "$image" -c "$TILE_PY" "$(cat "$work/tilejson.body")")"
fetch tile "http://$app:8080/v1/tiles/ds_smoke_rainfall/$tile?colormap=blues&rescale=0,100" "$token"
[ "$STATUS" = 200 ] || die "tile $tile returned $STATUS"
case "$CTYPE" in image/png*) ;; *) die "tile content type is $CTYPE, not image/png" ;; esac
head -c 8 "$work/tile.body" | cmp -s - <(printf '\211PNG\r\n\032\n') || die "tile $tile is not a PNG"

step "guarded query path: DuckDB with the spatial extension over a GeoParquet dataset"
# A query must read a dataset. docker cp streams the fixture through the client, so no bind mount is needed.
docker cp "$(dirname "$0")/../../testdata/nairobi_wards_sample.geoparquet" "$app:/var/lib/geo-server/smoke_wards.geoparquet" >/dev/null
docker exec -i "$pg" psql -h 127.0.0.1 -U geo -d geo -v ON_ERROR_STOP=1 -q <<'SQL'
INSERT INTO datasets (id, kind, source, name, location, crs_source, owner_host, pinned, managed)
VALUES ('ds_smoke_wards', 'vector', 'duckdb', 'Wards sample',
        '/var/lib/geo-server/smoke_wards.geoparquet', 'EPSG:4326', 'levdex', false, false);
SQL
fetch query "http://$app:8080/v1/query" "$token" \
  '{"sql":"SELECT count(*) AS n, min(ST_Area(geometry)) >= 0 AS areas FROM ds_smoke_wards","format":"json"}'
[ "$STATUS" = 200 ] || die "/v1/query returned $STATUS: $(cat "$work/query.body")"

step "guarded query path: the h3 extension HexLayer aggregates with"
fetch hexquery "http://$app:8080/v1/query" "$token" \
  '{"sql":"SELECT h3_h3_to_string(h3_latlng_to_cell(ST_Y(ST_Centroid(geometry)), ST_X(ST_Centroid(geometry)), 8)) AS h3, count(*) AS n FROM ds_smoke_wards GROUP BY 1","format":"json"}'
[ "$STATUS" = 200 ] || die "h3 query returned $STATUS: $(cat "$work/hexquery.body")"

step "runs as a non-root user"
uid="$(docker exec "$app" id -u)"
[ "$uid" != 0 ] || die "the container runs as root"
echo "smoke: uid $uid"

step "the sidecar port is not reachable from a second container (8080 is, as the positive control)"
docker run --rm --network "$net" --entrypoint python3 "$image" -c "$PORTS_PY" "$app" \
  || die "port check failed: 8080 must answer and 8081 must refuse"

step "killing the sidecar stops the container with a failure"
docker exec "$app" sh -c 'for p in /proc/[0-9]*; do tr "\0" " " < "$p/cmdline" 2>/dev/null | grep -q "[g]eo-raster" && kill -TERM "${p#/proc/}"; done' || true
for _ in $(seq 1 60); do
  [ "$(docker inspect -f '{{.State.Running}}' "$app")" = false ] && break
  sleep 1
done
code="$(docker inspect -f '{{.State.ExitCode}}' "$app")"
[ "$(docker inspect -f '{{.State.Running}}' "$app")" = false ] || die "the container kept running after the sidecar was killed"
[ "$code" != 0 ] || die "the container exited 0 after the sidecar was killed; it must exit non-zero"
echo "smoke: exit status $code"

step "docker stop reaches both children (exit within the stop timeout, not SIGKILL)"
docker rm -f "$app" >/dev/null
start_app
wait_health
started="$(date +%s)"
docker stop -t 30 "$app" >/dev/null
elapsed=$(( $(date +%s) - started ))
code="$(docker inspect -f '{{.State.ExitCode}}' "$app")"
[ "$code" != 137 ] || die "docker stop had to SIGKILL the container (exit 137)"
[ "$elapsed" -lt 30 ] || die "docker stop took $elapsed s"
echo "smoke: stopped in ${elapsed} s with exit status $code"

echo "smoke: all checks passed"
