# Changelog

What changed for someone who uses Norn, newest first. The reasons are in `docs/decision-log.md` (the `D-` numbers); the bugs in `docs/bugs.md` (the `B-` numbers).

## 1.4.4 (2026-12-04)

Tagged `v1.4.4` on the commit CI run 47371492712 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-213). A bug-fix release: three bugs found by a close reading of the code (D-207). Nothing new is added; every execution folder of 1.x reads as before.

### Fixed

- **B-027**: a service that echoed a secret several times, or a connection that broke in the middle of one, could still leave the secret's first part in `ext.call`'s result and the log. Such a part is now dropped before redacting (D-208).
- **B-028**: a file that became a folder (or the other way round) put a line with host paths into `result.patch`, and the change was missing from the patch's notes. It is now a `# norn:` note with the run's own paths, and the run's "NOT in the patch" line counts it as a kind change (D-209).
- **B-029**: a refusal could read "…no rule can allow it.. Nothing was done." (D-210).

### Added

- A security test that a command inherits no file descriptor of the runtime (D-211).

## 1.4.3 (2026-12-03)

Tagged `v1.4.3` on the commit CI run 47132243932 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-206). A bug-fix release: the one audit finding 1.4.2 left as known is fixed (D-204). Nothing new is added; every execution folder of 1.x reads as before.

### Fixed

- **B-026**: a secret whose value contains `{secret:` made the header expansion of `ext.call` loop forever, pull in another secret, or fail with `unknown secret`. Each placeholder in a header is now replaced once, and a value is sent as it is (D-204).

## 1.4.2 (2026-12-02)

Tagged `v1.4.2` on the commit CI run 46823516634 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-203). A bug-fix release after an outside audit of the code (`audit/2026-12-01/`; D-194). Nothing new is added; every execution folder of 1.x reads as before.

### Fixed

- **B-019**: a run whose command left a symlink in a scratch folder (`node_modules/.bin`, a virtualenv, a test cache) ended with `diff failed` and without its patch; `norn finish` and `norn trace --diff` failed the same way (D-195).
- **B-020**: `norn apply` stopped halfway, with `EACCES`, on a folder the run left read-only (a new `0555` folder with files in it, or an existing one the run unlocked, changed and locked again). Folder modes are now set last (D-196).
- **B-021**: `norn apply`, `recover`, `finish`, `run --resume` and `norn mcp` reopening an execution read the event log before taking its lock; with a second norn process on the same execution, `apply` could change the repository and then fail with `UNIQUE constraint failed: events.seq`, leaving no `result.applied` (D-197).
- **B-022**: an `ext.call` answer over 10 MiB, or one that is not UTF-8, was recorded as an empty body. Now the first `limits.max_output_kb` of it are kept, with invalid bytes shown as `U+FFFD` (D-198).
- **B-023**: a service's answer was cut to size before secrets were removed from it, so a secret across the cut could leave its first part in the log (D-198).
- **B-024**: a queued LLM task that began with `-` could never start; `--task` now accepts such text (D-199).
- **B-025**: `norn mcp` told the model "there is no network" even when the policy's `[network] allow` named hosts; it now names them (D-200).

### Changed

- Files are compared and hashed in pieces of 64 KiB instead of being read into memory whole (checkpoint comparisons, `norn apply`, the hashes in intents, recovery); `fs.delete` reads only the file's size (D-201).

### Known, not fixed

- B-026: a secret whose value contains `{secret:` makes header expansion loop. Only the policy's author sets secret values (D-194). Fixed in 1.4.3.

## 1.4.1 (2026-11-29)

Tagged `v1.4.1` on the commit CI run 46261869582 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-192). The project was closed here (D-193), and reopened once for 1.4.2 (D-194).

### Fixed

- A model server that says the conversation no longer fits its context with HTTP 400 (llama.cpp: `exceed_context_size_error`; OpenAI: `context_length_exceeded`) now ends the run at once as `stopped`, with its patch, as HTTP 413 already did. Before, norn told the model and sent the ever larger conversation three more times (D-190).

## 1.4.0 (2026-11-29; the plan "v5": `docs/v5-scope.md`)

Tagged `v1.4` on the commit CI run 46209205667 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-188). Scale on one machine, without a daemon. Everything new is optional: `norn run` alone behaves as before, and every execution folder of 1.x reads as before (`docs/compatibility.md`).

