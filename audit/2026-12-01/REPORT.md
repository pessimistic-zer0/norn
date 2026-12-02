# Software Engineering Audit — Norn (`v1.4.1`)

**Date:** 2026-12-01  
**Commit:** `dd4d81f` (`main`, clean working tree)  
**Toolchain & Environment:** NixOS Linux (`cargo 1.95.0`, `rustc 1.95.0`, `clippy 0.1.95`, `systemd-run` delegated cgroup v2)

---

## 1. Executive Summary

### Overall Health
The codebase is well-structured, disciplined, and unusually thorough in its core trust boundaries (`openat2(RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS)` in [`src/sandbox/beneath.rs`](../../src/sandbox/beneath.rs), user/mount/PID/network namespaces + Landlock + seccomp + cgroups in [`src/sandbox/`](../../src/sandbox/mod.rs), and SQLite WAL `synchronous=FULL` intent logging in [`src/log.rs`](../../src/log.rs)). All 274 `cargo test` unit and integration tests and `cargo clippy --all-targets -- -D warnings` passed on the `nix` preset during this audit.

The primary defects found are **not** sandbox escapes; they are **correctness, durability-boundary, and availability bugs** in patch generation, execution lock ordering, `norn apply`, secret template expansion, external HTTP response handling, and proxy shutdown.

### Top 5 Risks
1. **[F-001 | High] One-sided symlinks inside `scratch` folders crash patch generation (`norn run`, `norn finish`, `norn trace --diff`)**, losing the ability to emit `result.patch` or `execution.finished` after a successful run.
2. **[F-002 | High] `EventLog::open` runs and caches `next_seq` before acquiring `lock_execution`**, causing `UNIQUE constraint failed: events.seq` under lock contention — including leaving `norn apply` partially applied to the user's repo without recording `result.applied`.
3. **[F-003 | Medium] `norn apply` applies restrictive directory permissions (`0o555`/`0o500`) before populating child files**, failing with `EACCES` and leaving the target repository half-applied.
4. **[F-004 | Medium] `Secrets::expand` loops infinitely (100% CPU hang) or double-expands if a secret value contains `{secret:...}`**.
5. **[F-005 | Medium] `ext::send` silently discards HTTP response bodies larger than `ureq`'s 10 MiB default or containing non-UTF-8 bytes**, returning `body: ""` to the agent with HTTP 200.

### Immediate Actions
- Fix `checkpoint::patch_text` to exclude `scratch` paths from `diff`'s stderr symlink-complaint accounting (or pass `--exclude` / compare filtered trees).
- Move `lock_execution` *before* `EventLog::open` in every mutating command (`recover`, `resume`, `reopen`, `finish_execution`, `apply`) and configure SQLite `busy_timeout` on `EventLog::open_inner`.
- Defer `Op::Dir` `set_permissions` until after file/link operations in `checkpoint::apply_changes`.

---

## 2. Architecture and Threat-Model Summary

### Architecture & Data Flow
`norn` is a synchronous Rust CLI and MCP stdio server (`~15.6k` LOC in `src/`) that mediates all actions of an untrusted coding agent (scripted TOML, OpenAI-compatible LLM via `ureq`, or MCP client over stdio):

