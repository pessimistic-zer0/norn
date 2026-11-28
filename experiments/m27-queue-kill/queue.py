#!/usr/bin/env python3
"""E1 of docs/v5-scope.md: a queue in SQLite, a start record before each run,
the runner killed with SIGKILL at each step. Is a job ever lost, or started
twice (two executions for one job)?

The model:
- queue.db: jobs(id, state) and starts(job, execution). The runner picks
  the execution id itself and writes it in the start record *before* it
  starts the child (intent before effect).
- A child is a stand-in for `norn run`: it writes executions/<id>/created
  (with its job), waits a little, then makes its effect: effects/<id>, made
  with a rename, so it is there or not. Started again on an execution that
  exists ("resume"), it only finishes what is missing, as norn does.
- The child gets SIGKILL when the runner dies (PR_SET_PDEATHSIG), so a
  killed runner cannot leave a child that is still about to start.

    queue.py run STATE [--crash POINT --at N]    POINT in R1..R5
    queue.py child STATE EXEC JOB
"""
import ctypes, os, random, signal, sqlite3, subprocess, sys, time

def db(state):
    c = sqlite3.connect(os.path.join(state, "queue.db"), isolation_level=None)
    c.execute("pragma journal_mode=wal"); c.execute("pragma synchronous=full")
    c.execute("create table if not exists jobs(id integer primary key, state text)")
    c.execute("create table if not exists starts(job integer, execution text)")
    return c

def crash(point, want, n, at):
    if point == want and n == at:
        os.kill(os.getpid(), signal.SIGKILL)

def pdeathsig():
    libc = ctypes.CDLL(None, use_errno=True)
    libc.prctl(1, signal.SIGKILL)  # PR_SET_PDEATHSIG
    # The runner may have died before prctl: then our parent is already
    # someone else, and nothing will send the signal.
    if os.getppid() != PARENT:
        os._exit(1)

def spawn(state, ex, job):
    global PARENT
    PARENT = os.getpid()
    return subprocess.Popen([sys.executable, __file__, "child", state, ex, str(job)], preexec_fn=pdeathsig)

def execution_state(state, ex):
    d = os.path.join(state, "executions", ex)
    if os.path.exists(os.path.join(state, "effects", ex)): return "finished"
    if os.path.exists(d): return "interrupted"
    return "none"

def run(state, want=None, at=0):
    c = db(state)
    # Reconcile: every job recorded as started but not done is settled from
    # the record of its execution, never by guessing.
    for job, ex in c.execute("select s.job, s.execution from starts s join jobs j on j.id=s.job where j.state='started'").fetchall():
        st = execution_state(state, ex)
        if st == "finished":
            c.execute("update jobs set state='done' where id=?", (job,))
        else:  # interrupted: resume; none: never started, start it now under the recorded id
            p = spawn(state, ex, job); p.wait()
            if p.returncode == 0: c.execute("update jobs set state='done' where id=?", (job,))
    n = 0
    while True:
        row = c.execute("select id from jobs where state='queued' order by id limit 1").fetchone()
        if not row: break
        job = row[0]; n += 1
        ex = f"ex-{job}-{os.getpid()}-{n}"
        crash("R1", want, n, at)
        # The start record and the state change in one transaction.
        c.execute("begin immediate")
        c.execute("insert into starts values(?,?)", (job, ex))
        c.execute("update jobs set state='started' where id=?", (job,))
        c.execute("commit")
        crash("R2", want, n, at)
        p = spawn(state, ex, job)
        crash("R3", want, n, at)
        time.sleep(random.random() * 0.02)
        crash("R4", want, n, at)
        p.wait()
        crash("R5", want, n, at)
        if p.returncode == 0:
            c.execute("update jobs set state='done' where id=?", (job,))

def child(state, ex, job):
    d = os.path.join(state, "executions", ex)
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, "created"), "w") as f:
        f.write(job); f.flush(); os.fsync(f.fileno())
    time.sleep(random.random() * 0.02)
    eff = os.path.join(state, "effects", ex)
    if not os.path.exists(eff):
        tmp = eff + ".tmp"
        with open(tmp, "w") as f:
            f.write(job); f.flush(); os.fsync(f.fileno())
        os.rename(tmp, eff)

if __name__ == "__main__":
    if sys.argv[1] == "child":
        child(sys.argv[2], sys.argv[3], sys.argv[4])
    else:
        state = sys.argv[2]
        want = sys.argv[sys.argv.index("--crash") + 1] if "--crash" in sys.argv else None
        at = int(sys.argv[sys.argv.index("--at") + 1]) if "--at" in sys.argv else 0
        run(state, want, at)