### Added

- **A queue of runs** (M27, D-183): `norn queue add` (a repository, a policy, a script or a task, a priority from 1 to 100), `norn queue run --max K` (starts jobs by priority, then age, each as `norn run`), `norn queue status`, `norn queue cancel <job>`. The runner records each run's execution id before starting it, and after `kill -9` settles every job from its run's record: starts what never began, resumes what was cut off, never runs a job twice. Its runs die with it. `norn run` gains `--execution-id` and `--job` (used by the runner).
- **Admission control and fair share** (M28, D-182, D-184): `--memory-mb M`: a job starts only if its policy's `limits.memory_mb` fits in what is left of M; all jobs together are held to M by a cgroup. Each job runs in its own cgroup with `cpu.weight` = 10 × priority. `make bench` measures the share (section 4).
- **Pause and unpause** (M29, D-185): `norn pause <id>` stops a run before its next call; its process ends, and a queue job gives its slot to another. `norn unpause <id>` takes the pause back; `norn run --resume`, the queue runner, or `norn mcp` at the next call goes on. Through MCP, calls while paused are answered "PAUSED" and do nothing.
- **Events and fields**: `execution.paused`, `execution.unpaused`, `job` on `execution.created`, the status `cancelled` (`docs/event-schema.md`).
- `make eval-queue`: the runner killed at each of its steps.

### Changed

- `norn run` started inside a cgroup that another program made (such as a queue job's) stays there, instead of moving itself into a new systemd scope; systemd is asked about delegation only for its own units (D-182).
- `ci/debian-vm.sh` takes `VM_COMMAND` to run one command in the VM instead of the tests.

## 1.3.1 (2026-11-29)

Tagged `v1.3.1` on the commit CI run 46176266575 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-180).

### Fixed

- **B-017**: paths and words the agent chose were printed raw by `norn run`, `norn approve`, `norn apply`, `norn recover`, `norn check`, `norn mcp` and in error messages, so control characters in them could act on the terminal (clear a line, rewrite it). They are now shown as `\u{..}` everywhere, as the views of 1.3.0 already did (D-178).

## 1.3.0 (2026-11-28; the plan "v4": `docs/v4-scope.md`)

Tagged `v1.3` on the commit CI run 46170043592 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-177). TraceWeaver: new ways to read the record a run leaves. Nothing new changes what a run does; the log gains one event and two optional fields, and every execution folder of 1.x reads as before (`docs/compatibility.md`).

### Added

- **`norn trace` views** (M23, D-172): each call's time and the agent's time before it; filters `--denied`, `--failed` (also commands that exited with an error), `--uncertain`, `--tool`, `--path`; `--call N` for everything recorded about one call, including its full output (`--full`); `--security` for denials, undone changes, network connections, approvals and calls cut off by a stop.
- **Causes and the graph** (M24, D-173): each `tool.requested` names what asked for the call (`cause`): the LLM agent's assistant message, the scripted agent's step, or the MCP client's request id. `norn trace <id> --graph` shows these links with approvals, stops and resumes; `--graph=dot` writes them for Graphviz.
- **`norn trace <id> --diff N`**: the files call N changed, as a patch between the checkpoints around it; `--diff` alone for the whole run.
- **Token counts** (M25, D-174): each model reply's `usage` (prompt and answer tokens, and the model the server says answered) is stored with its message.
- **`norn replay <id>`**: the run's agent again, on the same task, with every call answered from the recording; nothing is run or written. It stops at the first call that differs and names it. `--script` for a scripted run, `--model` and `--base-url` for an LLM run. MCP runs cannot be replayed.
- **`norn diff <a> <b>`**: two runs lined up call by call (same, other result, other arguments, only in one), with time, tokens, endings and whether the patches make the same changes.
- **`norn trace <id> --otel`**: the run as OpenTelemetry spans (OTLP JSON) on standard output, for a collector you send it to; norn sends nothing (M26, D-175).
- **`norn search`**: calls across all executions, by `--tool`, `--path`, `--outcome` (done, denied, failed, waiting, uncertain, settled) and `--since`.
- **`execution.resumed`**, a new event written when `norn run --resume` or a new `norn mcp` session goes on with a stopped execution (D-170). Before, a resume left no trace and a pause looked like a slow agent.
- **`docs/event-schema.md`**: what every event in the log means, and the version that added it.

