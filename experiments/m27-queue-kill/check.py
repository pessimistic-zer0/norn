#!/usr/bin/env python3
"""Runs E1: for each crash point, RUNS times: a fresh state with JOBS jobs,
the runner killed at that point during a random job, then started again
without a crash. Counts lost jobs (not done, or no effect) and jobs with
more than one execution or effect.
    check.py [RUNS] [JOBS]"""
import os, random, sqlite3, subprocess, sys, tempfile, collections
here = os.path.dirname(os.path.abspath(__file__))
RUNS = int(sys.argv[1]) if len(sys.argv) > 1 else 100
JOBS = int(sys.argv[2]) if len(sys.argv) > 2 else 5
q = os.path.join(here, "queue.py")
for point in ["R1", "R2", "R3", "R4", "R5"]:
    lost = twice = killed = 0
    for _ in range(RUNS):
        state = tempfile.mkdtemp()
        os.makedirs(os.path.join(state, "effects"))
        c = sqlite3.connect(os.path.join(state, "queue.db")); c.execute("create table jobs(id integer primary key, state text)")
        c.executemany("insert into jobs(state) values('queued')", [()] * JOBS); c.commit(); c.close()
        r = subprocess.run([sys.executable, q, "run", state, "--crash", point, "--at", str(random.randint(1, JOBS))])
        killed += r.returncode == -9
        subprocess.run([sys.executable, q, "run", state], check=True)
        c = sqlite3.connect(os.path.join(state, "queue.db"))
        done = {j for (j,) in c.execute("select id from jobs where state='done'")}
        execs = collections.Counter(open(os.path.join(state, "executions", e, "created")).read() for e in os.listdir(os.path.join(state, "executions")))
        effects = collections.Counter(open(os.path.join(state, "effects", e)).read() for e in os.listdir(os.path.join(state, "effects")) if not e.endswith(".tmp"))
        for j in range(1, JOBS + 1):
            if j not in done or effects[str(j)] == 0: lost += 1
            if execs[str(j)] > 1 or effects[str(j)] > 1: twice += 1
    print(f"{point}: {RUNS} runs, {killed} killed, {lost} jobs lost, {twice} jobs started twice")
