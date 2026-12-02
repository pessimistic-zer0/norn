#!/usr/bin/env bash
set -u

NORN="./target/debug/norn"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

echo "=== Repro 5: Secrets::expand infinite loop when secret value contains {secret:...} ==="
REPO5="$TMP/repo5"
cp -a examples/demo-repo "$REPO5"
cat > "$TMP/policy5.toml" <<'EOF'
policy_version = 1
name = "repro5"
[filesystem]
read = ["**"]
write = ["src/**"]
deny = [".env", ".git/**"]
[exec]
allow = []
[sandbox]
ro_mounts = ["/nix/store"]
[limits]
memory_mb = 256
pids = 64
cpu_percent = 100
call_timeout_s = 10
max_output_kb = 64
max_tool_calls = 10
workspace_mb = 256
[secrets]
TOK = { from = "env" }
[external]
timeout_ms = 500
attempts = 1
[[external.service]]
name = "svc"
url = "https://127.0.0.1:9/apply"
approval = false
[external.service.headers]
Authorization = "Bearer {secret:TOK}"
EOF
cat > "$TMP/script5.toml" <<'EOF'
task = "secret expand loop"
[[step]]
tool = "ext.call"
service = "svc"
payload = "hi"
EOF
TOK='12345678{secret:TOK}' timeout 3s "$NORN" --state-dir "$TMP/state5" run --repo "$REPO5" --policy "$TMP/policy5.toml" --script "$TMP/script5.toml" 2>&1
echo "exit_code=$? (124 = timed out after 3s in infinite loop)"

echo ""
echo "=== Repro 6: ext::send silently discards >10MB or non-UTF8 response body ==="
python3 - <<'PY' "$NORN" "$TMP"
import http.server, threading, subprocess, sys, os, shutil

norn, tmp = sys.argv[1], sys.argv[2]

class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        body = self.rfile.read(n)
        self.send_response(200)
        if body == b"nonutf8":
            resp = b"prefix-\xff\xfe-suffix"
        else:
            resp = b"A" * (11 * 1024 * 1024)
        self.send_header("Content-Length", str(len(resp)))
        self.end_headers()
        self.wfile.write(resp)
    def log_message(self, *args):
        pass

srv = http.server.HTTPServer(("127.0.0.1", 0), Handler)
port = srv.server_address[1]
t = threading.Thread(target=srv.serve_forever, daemon=True)
t.start()

repo = os.path.join(tmp, "repo6")
shutil.copytree("examples/demo-repo", repo)
pol = os.path.join(tmp, "policy6.toml")
with open(pol, "w") as f:
    f.write(f"""policy_version = 1
name = "repro6"
[filesystem]
read = ["**"]
write = ["src/**"]
deny = [".env", ".git/**"]
[exec]
allow = []
[sandbox]
ro_mounts = ["/nix/store"]
[limits]
memory_mb = 256
pids = 64
cpu_percent = 100
call_timeout_s = 10
max_output_kb = 64
max_tool_calls = 10
workspace_mb = 256
[external]
timeout_ms = 5000
attempts = 1
[[external.service]]
name = "svc"
url = "http://127.0.0.1:{port}/apply"
""")
scr = os.path.join(tmp, "script6.toml")
with open(scr, "w") as f:
    f.write("""task = "ext body"
[[step]]
tool = "ext.call"
service = "svc"
payload = "nonutf8"
[[step]]
tool = "ext.call"
service = "svc"
payload = "huge"
""")
state = os.path.join(tmp, "state6")
eid = subprocess.check_output([norn, "--state-dir", state, "run", "--quiet", "--repo", repo, "--policy", pol, "--script", scr], text=True).strip()
for c in ["1", "2"]:
    out = subprocess.check_output([norn, "--state-dir", state, "trace", eid, "--call", c], text=True)
    print(f"--- Call {c} ---")
    print(out)
srv.shutdown()
PY

echo ""
echo "=== Repro 4b: EventLog::open before lock_execution fails with SQLITE_BUSY instead of waiting on lock ==="
REPO4B="$TMP/repo4b"
cp -a examples/demo-repo "$REPO4B"
STATE4B="$TMP/state4b"
"$NORN" --state-dir "$STATE4B" run --quiet --repo "$REPO4B" --policy "$TMP/policy6.toml" --script <(printf 'task="t"\n[[step]]\ntool="fs.list"\npath="."\n') > "$TMP/eid4b"
EID4B=$(cat "$TMP/eid4b")
python3 - <<'PY' "$NORN" "$STATE4B" "$EID4B"
import sqlite3, fcntl, subprocess, sys, time, os

norn, state, eid = sys.argv[1], sys.argv[2], sys.argv[3]
edir = os.path.join(state, "executions", eid)
lock_f = open(os.path.join(edir, "lock"), "w")
fcntl.flock(lock_f, fcntl.LOCK_EX)
conn = sqlite3.connect(os.path.join(edir, "log.db"))
conn.execute("BEGIN IMMEDIATE")
# Simulate a writer holding lock + active SQLite transaction for 0.5s, then releasing
import threading
def release():
    time.sleep(0.5)
    conn.rollback()
    conn.close()
    fcntl.flock(lock_f, fcntl.LOCK_UN)
    lock_f.close()
threading.Thread(target=release, daemon=True).start()
p = subprocess.run([norn, "--state-dir", state, "apply", eid], capture_output=True, text=True)
print("exit:", p.returncode)
print("stderr:", p.stderr.strip())
PY