### Changed

- Text views print control characters from the log (a command's output, a model's words) as `\u{..}`, so they cannot act on the terminal (D-175).
- `norn trace`, `norn status` and `norn approve` open the log read-only, so they never change it and can read a running execution (D-170, D-172). A running call shows as RUNNING, not UNCERTAIN.

## 1.2.0 (2026-11-26; the plan "v3": `docs/v3-scope.md`)

Tagged `v1.2` on the commit CI run 45920326159 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-167). Everything new is off unless a policy turns it on; policy files and execution folders of 1.1 work unchanged (`docs/compatibility.md`).

### Added

- **`[network] allow`**: hosts that commands may reach, through a proxy in the runtime; nothing else is reachable, and every connection is logged as `exec.network` and shown by `norn trace` (M19, D-153 to D-155, D-160). Without the section, commands have no network, as before. `norn check` says which hosts a policy opens.
- **`[approvals] require`**, **`norn approve`**, **`norn deny`**: chosen calls (`exec:npm publish`, `fs.delete`, `fs.write:ci/**`, `ext.call:github`) wait for a person's yes instead of running. The agent is told "waiting for approval" with the command to run; the same call asked again runs once approved. A yes is used once and expires (60 minutes by default); a no is final for that call. `norn approve <execution>` lists what waits, with a diff for writes (M20, D-159, D-161).
- **`[secrets]`** and **`ext.call` to `https://` services**: a service may be `https://host[:port][/path]`, with `ca_file` for a private CA and `headers` that use secrets (`Authorization = "Bearer {secret:TOKEN}"`). Secrets come from the runtime's environment or a file; they never enter the sandbox, the log, the workspace or the patch, and any value that comes back is shown as `[secret:NAME]`. Remote services wait for approval unless `approval = false`. `norn check` reads the secrets and names a missing one (M21, D-157, D-162).

### Changed

- An `[[external.service]]` URL may now start with `https://` (D-162). Plain `http://` is still allowed only for `127.0.0.1` by number, as before.

### Fixed

- B-016: resuming a run that was stopped during its setup (before its first checkpoint) failed with a bare "No such file or directory"; it now says that setup was not finished and to start a new run.

## 1.1.0 (2026-11-26; the plan "v2": `docs/v2-scope.md`)

Tagged `v1.1` on the commit CI run 45728656310 passed on Ubuntu 24.04, Ubuntu with AppArmor, and Debian 12 (D-158). Policy files and execution folders of 1.0 work unchanged.

### Added

- **`norn mcp`**: norn as an MCP server over standard input and output, so that an agent such as Claude Code runs its file and command calls through norn's policy, sandbox and log (D-139 to D-143). Both MCP revisions are served (2026-07-28 and 2025-11-25). Tool names on the wire: `fs_read`, `fs_list`, `fs_write`, `fs_edit`, `exec`, `ext_call`.
- **`norn finish <id>`**: ends an execution nobody is driving (one made by `norn mcp`) and writes its patch (D-141).
- **`fs.delete`** (delete one file) and **`fs.search`** (find lines containing a piece of text in the files the policy lets the agent read) (D-147).
- **`replace_all`** for `fs.edit`: replace every occurrence (D-147).
- **A test baseline** (D-145): a command's result before the agent's first file change is remembered, and later runs say what is new and what is fixed. The LLM agent may finish in a project that was already red when fewer tests fail than before and none newly fail.

### Fixed

- B-015: a file call on a path through `..` could fail at random with "Try again" while something else on the machine renamed files; `openat2` is now retried as its manual says.

### Changed

- `norn status` shows an unfinished MCP execution as `open` (or `serving` while a server uses it), not `interrupted`.
- A refused call tells the agent what the policy does allow: the command prefixes, the write or read globs, the services (D-146). The event log records the rule as before.
- An LLM run whose conversation grows larger than the model's server accepts (HTTP 413) ends at once as `stopped`, with its patch (D-148).

## 1.0.0 (2026-11-25)

Tag `v1.0`, on the commit that CI run 45489487156 passed on Ubuntu 24.04, Ubuntu with AppArmor's restriction on, and Debian 12 (D-136).

### Renamed

