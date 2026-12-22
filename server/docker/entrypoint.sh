#!/usr/bin/env bash
# Supervisor for the geo-server image: the TiTiler raster sidecar and geo-server, in one container.
#
# Order: start the sidecar, wait for its /healthz, run `geo-server migrate` (if it fails, stop the sidecar
# and exit non-zero), then start `geo-server serve`. Both run in the background and this script keeps both
# PIDs, so it is not an exec: an exec would leave the sidecar unwatched.
#
# Exit: when a child exits, the other is stopped and the script exits non-zero (an unexpected exit of any
# child is a failure, whatever its status). A TERM or INT sent here (docker stop, through tini) is forwarded
# to both children; the script then exits with `serve`'s status.
#
# The sidecar listens on 127.0.0.1 only. The host, port and URL are set here, so an env file cannot expose it.
set -euo pipefail

log() { printf 'geo-entrypoint: %s\n' "$*" >&2; }

# Started as root (a platform that mounts a root-owned volume on /var/lib/geo-server, such as Railway
# with RAILWAY_RUN_UID=0): make the data directories and hand them to the geo user, then run this
# script again as geo. Nothing else runs as root.
GEO_DATA_DIR="${GEO_DATA_DIR:-/var/lib/geo-server}"
if [ "$(id -u)" = 0 ] && id geo >/dev/null 2>&1; then
  mkdir -p "$GEO_DATA_DIR/scratch" "$GEO_DATA_DIR/derived" "$GEO_DATA_DIR/boundary-geometry" "$GEO_DATA_DIR/query-cache"
  chown -R geo:geo "$GEO_DATA_DIR"
  log "data directories handed to the geo user; dropping root"
  exec setpriv --reuid=geo --regid=geo --init-groups -- env HOME="$GEO_DATA_DIR" bash "$0" "$@"
fi

# The sidecar is reached only from this container. Forced, not defaulted, so an .env cannot widen it.
export GEO_RASTER_HOST=127.0.0.1
export GEO_RASTER_PORT=8081
export GEO_RASTER_URL="${GEO_RASTER_URL:-http://127.0.0.1:8081}"

sidecar_pid=""
serve_pid=""
stopping=0

stop_children() {
  stopping=1
  if [ -n "$serve_pid" ]; then kill -TERM "$serve_pid" 2>/dev/null || true; fi
  if [ -n "$sidecar_pid" ]; then kill -TERM "$sidecar_pid" 2>/dev/null || true; fi
}

# A signal interrupts `wait -n`; the handler forwards it and the loop below waits for the children to exit.
trap 'log "stop requested"; stop_children' TERM INT

sidecar_ready() {
  python3 -c 'import urllib.request; urllib.request.urlopen("http://127.0.0.1:8081/healthz", timeout=2)' >/dev/null 2>&1
}

geo-raster &
sidecar_pid=$!

ready=0
for _ in $(seq 1 60); do
  if ! kill -0 "$sidecar_pid" 2>/dev/null; then
    log "the raster sidecar exited before it was ready"
    exit 1
  fi
  if sidecar_ready; then
    ready=1
    break
  fi
  sleep 1
done
if [ "$ready" -ne 1 ]; then
  log "the raster sidecar was not ready after 60 s"
  stop_children
  wait "$sidecar_pid" 2>/dev/null || true
  exit 1
fi

if ! geo-server migrate; then
  log "migrate failed; stopping the raster sidecar"
  stop_children
  wait "$sidecar_pid" 2>/dev/null || true
  exit 1
fi

geo-server serve &
serve_pid=$!

# Wait until both children are gone. Each reaped child clears its PID; a signal leaves the PID set.
# A child that ends while we are not stopping is a failure: stop the other one and remember it.
failed=0
serve_rc=1
while [ -n "$sidecar_pid" ] || [ -n "$serve_pid" ]; do
  finished=""
  rc=0
  wait -n -p finished || rc=$?
  # bash leaves the -p variable unset when a signal interrupts the wait, so read it with a default.
  if [ -z "${finished:-}" ]; then
    continue
  fi
  if [ "$finished" = "$serve_pid" ]; then
    serve_pid=""
    serve_rc=$rc
    if [ "$stopping" -eq 0 ]; then
      log "geo-server exited with status $rc; stopping the raster sidecar"
      failed=1
    fi
  elif [ "$finished" = "$sidecar_pid" ]; then
    sidecar_pid=""
    if [ "$stopping" -eq 0 ]; then
      log "the raster sidecar exited with status $rc; stopping geo-server"
      failed=1
    fi
  else
    continue
  fi
  stop_children
done

if [ "$failed" -eq 1 ]; then
  exit 1
fi
exit "$serve_rc"
