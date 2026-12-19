#!/usr/bin/env bash
# Supervisor scenarios for server/docker/entrypoint.sh, with stub geo-raster and geo-server binaries on PATH.
# No Docker, no database. Run: bash server/docker/entrypoint_test.sh   (inside `ws` in Arya runs)
set -u

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
entry="$here/entrypoint.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"

cat > "$work/bin/geo-raster" <<'STUB'
#!/usr/bin/env bash
echo "$$" > "$STUB_DIR/raster.pid"
echo "GEO_RASTER_HOST=${GEO_RASTER_HOST:-unset} GEO_RASTER_PORT=${GEO_RASTER_PORT:-unset}" > "$STUB_DIR/raster.env"
[ -n "${STUB_RASTER_FAIL:-}" ] && exit 2
exec python3 -c '
import http.server
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.end_headers(); self.wfile.write(b"{}")
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", 8081), H).serve_forever()
'
STUB

cat > "$work/bin/geo-server" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  migrate) [ -n "${STUB_MIGRATE_FAIL:-}" ] && exit 1; exit 0 ;;
  serve)
    echo "$$" > "$STUB_DIR/serve.pid"
    if [ -n "${STUB_SERVE_EXIT:-}" ]; then sleep 1; exit "$STUB_SERVE_EXIT"; fi
    trap 'exit 0' TERM INT
    while :; do sleep 0.1; done ;;
esac
STUB
chmod +x "$work/bin/"*

pass=0
fail=0
check() {
  if [ "$2" = ok ]; then pass=$((pass + 1)); echo "PASS $1"; else fail=$((fail + 1)); echo "FAIL $1"; fi
}
# A process is alive unless it is gone or a zombie (an unreaped child still answers kill -0).
alive_pid() { [ -r "/proc/$1/stat" ] && { read -r _ _ s _ < "/proc/$1/stat"; [ "$s" != Z ]; }; }
alive() { [ -f "$1" ] && alive_pid "$(cat "$1")"; }
run_case() {
  name=$1
  shift
  D="$work/$name"
  mkdir -p "$D"
  env -i PATH="$work/bin:/usr/bin:/bin" STUB_DIR="$D" "$@" bash "$entry" > "$D/out" 2>&1 &
  EP=$!
}
RES=""
wait_exit() {
  for _ in $(seq 1 "$2"); do
    if ! alive_pid "$1"; then wait "$1"; RES=$?; return; fi
    sleep 1
  done
  RES=timeout
}
wait_file() {
  for _ in $(seq 1 40); do [ -f "$1" ] && return; sleep 0.5; done
}

# 1. Both children start; TERM (docker stop, through tini) reaches both; exit status is serve's (0).
run_case happy
wait_file "$D/serve.pid"; sleep 1
alive "$D/raster.pid" && alive "$D/serve.pid" && check "1a both children running" ok || check "1a both children running" bad
kill -TERM "$EP"; wait_exit "$EP" 15
[ "$RES" = 0 ] && check "1b TERM exits 0 ($RES)" ok || { check "1b TERM exits 0 ($RES)" bad; cat "$D/out"; }
alive "$D/raster.pid" && check "1c sidecar stopped" bad || check "1c sidecar stopped" ok
alive "$D/serve.pid" && check "1d serve stopped" bad || check "1d serve stopped" ok

# 2. Sidecar killed: the container exits non-zero and serve is stopped.
run_case sidecar_killed
wait_file "$D/serve.pid"; sleep 1
kill -TERM "$(cat "$D/raster.pid")"; wait_exit "$EP" 15
[ "$RES" != timeout ] && [ "$RES" != 0 ] && check "2a exits non-zero ($RES)" ok || check "2a exits non-zero ($RES)" bad
alive "$D/serve.pid" && check "2b serve stopped" bad || check "2b serve stopped" ok

# 3. serve exits with status 3: the container exits non-zero and the sidecar is stopped.
run_case serve_exits STUB_SERVE_EXIT=3
wait_exit "$EP" 20
[ "$RES" != timeout ] && [ "$RES" != 0 ] && check "3a exits non-zero ($RES)" ok || check "3a exits non-zero ($RES)" bad
alive "$D/raster.pid" && check "3b sidecar stopped" bad || check "3b sidecar stopped" ok

# 4. migrate fails: sidecar stopped, serve never started, exit 1.
run_case migrate_fails STUB_MIGRATE_FAIL=1
wait_exit "$EP" 20
[ "$RES" = 1 ] && check "4a exits 1 ($RES)" ok || check "4a exits 1 ($RES)" bad
[ -f "$D/serve.pid" ] && check "4b serve never started" bad || check "4b serve never started" ok
alive "$D/raster.pid" && check "4c sidecar stopped" bad || check "4c sidecar stopped" ok

# 5. Sidecar exits before it is ready: fails fast with exit 1.
run_case sidecar_dies STUB_RASTER_FAIL=1
wait_exit "$EP" 20
[ "$RES" = 1 ] && check "5a fails fast, exit 1 ($RES)" ok || check "5a fails fast, exit 1 ($RES)" bad

# 6. The environment cannot widen the sidecar: host and port are forced to 127.0.0.1:8081.
run_case forced GEO_RASTER_HOST=0.0.0.0 GEO_RASTER_PORT=9999
wait_file "$D/raster.env"
grep -qx 'GEO_RASTER_HOST=127.0.0.1 GEO_RASTER_PORT=8081' "$D/raster.env" \
  && check "6a sidecar forced to 127.0.0.1:8081" ok \
  || { check "6a sidecar forced to 127.0.0.1:8081" bad; cat "$D/raster.env"; }
kill -TERM "$EP"; wait_exit "$EP" 15

echo "pass=$pass fail=$fail"
[ "$fail" -eq 0 ]