- **The project is now called norn** (D-133). The program is `norn`, the settings are `NORN_LLM_BASE_URL`, `NORN_LLM_MODEL`, `NORN_LLM_API_KEY`, `NORN_STATE_DIR` and so on; the old `AGENTOS_…` names are still read when the new one is not set (D-134).
- The default state folder is `~/.local/share/norn`. Executions made before are in `~/.local/share/agentos`: move that folder (`mv ~/.local/share/agentos ~/.local/share/norn`, if the new one does not exist yet) or pass `--state-dir`.
- The AppArmor profile is `packaging/apparmor/norn`, for `/usr/local/bin/norn`. Remove an installed old one with `sudo apparmor_parser -R /etc/apparmor.d/agentos && sudo rm /etc/apparmor.d/agentos`.
- Unchanged on purpose: the idempotency key of `ext.call` keeps the form `agentos-<execution id>-c<call id>`, so that a call left uncertain before the rename is not applied twice (D-134).

### Added

- **`fs.edit`**: replace one piece of text in an existing file, instead of sending the whole file. The text must occur exactly once (D-120).
- **Binary files and the executable bit** through the file tools: `encoding = "base64"` on `fs.read` and `fs.write`, `executable = true/false` on `fs.write`, and `fs.list` shows which files are executable (D-123).
- **`filesystem.ro_dirs`**: a folder of the repository (`node_modules`) that is not copied; commands see the original read-only at its place (D-122).
- **`limits.workspace_mb`**: a command that makes the workspace larger than this is stopped and undone. A measured limit, not a hard cap (D-117).
- **A seccomp filter** for sandboxed commands: new namespaces, mounts, `bpf`, `ptrace`, `io_uring` and similar system calls are refused (D-116).
- **`norn apply`**: copy a finished run's result into the repository, including what a patch cannot carry; refuses if the repository changed since (D-108).
- **`norn check`** (what a run would do, without running) and **`norn rm`** (delete executions) (D-103, D-104).
- **Policy lists** `skip`, `scratch`, `deny_except` (D-099, D-100), **`exec.helpers`** for programs that commands start themselves (D-112), **`[sandbox.env]`** and extra read-only mounts for packages outside the repository (D-091, D-092).
- **`fs.read` with a line range** (`start_line`, `max_lines`) for files larger than the output limit (D-102).
- **An AppArmor profile** for Ubuntu, so user namespaces need not be allowed for the whole system (D-093).
- **The bonus tool `ext.call`**, off by default: a call to a local service with an idempotency key, and its recovery rule (D-073 to D-081).
- **A compatibility promise** for policy files and execution folders (`docs/compatibility.md`, D-126).

### Changed

- `norn run` and `check` start themselves in a delegated cgroup scope; the `systemd-run` prefix is no longer needed (D-105).
- `fs.write` makes missing folders (D-084).
- Paths listed as `scratch` are no longer stored in checkpoints; after a rollback a cache is empty (D-118).
- The patch lists what it cannot carry: binary files, modes, empty files and folders, symlinks (D-090, D-095).
- A run whose model stops while its last command still fails ends as `stopped`, not `completed` (D-107). A reply the model's server cannot use is told to the model, then ends the run as `stopped` with its patch (D-111). A rate-limited server is given the time it asks for (D-124).
- Stopping a run (Ctrl-C) prints how to go on (D-106). First messages name the fix first (D-089).

### Fixed

- B-009 to B-014: files a command leaves that the runtime cannot record no longer stop the run; a workspace with locked folders can be recovered; a relative `--state-dir` works; empty new files are reported; the startup check works when the code is used from another program; a false note about an inactive virtualenv on Ubuntu.
- A write that only changes a file's mode is classified correctly after a kill (found while building D-123, before any release had the feature).

### Compatibility

- Policy files and execution folders written by 0.1 work unchanged (`tests/compat.rs`).

### Tested on

- NixOS 26.05 (kernel 7.1), Ubuntu 24.04 in CI (kernel 7.0), and Debian 12 (kernel 6.1) in a virtual machine, also in CI (`docs/results/debian-12.md`).

## 0.1 (2026-11-12)

The first tagged version: the gateway, the policy, the sandbox (namespaces, cgroups, Landlock, `openat2`), the event log, checkpoints and recovery; four tools (`fs.read`, `fs.list`, `fs.write`, `exec`); a scripted agent and an LLM agent; the fault-injection, security and benchmark suites.
