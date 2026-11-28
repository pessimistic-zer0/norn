# E2: one child cgroup per job, and `norn run` inside it (v5, M28)

**Question.** Can the runner make a child cgroup per job inside its delegated scope, and does `norn run` work from inside such a child, with its per-call cgroups one level deeper?

**How.** `run.sh <norn> <repo> <policy> <script>`, inside `systemd-run --user --scope -p Delegate=yes`. It moves itself into `runner/`, enables `memory pids cpu` for the scope's children, makes `jobs/` with `memory.max` and `jobs/job-1` with `cpu.weight`, and starts the demo run in `job-1`: once with norn's self-start allowed, once with `NORN_IN_SCOPE=1`.

**Result, before the change** (2026-11-29, this machine):
- `jobs/memory.max` and `job-1/cpu.weight` are written; `job-1` offers `cpu memory pids`.
- With `NORN_IN_SCOPE=1`, `norn run` refused: `systemd reports Delegate=no for job-1`. `CgroupRoot::init` asks `systemctl show <name> -p Delegate` with the folder's name, and `systemctl` answers `no` (exit 0) for any name it does not know: `systemctl --user show job-1 -p Delegate --value` printed `no`.
- With the self-start allowed, the run completed, but no `norn-runtime` group appeared in `job-1`: norn had moved itself into a new scope of its own, out of the job's group, so the job's `cpu.weight` and memory budget would not have applied to it.

**The change** (D-182): systemd is asked only when the folder's name is a unit name (`.scope`, `.service`, `.slice`); for other groups the probe that makes a throwaway child group decides, as before. Unit test `only_unit_names_are_asked_of_systemd`.

**Result, after the change** (`after-fix.txt`): both runs completed inside `job-1`, which now holds `norn-runtime`; the per-call cgroups were made one level deeper.

**Also seen.** The delegated scope's own `memory.max` and `cpu.weight` could be written here too (the first try wrote an out-of-range weight, 1000000000, which the kernel refuses). The runner still puts its jobs under an intermediate `jobs/` group: limits on a group the runner made do not depend on what systemd hands over.