1. **Entry points ([`src/main.rs`](../../src/main.rs), [`src/mcp.rs`](../../src/mcp.rs), [`src/queue.rs`](../../src/queue.rs)):** Self-reexecutes into a delegated systemd user scope (`systemd-run --user --scope -p Delegate=yes`), parses CLI/MCP JSON-RPC requests, or manages queued jobs in `queue/queue.db` across per-job cgroups.
2. **Setup ([`src/workspace.rs`](../../src/workspace.rs), [`src/policy.rs`](../../src/policy.rs), [`src/secrets.rs`](../../src/secrets.rs)):** Validates the TOML policy (`policy_version = 1`), loads host secrets from env/files, resolves allowed `exec` programs, copies the repository to `<state_dir>/executions/<id>/work/` omitting `deny`/`skip`/`ro_dirs`, and takes base checkpoint `cp-0000`.
3. **Gateway ([`src/gateway.rs`](../../src/gateway.rs), [`src/approval.rs`](../../src/approval.rs)):** Logs `tool.requested` -> resolves paths via `openat2(RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS)` -> checks policy & approvals -> fsyncs `tool.intent` -> executes tool -> reverts `exec` changes outside `write`/`scratch` globs -> creates checkpoint `cp-000N` (`cp -a --reflink=auto`) -> logs `tool.completed` / `tool.failed`.
4. **Sandbox ([`src/sandbox/`](../../src/sandbox/mod.rs)):** Re-execs `norn __sandbox-init` into user/mount/PID/network namespaces with `pivot_root`, bind-mounted `/work` + `ro_dirs` + `ro_mounts`, `no_new_privs`, zeroed capabilities, Landlock (ABI V5 best-effort), `RLIMIT_FSIZE`, seccomp BPF deny-list, cgroup limits (`memory.max`, `pids.max`, `cpu.max`), watchdog (timeout + 50 ms `disk_usage`), and optional HTTP/CONNECT proxy (`127.0.0.1:3128` via `SCM_RIGHTS`).
5. **Recovery, Trace, and Apply ([`src/recovery.rs`](../../src/recovery.rs), [`src/checkpoint.rs`](../../src/checkpoint.rs), [`src/trace/`](../../src/trace/mod.rs)):** Reconciles cut-off calls (`fs.write`/`fs.edit`/`fs.delete` via hash/mode, `exec` via `renameat2(RENAME_EXCHANGE)` rollback, `ext.call` via idempotency key replay), produces `result.patch` via `diff -ruN --no-dereference`, and applies changes to the target repo via `norn apply`.

### Threat Model & Component Risk Ranking
- **Exposure:** Local CLI and stdio MCP server operating on untrusted repositories with untrusted/prompt-injected agents; outbound HTTP/TLS to configured LLM/external endpoints; optional HTTP proxy from sandbox to allowlisted hosts.
- **Attackers & Misusers:** Malicious repo content (`conftest.py`, symlinks, special files), prompt-injected LLM / hostile MCP client, misbehaving external HTTP/LLM server, concurrent/interrupted operator commands, operator policy misconfiguration.
- **High-Risk Assets:** Host filesystem outside `work/`, `deny`-listed repo secrets (`.env`, keys), runtime secrets (`[secrets]`, `NORN_LLM_API_KEY`), irreversible `ext.call` side effects, original target repo (`norn apply`), and durable `log.db` integrity.
- **Component Risk Ranking:**
  - *Security-critical:* `src/sandbox/{ns,proxy,beneath,landlock,seccomp,cgroup}.rs`, `src/tools/fs.rs`, `src/policy.rs`, `src/secrets.rs`, `src/gateway.rs`, `src/approval.rs`, `src/checkpoint.rs`, `src/mcp.rs`.
  - *Durability/concurrency-critical:* `src/log.rs`, `src/recovery.rs`, `src/runtime.rs`, `src/queue.rs`, `src/tools/ext.rs`.
  - *Performance-sensitive:* `src/checkpoint.rs` (`cp -a`, `scan`, `same`, `revert_outside`), `src/sandbox/mod.rs` (`disk_usage`), `src/tools/fs.rs` (`search`, `current_bytes`).

---

## 3. Coverage Table

