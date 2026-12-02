#!/usr/bin/env bash
set -u

NORN="./target/debug/norn"
TMP=$(mktemp -d)
trap 'chmod -R u+w "$TMP" 2>/dev/null || true; rm -rf "$TMP"' EXIT

echo "=== Repro 1: one-sided symlink in scratch dir crashes write_patch ==="
REPO1="$TMP/repo1"
cp -a examples/demo-repo "$REPO1"
cat > "$TMP/policy.toml" <<'EOF'
policy_version = 1
name = "repro"
[filesystem]
read = ["**"]
write = ["src/**"]
deny = [".env", ".git/**"]
scratch = [".pytest_cache/**"]
[exec]
allow = [["python3"]]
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
EOF
cat > "$TMP/script1.toml" <<'EOF'
task = "scratch symlink"
[[step]]
tool = "exec"
argv = ["python3", "-c", "import os; os.makedirs('/work/.pytest_cache', exist_ok=True); os.symlink('nowhere', '/work/.pytest_cache/link')"]
EOF
"$NORN" --state-dir "$TMP/state1" run --repo "$REPO1" --policy "$TMP/policy.toml" --script "$TMP/script1.toml" 2>&1 || true

echo ""
echo "=== Repro 2: norn apply fails with EACCES on new 0o555 dir containing a file ==="
REPO2="$TMP/repo2"
cp -a examples/demo-repo "$REPO2"
cat > "$TMP/script2.toml" <<'EOF'
task = "readonly dir"
[[step]]
tool = "exec"
argv = ["python3", "-c", "import os; os.mkdir('/work/src/ro'); open('/work/src/ro/f.py', 'w').write('x = 1\\n'); os.chmod('/work/src/ro', 0o555)"]
EOF
id2=$("$NORN" --state-dir "$TMP/state2" run --quiet --repo "$REPO2" --policy "$TMP/policy.toml" --script "$TMP/script2.toml")
echo "run_id=$id2"
"$NORN" --state-dir "$TMP/state2" apply "$id2" 2>&1 || true
ls -la "$REPO2/src"

echo ""
echo "=== Repro 3: queue add --task='- fix' succeeds then queue run fails ==="
REPO3="$TMP/repo3"
cp -a examples/demo-repo "$REPO3"
"$NORN" --state-dir "$TMP/state3" queue add --repo "$REPO3" --policy "$TMP/policy.toml" --task="- fix bug"
"$NORN" --state-dir "$TMP/state3" queue run 2>&1 || true
"$NORN" --state-dir "$TMP/state3" queue status
