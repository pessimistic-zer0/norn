# Run inside the dev shell: `nix develop -c make <target>` (or with the tools
# from the README installed). Sandbox tests need a delegated cgroup, so every
# test target goes through systemd-run.

SCOPE := systemd-run --user --scope -p Delegate=yes -q
RUNS  ?= 200
QUEUE_RUNS ?= 40

.PHONY: demo test lint eval eval-recovery eval-queue eval-security bench

demo:            ## fix the demo repo in the sandbox, then crash, recover and resume
	./demo.sh

test:            ## everything, with 3 kills per recovery cell; the security cases a second time through `norn mcp`; the main kill cells again with [network] on
	$(SCOPE) cargo test
	NORN_SECURITY_FRONT=mcp $(SCOPE) cargo test --test security
	NORN_RECOVERY_NETWORK=1 $(SCOPE) cargo test --test recovery recovery_holds_at_every_crash_point

lint:
	cargo clippy --all-targets

eval-recovery:   ## suite 1: fault injection, RUNS kills per crash point and tool, then the external-call cells
	# One test at a time: the two big tests each start 8 workers, and running
	# them together would load the machine twice and blur the recovery times.
	NORN_RECOVERY_RUNS=$(RUNS) $(SCOPE) cargo test --test recovery -- --nocapture --test-threads=1
	NORN_RECOVERY_NETWORK=1 NORN_RECOVERY_RUNS=$(RUNS) $(SCOPE) cargo test --test recovery recovery_holds_at_every_crash_point -- --nocapture

eval-queue:      ## the queue runner killed at each of its steps (Q1 to Q5) during each of three jobs, QUEUE_RUNS times per cell (v5, D-187)
	NORN_QUEUE_KILL_RUNS=$(QUEUE_RUNS) $(SCOPE) cargo test --test queue the_runner_killed -- --nocapture

eval-security:   ## suite 2: adversarial cases (0 escapes) and benign cases (0 false denials)
	$(SCOPE) cargo test --test security --test benign -- --nocapture
	NORN_SECURITY_FRONT=mcp $(SCOPE) cargo test --test security -- --nocapture

bench:           ## suite 3: the three overhead numbers, raw data in docs/results/bench-<preset>/
	bench/run.sh

eval: eval-recovery eval-queue eval-security bench   ## the three suites of the v1 design and the queue cells, one command