| Domain | Applicability | Status | Notes |
|---|---|---|---|
| **Correctness** | In scope | Audited | Traced state transitions, recovery, patch/apply, CLI, secrets, HTTP client |
| **Security** | In scope | Audited | Reviewed namespaces, Landlock, seccomp, `openat2`, proxy SSRF, secrets, MCP, terminal escaping |
| **AI/LLM** | In scope | Audited | Reviewed `src/agent/llm.rs`, `src/mcp.rs`, tool parsing, budgets, API key handling |
| **Performance** | In scope | Audited | Identified unstreamed full-file reads in `same`/`current_bytes`/`inspect_write` |
| **Data and DB** | In scope | Audited | Reviewed SQLite WAL transactions, lock ordering, `queue.db`, blob store |
| **Concurrency and distributed** | In scope | Audited | Local threads, `flock` vs SQLite, signals, `Proxy::finish`, `queue` workers (distributed N/A) |
| **Systems languages (Rust)** | In scope | Audited | Reviewed all `unsafe` blocks (`ns.rs`, `mod.rs`, `seccomp.rs`, `landlock.rs`, `interrupt.rs`, `queue.rs`, `mcp.rs`, `checkpoint.rs`), integer overflows, slice panics |
| **ML pipelines** | N/A | N/A | No model training or ML inference pipeline in repository |
| **Dependencies and supply chain** | In scope | Partial | Reviewed `Cargo.toml`/`Cargo.lock` and invoked system binaries (`cp`, `diff`, `systemd-run`); `cargo-audit` not installed |
| **Build/CI/infra** | In scope | Audited | Reviewed `.github/workflows/ci.yml`, `Makefile`, `flake.nix`, `packaging/release.sh`, `packaging/apparmor/norn` |
| **Reliability and observability** | In scope | Audited | Reviewed timeouts, proxy shutdown, trace/OTLP/search, terminal sanitization |
| **Testing** | In scope | Partial | Ran `cargo clippy` and `cargo test` (274 tests); full `make eval` (200-kill stress/bench) & `fhs`/Debian VM jobs not run |
| **Maintainability** | In scope | Audited | Checked doc-vs-code alignment and duplicated/coupled lock/limit logic |
| **Frontend/UX/a11y** | N/A | N/A | CLI and stdio MCP server only; no web or GUI frontend |

---

## 4. Findings

### [F-001] One-sided symlinks in `scratch` folders crash `patch_text` and abort run completion
**High | Confirmed | Correctness / Reliability**  
**Location:** [`src/checkpoint.rs:505-531`](../../src/checkpoint.rs#L505-L531) -> [`src/runtime.rs:481`](../../src/runtime.rs#L481) / [`src/trace/diff.rs:53`](../../src/trace/diff.rs#L53)  
**Problem / Evidence / Trigger conditions:**  
`checkpoint::patch_text` runs `diff -ruN --no-dereference <base> <work>` across the entire directory trees *before* filtering out `scratch` paths. When a symlink exists on only one side, GNU `diff --no-dereference` prints `<path>: No such file or directory` to stderr and exits with code `2`. `patch_text` collects one-sided symlinks into `notes` while skipping `if scratch(rel) { continue; }` ([`src/checkpoint.rs:508,516`](../../src/checkpoint.rs#L508)), then accepts exit code `2` only when `stderr.lines().count() == notes.len()` ([`src/checkpoint.rs:526-528`](../../src/checkpoint.rs#L526-L528)). Whenever an `exec` command creates (or removes) a symlink inside a `scratch` path (e.g., `.pytest_cache/**`, `target/**`, `node_modules/.bin`), `stderr.lines().count()` exceeds `notes.len()`, `only_symlink_complaints` is `false`, and `patch_text` bails with `diff failed: ... No such file or directory`.  
Verified by [`audit/2026-12-01/evidence/repro.sh`](../../audit/2026-12-01/evidence/repro.sh) (Repro 1) in [`audit/2026-12-01/evidence/repro-output.txt`](../../audit/2026-12-01/evidence/repro-output.txt).  
**Impact:**  
`norn run` (at `finish_parts`), `norn finish`, and `norn trace --diff` fail at the final step even though all tool calls succeeded, leaving no `result.patch` and no `execution.finished` event.  
**Root cause:**  
`diff` inspects `scratch` entries while `notes` filters them out, breaking the `stderr.lines().count() == notes.len()` invariant.  
**Fix:**  
Count one-sided symlinks in `scratch` paths separately for `stderr` validation (without adding them to `notes`), or strip/ignore `scratch` paths when running `diff` (e.g. comparing filtered copies or checking whether each stderr complaint refers to a known one-sided symlink in `a`/`b`).  
**Verify:**  
Add an integration test where an `exec` step creates a dangling symlink inside a `scratch` directory (e.g. `.pytest_cache/link -> nowhere`) and assert `norn run` completes, writes `result.patch` without mentioning `.pytest_cache/link`, and records `execution.finished`.  
**Related:** F-009

---

### [F-002] `EventLog::open` executes and caches `next_seq` before acquiring `lock_execution`
**High | Confirmed | Concurrency / Data Integrity**  
**Location:** [`src/runtime.rs:228-229`](../../src/runtime.rs#L228-L229), [`src/runtime.rs:288-289`](../../src/runtime.rs#L288-L289), [`src/runtime.rs:379-380`](../../src/runtime.rs#L379-L380), [`src/runtime.rs:400-401`](../../src/runtime.rs#L400-L401), [`src/runtime.rs:715-716`](../../src/runtime.rs#L715-L716) -> [`src/log.rs:300-349`](../../src/log.rs#L300-L349)  
**Problem / Evidence / Trigger conditions:**  
All five post-creation entry points (`recover`, `resume`, `reopen`, `finish_execution`, `apply`) call `EventLog::open(&dir.log())` **before** calling `lock_execution(&dir)`. `EventLog::open_inner` ([`src/log.rs:301-332`](../../src/log.rs#L301-L332)) opens SQLite without `busy_timeout`, runs write pragmas/DDL, and caches `next_seq = MAX(seq) + 1`. Meanwhile, `lock_execution` intentionally waits up to `LOCK_WAIT` (3 seconds) for a concurrent holder to release `lock` ([`src/runtime.rs:54-67`](../../src/runtime.rs#L54-L67)). If another process appends an event while holding `lock` during that window and then releases `lock`, the waiting process proceeds with a stale `next_seq` and fails on `INSERT INTO events` with `UNIQUE constraint failed: events.seq`.  
Verified by [`repro4c-output.txt`](../../audit/2026-12-01/evidence/repro4c-output.txt): `norn apply` modified `src/stats.py` in the target repository and then aborted with `Error: appending to the event log / UNIQUE constraint failed: events.seq`, leaving `result.applied` unrecorded.  
**Impact:**  
Spurious `UNIQUE constraint failed` or `SQLITE_BUSY` failures under concurrent invocations (`norn apply`, `norn finish`, `norn recover`, `norn mcp`), and in `norn apply`, changes are written to the user's repository before the failed log append.  
**Root cause:**  
Lock acquisition (`lock_execution`) occurs after opening `EventLog` and caching `next_seq`.  
**Fix:**  
Acquire `let _lock = lock_execution(&dir)?;` *before* calling `EventLog::open(&dir.log())?` in `recover`, `resume`, `reopen`, `finish_execution`, and `apply`, and set `conn.busy_timeout(Duration::from_secs(5))` in `EventLog::open_inner`.  
**Verify:**  
Concurrency test holding `dir.lock()` while appending an event and releasing within 500 ms while a second thread invokes `runtime::apply` / `runtime::recover`; assert it completes without `UNIQUE constraint failed` or `SQLITE_BUSY`.

---

### [F-003] `norn apply` sets directory permissions before writing child entries, failing on `0o555`/`0o500` directories
**Medium | Confirmed | Correctness / Data Integrity**  
**Location:** [`src/checkpoint.rs:804-848`](../../src/checkpoint.rs#L804-L848)  
**Problem / Evidence / Trigger conditions:**  
In `checkpoint::apply_changes`, `ops` are ordered lexicographically by path (`"src/ro"` before `"src/ro/f.py"`). In the apply loop ([`src/checkpoint.rs:806-812`](../../src/checkpoint.rs#L806-L812)), `Op::Dir` creates the directory and immediately calls `set_permissions(..., *mode)`. If the agent created a new directory with read-only permissions (e.g. `0o555` or `0o500`) containing files, the subsequent `Op::File` fails `openat(..., O_CREAT)` with `EACCES: Permission denied`.  
Verified by [`audit/2026-12-01/evidence/repro.sh`](../../audit/2026-12-01/evidence/repro.sh) (Repro 2) in [`audit/2026-12-01/evidence/repro-output.txt`](../../audit/2026-12-01/evidence/repro-output.txt): `norn apply` created `src/ro` with mode `0555`, failed on `src/ro/f.py` (`EACCES`), and left the partial `0555` directory in the target repository.  
**Impact:**  
`norn apply` aborts mid-apply and leaves the target repository partially modified whenever a run introduces a non-writable directory with contents (and re-running `norn apply` continues to fail unless the user manually `chmod`s the directory).  
**Root cause:**  
`Op::Dir` applies final directory permissions before child additions/deletions complete (unlike `workspace::copy_dir`, which explicitly sets directory modes last at [`src/workspace.rs:324-327`](../../src/workspace.rs#L324-L327)).  
**Fix:**  
Create new directories with `0o755` during the file/link/delete pass, and apply `Op::Dir` `set_permissions` in a final pass (deepest-first for new/changed directories).  
**Verify:**  
Add a test in `tests/apply.rs` where a run creates `src/ro/f.py` and sets `src/ro` to `0o555`, then run `norn apply` and assert `src/ro/f.py` is applied and `src/ro` has mode `0o555`.

---

### [F-004] `Secrets::expand` loops infinitely or double-expands when a secret value contains `{secret:...}`
**Medium | Confirmed | Correctness / Reliability (DoS)**  
**Location:** [`src/secrets.rs:80-89`](../../src/secrets.rs#L80-L89) -> [`src/tools/ext.rs:63`](../../src/tools/ext.rs#L63)  
**Problem / Evidence / Trigger conditions:**  
`Secrets::expand` uses `while let Some(at) = out.find("{secret:")` and calls `out.replace_range(at..=end, &value)` in place without advancing a scan cursor past the inserted `value`. If a secret's value from an environment variable or file happens to contain `{secret:NAME}` (e.g. a token containing `{secret:TOK}`), `expand` enters an infinite loop; if it contains `{secret:OTHER}` or unclosed `{secret:`, it expands another secret or fails with `unknown secret` / `unclosed {secret:`.  
Verified by [`audit/2026-12-01/evidence/repro2.sh`](../../audit/2026-12-01/evidence/repro2.sh) (Repro 5) in [`audit/2026-12-01/evidence/repro2-output.txt`](../../audit/2026-12-01/evidence/repro2-output.txt): `TOK='12345678{secret:TOK}'` caused `norn run` to hang at 100% CPU (`timeout 3s` exited `124`).  
**Impact:**  
Runtime CPU hang (requiring `kill`) or incorrect header expansion / spurious error whenever a configured secret contains `{secret:`.  
**Root cause:**  
Multi-pass search from index `0` after `replace_range` instead of single-pass scanning with a forward offset.  
**Fix:**  
Advance a `cursor` past each replaced range (`cursor = at + value.len()`, searching `out[cursor..]`) or build the output string in one pass over `template`.  
**Verify:**  
Unit test in `src/secrets.rs` expanding `Bearer {secret:A}` where `A` has value `12345678{secret:A}` and `B` has value `12345678{secret:NOPE}`, asserting exact single-pass output.

---

### [F-005] `ext::send` silently discards responses >10 MiB or with non-UTF-8 bytes
**Medium | Confirmed | Correctness / Reliability**  
**Location:** [`src/tools/ext.rs:107-114`](../../src/tools/ext.rs#L107-L114)  
**Problem / Evidence / Trigger conditions:**  
`ext::send` reads the HTTP response with `resp.body_mut().read_to_string().unwrap_or_default()`, relying on `ureq` v3's default `10 MiB` body limit and strict UTF-8 decoding, and discarding any error via `.unwrap_or_default()` before truncating to `max_body` (`limits.max_output_kb * 1024`). If an external service returns HTTP 200 with a body >10 MiB or containing non-UTF-8 bytes, `ext::send` returns `Answer::Applied { status: 200, body: "" }` with no error or truncation note.  
Verified by [`audit/2026-12-01/evidence/repro2.sh`](../../audit/2026-12-01/evidence/repro2.sh) (Repro 6) in [`audit/2026-12-01/evidence/repro2-output.txt`](../../audit/2026-12-01/evidence/repro2-output.txt): both `b"prefix-\xff\xfe-suffix"` and `b"A" * 11MB` returned `status: 200`, `body: ""`.  
**Impact:**  
Silent data loss in external tool outputs stored in `blobs/` and shown to the agent/user.  
**Root cause:**  
Using unbounded-for-policy `read_to_string().unwrap_or_default()` instead of reading raw bytes capped at `max_body` with lossy UTF-8 conversion.  
**Fix:**  
Read from `resp.body_mut().as_reader().take(max_body as u64)` into a `Vec<u8>` and convert with `String::from_utf8_lossy(&bytes)` (also avoiding buffering up to 10 MiB when `max_body` is 64 KiB).  
**Verify:**  
Integration test in `tests/external.rs` returning a 12 MiB body and a non-UTF-8 body, asserting the truncated prefix is preserved rather than `""`.

---

### [F-006] `Proxy::finish` blocks on in-flight `to_socket_addrs` / `connect_timeout` after command exit
**Medium | Likely | Performance / Reliability**  
**Location:** [`src/sandbox/proxy.rs:130-143`](../../src/sandbox/proxy.rs#L130-L143), [`src/sandbox/proxy.rs:207-209`](../../src/sandbox/proxy.rs#L207-L209), [`src/sandbox/proxy.rs:267-301`](../../src/sandbox/proxy.rs#L267-L301)  
**Problem / Evidence / Trigger conditions:**  
In `handle()`, `server` is only registered in `s.active` *after* `to_socket_addrs()` and `TcpStream::connect_timeout(a, CONNECT_TIMEOUT)` (`10s` per resolved IP) succeed ([`src/sandbox/proxy.rs:286-301`](../../src/sandbox/proxy.rs#L286-L301)). When the sandboxed command exits or is killed at `call_timeout_s`, `Proxy::finish` shuts down `s.active` sockets and then calls `self.thread.join()`, which in `serve` joins every worker thread (`for w in workers { let _ = w.join(); }`). Any worker still resolving DNS or waiting in `connect_timeout` (e.g., against a blackholed allowed host with multiple DNS A/AAAA records) stalls `Proxy::finish` for `10s * N_addrs` after the command is already dead.  
**Impact:**  
`exec` calls that timed out or exited while connecting to an unreachable allowed host hang the runtime for 10+ seconds per address on shutdown.  
**Root cause:**  
`Proxy::finish` unconditionally joins connection worker threads that have no cancellation check between `usable` address attempts and cannot interrupt blocking `connect_timeout`/`getaddrinfo`.  
**Fix:**  
Check `s.stop.load(Ordering::SeqCst)` inside the `usable.iter()` loop before each `connect_timeout`, and consider using shorter connect timeouts or non-blocking/poll-based connect that wakes on `s.stop`.  
**Verify:**  
Unit test in `src/sandbox/proxy.rs` connecting to an unroutable/blackholed `TEST-NET` address (or checking `s.stop` between multiple addresses) and asserting `Proxy::finish()` returns promptly.

---

### [F-007] `norn queue add --task="- ..."` succeeds, then `norn queue run` fails in `clap`
**Low | Confirmed | Correctness**  
**Location:** [`src/main.rs:44`](../../src/main.rs#L44), [`src/queue.rs:575`](../../src/queue.rs#L575)  
**Fix:** Add `#[arg(long, allow_hyphen_values = true)]` to `Cmd::Run::task` (and `QueueCmd::Add::task`), or pass `--task={}` in `queue::start_args`. Verified in [`repro-output.txt`](../../audit/2026-12-01/evidence/repro-output.txt) (Repro 3).

---

### [F-008] Truncation occurs before `secrets.redact()` on external responses, risking partial secret prefix leakage
**Low | Likely | Security**  
**Location:** [`src/tools/ext.rs:108-114`](../../src/tools/ext.rs#L108-L114) vs [`src/gateway.rs:243`](../../src/gateway.rs#L243); [`src/recovery.rs:264`](../../src/recovery.rs#L264)  
**Fix:** Redact secrets on the full response buffer before truncating to `max_body` / 200 chars (at least scanning `max_body + max_secret_len` bytes).

---

### [F-009] `checkpoint::patch_text` does not filter `scratch` or rewrite host paths on GNU `diff` `File ... is a ...` lines
**Low | Likely | Correctness / Maintainability**  
**Location:** [`src/checkpoint.rs:550-574`](../../src/checkpoint.rs#L550-L574)  
**Fix:** Recognize `File <base_s><rel> is a ... while file <work_s><rel> is a ...` lines in `patch_text` so `scratch` entries are dropped and host checkpoint/workspace paths are rewritten to `a/` and `b/`.

---

### [F-010] Full-file `Vec<u8>` reads in `same`, `current_bytes`, and `inspect_write` amplify memory usage
**Low | Likely | Performance**  
**Location:** [`src/checkpoint.rs:296`](../../src/checkpoint.rs#L296), [`src/tools/fs.rs:298`](../../src/tools/fs.rs#L298), [`src/recovery.rs:303`](../../src/recovery.rs#L303)  
**Fix:** Compare files with buffered chunked reads in `checkpoint::same`, stream into `Sha256::update` in `current_hash` / `inspect_write`, and read size via `fstat` for `fs.delete`.

---

### [F-011] Unchecked integer multiplications on resource limits can overflow/panic
**Low | Likely | Correctness**  
**Location:** [`src/sandbox/cgroup.rs:176`](../../src/sandbox/cgroup.rs#L176), [`src/sandbox/cgroup.rs:183`](../../src/sandbox/cgroup.rs#L183), [`src/queue.rs:658`](../../src/queue.rs#L658), [`src/gateway.rs:617`](../../src/gateway.rs#L617), [`src/gateway.rs:764`](../../src/gateway.rs#L764)  
**Fix:** Use `.saturating_mul(...)` consistently (matching `Limits::workspace_bytes` at [`src/policy.rs:310`](../../src/policy.rs#L310)) and validate upper bounds in `Policy::validate`.

---

### [F-012] `trace::render_events` slices `&ev.ts[11..23]` without bounds or UTF-8 boundary checks
**Low | Likely | Correctness**  
**Location:** [`src/trace/mod.rs:265`](../../src/trace/mod.rs#L265)  
**Fix:** Use `ev.ts.get(11..23).unwrap_or(ev.ts.as_str())` (or `is_ascii()` check) instead of unchecked byte slicing.

---

### [F-013] Documentation and MCP instruction mismatches
**Info | Confirmed | Maintainability**  
**Location:** [`src/mcp.rs:60-61`](../../src/mcp.rs#L60-L61), [`README.md:213`](../../README.md#L213) vs [`src/runtime.rs:540`](../../src/runtime.rs#L540)  
**Fix:** Make `mcp::INSTRUCTIONS` conditional on `policy.network.allow.is_empty()` instead of unconditionally stating `"there is no network"`, and document `$XDG_DATA_HOME/norn` in `README.md:213`.

---

## 5. Remediation Roadmap

| Horizon | IDs | Effort | Dependencies | Risk of Fix |
|---|---|---|---|---|
| **Immediate** | F-001, F-002 | S | None | Low: F-001 only adjusts `scratch` accounting around `diff`; F-002 reorders `lock_execution` before `EventLog::open` (verify `apply`/`recover` tests pass). |
| **Short term** | F-003, F-004, F-005 | S | None | Low: F-003 separates dir mode application into a final pass (ensure `apply_changes` dry-run output is unchanged); F-004/F-005 are localized to `secrets.rs` and `ext.rs`. |
| **Medium term** | F-006, F-007, F-008, F-009, F-011, F-012 | S–M | None | Low: F-006 may require testing multi-A-record cancellation; F-008–F-012 are localized fixes. |
| **Long term** | F-010, F-013 | M | Benchmark on large repos for F-010 | Low: F-010 trades simple `fs::read` calls for buffered streaming loops. |

---

## 6. What Not to Change

- **`openat2(RESOLVE_BENEATH | RESOLVE_NO_MAGICLINKS)` + handle-based I/O ([`src/sandbox/beneath.rs`](../../src/sandbox/beneath.rs), [`src/tools/fs.rs`](../../src/tools/fs.rs)):** Check and use share the same kernel-resolved file descriptor, including bounded `EAGAIN` retry (`B-015`). Verified by `toctou_symlink_swap_during_writes_and_reads_never_escapes`.
- **Namespace + Landlock + seccomp + cgroup layering ([`src/sandbox/ns.rs`](../../src/sandbox/ns.rs), [`src/sandbox/seccomp.rs`](../../src/sandbox/seccomp.rs), [`src/sandbox/landlock.rs`](../../src/sandbox/landlock.rs)):** Bubblewrap-style double `pivot_root`, `ro_dirs` symlink checks, `AUDIT_ARCH` + `x32` + `clone3` `ENOSYS` + `clone` flag checks in seccomp, and `cgroup.kill` cleanup are sound. Verified by 37/37 tests in `tests/security/main.rs`.
- **Intent-before-effect + `renameat2(RENAME_EXCHANGE)` rollback + idempotency keys ([`src/gateway.rs`](../../src/gateway.rs), [`src/recovery.rs`](../../src/recovery.rs), [`src/checkpoint.rs`](../../src/checkpoint.rs)):** Crash recovery semantics are clean and idempotent across `P8` re-interruption.
- **`proxy.rs` socket handoff & DNS-pinning ([`src/sandbox/proxy.rs`](../../src/sandbox/proxy.rs)):** Passing the listening socket via `SCM_RIGHTS` keeps the sandbox network namespace empty while avoiding DNS-rebinding TOCTOU by connecting directly to the checked `SocketAddr`.
- **`terminal::for_terminal` sanitization ([`src/terminal.rs`](../../src/terminal.rs)):** Consistently applied across CLI outputs, approvals, traces, and errors.

---

## 7. Limitations

- **Suites / Environments not run:** Only `cargo clippy --all-targets -- -D warnings` and `cargo test` (`nix` preset, 274 tests) were executed locally. The full 200-kill `make eval-recovery` / `make eval-queue`, `NORN_SECURITY_FRONT=mcp`, `NORN_RECOVERY_NETWORK=1`, `fhs` preset (Ubuntu), `fhs-apparmor`, and `ci/debian-vm.sh` suites were not run.
- **Unavailable tools:** `cargo-audit` and `cargo-deny` were not installed in the offline Nix dev shell, so automated CVE / license scanning of `Cargo.lock` crates was not performed.
- **Files not read in full:** Historical documentation (`docs/milestones/*`, `docs/results/*`, `docs/bugs.md`, `AgentOS_Project_Spec.md`), `experiments/*`, `bench/*`, `benches/*`, and most integration test files beyond targeted inspections (`tests/common/mod.rs`, `tests/network.rs`, `tests/hardening.rs`, `tests/security/main.rs`) were not read in full.

---

## 8. Verdict

**Is it sound?**  
The core sandboxing and crash-recovery design is **sound** for its stated threat model (rootless Linux process confinement and `kill -9` durability with no power-loss claim). No sandbox escape or policy bypass was found across `beneath`, `ns`, `landlock`, `seccomp`, `proxy`, `fs`, or `gateway`.

**What is most dangerous?**  
**F-002** (`EventLog::open` before `lock_execution`) combined with **F-003** (`norn apply` `0o555` directory ordering): `norn apply` is the only command that mutates the user's real repository, and both bugs can leave the target repository partially modified without a `result.applied` record.

**What is most likely to break in real use?**  
**F-001** (one-sided symlinks inside `scratch` folders crashing `write_patch`): real build/test caches (`node_modules/.bin`, `.venv`, `target/`, `.pytest_cache`) routinely create symlinks inside `scratch` directories, which immediately aborts `norn run`, `norn finish`, and `norn trace --diff`.

**Single most important next step:**  
Fix **F-001** (`checkpoint::patch_text` `scratch` symlink handling) and **F-002** (`lock_execution` before `EventLog::open` in `src/runtime.rs`), and add regression tests for both in `tests/`.
