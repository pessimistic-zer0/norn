//! The queue (v5, M27 and M28; D-182): `norn queue add`, `run`, `status`,
//! `cancel`. A runner starts at most K jobs at once, by priority, within a
//! memory budget, and after `kill -9` settles every job from the record:
//! no job lost, none run twice.
//!
//! Needs a delegated cgroup: systemd-run --user --scope -p Delegate=yes cargo test --test queue

mod common;

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use norn::queue::{JobState, Queue};
use serde_json::Value;

fn demo() -> PathBuf {
    repo_root().join("examples/demo-repo")
}

fn fix_script() -> PathBuf {
    repo_root().join("examples/scripts/fix-demo.toml")
}

/// The preset, with `python3 -c` allowed (for commands that take a while).
fn policy_with_python(memory_mb: Option<u64>) -> String {
    let mut base = std::fs::read_to_string(preset_policy()).unwrap().replace("  [\"pytest\"],\n", "  [\"pytest\"],\n  [\"python3\", \"-c\"],\n");
    assert!(base.contains("[\"python3\", \"-c\"]"), "the preset's exec list changed; update this test");
    if let Some(mb) = memory_mb {
        base = base.replace("memory_mb      = 512", &format!("memory_mb      = {mb}"));
        assert!(base.contains(&format!("memory_mb      = {mb}")), "the preset's memory limit changed; update this test");
    }
    base
}

/// A script that sleeps in a command, then reads a file.
fn slow_script(t: &TestEnv, name: &str, seconds: f64) -> PathBuf {
    t.write_script(
        name,
        &format!(
            "task = \"slow\"\n[[step]]\ntool = \"exec\"\nargv = [\"python3\", \"-c\", \"import time; time.sleep({seconds})\"]\n\
             [[step]]\ntool = \"fs.read\"\npath = \"src/stats.py\"\n[[step]]\ntool = \"fs.list\"\npath = \".\"\n"
        ),
    )
}

fn add(t: &TestEnv, script: &Path, policy: &Path, priority: u32) -> u64 {
    t.norn(&["queue", "add", "--repo", demo().to_str().unwrap(), "--policy", policy.to_str().unwrap(), "--script", script.to_str().unwrap(), "--priority", &priority.to_string(), "-q"])
        .trim()
        .parse()
        .unwrap()
}

fn jobs(t: &TestEnv) -> Vec<norn::queue::Job> {
    Queue::open(&t.state).unwrap().jobs().unwrap()
}

/// The executions whose `execution.created` names this job.
fn executions_of(t: &TestEnv, job: u64) -> Vec<(String, Vec<Value>)> {
    let Ok(dir) = std::fs::read_dir(t.state.join("executions")) else { return vec![] };
    let mut out = vec![];
    for e in dir.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let Ok(evs) = norn::log::read_events(&t.exec_dir(&id).join("log.db")) else { continue };
        let evs: Vec<Value> = evs.iter().map(|e| serde_json::to_value(e).unwrap()).collect();
        if evs.first().is_some_and(|c| c["job"] == job) {
            out.push((id, evs));
        }
    }
    out
}

fn ms(ts: &Value) -> i64 {
    norn::log::parse_ts_ms(ts.as_str().unwrap()).unwrap()
}

/// The most executions that were between `execution.created` and
/// `execution.finished` at the same moment.
fn most_at_once(t: &TestEnv) -> usize {
    let mut edges = vec![];
    for e in std::fs::read_dir(t.state.join("executions")).unwrap().flatten() {
        let evs = t.events(&e.file_name().to_string_lossy());
        let start = ms(&evs[0]["ts"]);
        let end = evs.iter().find(|e| e["type"] == "execution.finished").map(|e| ms(&e["ts"])).expect("finished");
        edges.push((start, 1i32));
        edges.push((end, -1i32));
    }
    // At the same millisecond, an end before a start.
    edges.sort();
    let (mut now, mut most) = (0i32, 0i32);
    for (_, d) in edges {
        now += d;
        most = most.max(now);
    }
    most as usize
}

fn count_kind(t: &TestEnv, kind: &str) -> usize {
    let c = rusqlite::Connection::open(t.state.join("queue/queue.db")).unwrap();
    c.query_row("select count(*) from events where kind = ?1", [kind], |r| r.get::<_, i64>(0)).unwrap() as usize
}

/// The order of `started` records in the queue.
fn start_order(t: &TestEnv) -> Vec<u64> {
    let c = rusqlite::Connection::open(t.state.join("queue/queue.db")).unwrap();
    let mut s = c.prepare("select job from events where kind = 'started' order by seq").unwrap();
    s.query_map([], |r| r.get::<_, i64>(0)).unwrap().map(|r| r.unwrap() as u64).collect()
}

#[test]
fn at_most_k_jobs_run_at_once_highest_priority_first() {
    let t = TestEnv::new("queue-k").with_policy_text(&policy_with_python(None));
    let script = slow_script(&t, "slow.toml", 0.8);
    for p in [10, 10, 90, 10, 50] {
        add(&t, &script, &t.policy, p);
    }
    let out = t.norn(&["queue", "run", "--max", "2"]);
    assert!(out.contains("job 3 started"), "{out}");
    for j in jobs(&t) {
        assert_eq!(j.state.word(), "completed", "job {}: {:?}", j.id, j.state);
        let execs = executions_of(&t, j.id);
        assert_eq!(execs.len(), 1, "job {}", j.id);
        assert_eq!(Some(execs[0].0.as_str()), j.state.execution());
    }
    assert_eq!(most_at_once(&t), 2, "two at a time, and they did overlap");
    let order = start_order(&t);
    assert_eq!(&order[..2], &[3, 5], "priority 90, then 50: {order:?}");
    assert_eq!(&order[2..], &[1, 2, 4], "then the rest by age: {order:?}");
    // Nothing is left to do: a second runner ends at once.
    let again = t.norn(&["queue", "run"]);
    assert!(!again.contains("started"), "{again}");
}

#[test]
fn the_memory_budget_holds_back_jobs_that_do_not_fit() {
    let t = TestEnv::new("queue-mem").with_policy_text(&policy_with_python(Some(400)));
    let big = t.root.join("big.toml");
    std::fs::write(&big, policy_with_python(Some(4000))).unwrap();
    let script = slow_script(&t, "slow.toml", 0.6);
    for _ in 0..3 {
        add(&t, &script, &t.policy, 10);
    }
    let too_big = add(&t, &script, &big, 99);
    let out = t.norn(&["queue", "run", "--max", "3", "--memory-mb", "1000"]);
    assert!(out.contains(&format!("job {too_big}: its policy allows 4000 MiB, more than --memory-mb 1000; it stays queued")), "{out}");
    assert_eq!(most_at_once(&t), 2, "400 + 400 fit in 1000, a third does not");
    let js = jobs(&t);
    assert!(js.iter().filter(|j| j.id != too_big).all(|j| j.state.word() == "completed"), "{js:?}");
    assert_eq!(js.iter().find(|j| j.id == too_big).unwrap().state, JobState::Queued);
    assert!(executions_of(&t, too_big).is_empty());
    let status = t.norn(&["queue", "status"]);
    assert!(status.lines().any(|l| l.starts_with(&format!("{too_big} ")) && l.contains("queued")), "{status}");
}

#[test]
fn a_job_that_cannot_start_fails_with_its_reason_and_the_others_go_on() {
    let t = TestEnv::new("queue-fail");
    let gone = t.root.join("gone-repo");
    std::fs::create_dir_all(&gone).unwrap();
    let first = t
        .norn(&["queue", "add", "--repo", gone.to_str().unwrap(), "--policy", t.policy.to_str().unwrap(), "--script", fix_script().to_str().unwrap(), "-q"])
        .trim()
        .parse::<u64>()
        .unwrap();
    let second = add(&t, &fix_script(), &t.policy, 10);
    std::fs::remove_dir_all(&gone).unwrap();
    t.norn(&["queue", "run"]);
    let js = jobs(&t);
    match &js[0].state {
        JobState::Failed { reason, .. } => assert!(reason.contains("the run could not start") && reason.contains("gone-repo"), "{reason}"),
        other => panic!("job {first}: {other:?}"),
    }
    assert_eq!(js[1].state.word(), "completed", "job {second}");
    let status = t.norn(&["queue", "status"]);
    assert!(status.contains("failed") && status.contains("the run could not start"), "{status}");
}

#[test]
fn cancel_drops_a_queued_job_and_stops_a_running_one_between_calls() {
    let t = TestEnv::new("queue-cancel").with_policy_text(&policy_with_python(None));
    let slow = slow_script(&t, "slow.toml", 2.0);
    let running = add(&t, &slow, &t.policy, 50);
    let queued = add(&t, &fix_script(), &t.policy, 10);
    assert!(t.norn(&["queue", "cancel", &queued.to_string()]).contains("cancelled; it had not started"));

    let mut runner = t.cmd(&["queue", "run", "-q"]).spawn().unwrap();
    // Wait until the run has made its folder and is in its first call.
    let deadline = Instant::now() + Duration::from_secs(30);
    let exec = loop {
        if let Some((id, evs)) = executions_of(&t, running).pop() {
            if evs.iter().any(|e| e["type"] == "tool.intent") {
                break id;
            }
        }
        assert!(Instant::now() < deadline, "the run did not start");
        std::thread::sleep(Duration::from_millis(20));
    };
    let said = t.norn(&["queue", "cancel", &running.to_string()]);
    assert!(said.contains("will stop before its next call"), "{said}");
    assert!(t.norn(&["queue", "status"]).contains("cancelling"));
    assert!(runner.wait().unwrap().success());

    let js = jobs(&t);
    assert_eq!(js[0].state, JobState::Ended { execution: exec.clone(), status: "cancelled".into() });
    assert_eq!(js[1].state, JobState::Cancelled { execution: None });
    assert!(executions_of(&t, queued).is_empty(), "a cancelled queued job never runs");
    let evs = t.events(&exec);
    let done: Vec<&Value> = evs.iter().filter(|e| e["type"] == "tool.completed").collect();
    assert_eq!(done.len(), 1, "the call under way finished; no call after it");
    let fin = evs.iter().find(|e| e["type"] == "execution.finished").unwrap();
    assert_eq!(fin["status"], "cancelled");
    // An ended job cannot be cancelled.
    let out = t.output(&["queue", "cancel", &running.to_string()]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("has already ended"));
}

#[test]
fn one_runner_per_queue() {
    let t = TestEnv::new("queue-lock");
    add(&t, &fix_script(), &t.policy, 10);
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(t.state.join("queue/lock")).unwrap();
    lock.lock().unwrap();
    assert!(t.norn(&["queue", "status"]).contains("runner: working"));
    let out = t.output(&["queue", "run"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("another `norn queue run` is working on this queue"));
    drop(lock);
    t.norn(&["queue", "run"]);
    assert_eq!(jobs(&t)[0].state.word(), "completed");
}

/// Is any process still running with this state folder on its command line?
fn processes_of(state: &Path) -> Vec<String> {
    let needle = state.to_string_lossy().into_owned();
    let mut found = vec![];
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        if let Ok(cmd) = std::fs::read(e.path().join("cmdline")) {
            let cmd = String::from_utf8_lossy(&cmd).replace('\0', " ");
            if cmd.contains(&needle) {
                found.push(cmd);
            }
        }
    }
    found
}

/// The runner killed at each of its steps (Q1 to Q5, `src/queue.rs`) during
/// each of three jobs, then started again. Every job ends completed, with
/// exactly one execution that made calls, and the same patch as a run by
/// hand. No process of a killed runner outlives it.
#[test]
fn the_runner_killed_at_any_step_loses_no_job_and_runs_none_twice() {
    let reference = {
        let t = TestEnv::new("queue-kill-ref");
        let id = t.run_script(fix_script().to_str().unwrap());
        std::fs::read_to_string(t.exec_dir(&id).join("result.patch")).unwrap()
    };
    let strip = |p: &str| p.lines().filter(|l| !l.starts_with("--- ") && !l.starts_with("+++ ")).collect::<Vec<_>>().join("\n");
    let runs: usize = std::env::var("NORN_QUEUE_KILL_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let mut report = vec![];
    for point in ["Q1", "Q2", "Q3", "Q4", "Q5"] {
        let (mut killed, mut cells, mut resumed) = (0, 0, 0);
        for job in 1..=3u64 {
            for run in 0..runs {
                cells += 1;
                let t = TestEnv::new(&format!("queue-kill-{point}-{job}-{run}"));
                for _ in 0..3 {
                    add(&t, &fix_script(), &t.policy, 10);
                }
                let mut cmd = t.cmd(&["queue", "run", "--max", "2", "-q"]);
                cmd.env("NORN_CRASH_AT", point).env("NORN_CRASH_CALL", job.to_string());
                if point == "Q5" {
                    // Up to 0.8 s after the job's start: inside its run (about 0.5 s).
                    cmd.env("NORN_CRASH_DELAY_US", "800000");
                }
                let st = cmd.status().unwrap();
                if st.signal() == Some(9) {
                    killed += 1;
                }
                // Children die with their runner (PR_SET_PDEATHSIG).
                let deadline = Instant::now() + Duration::from_secs(5);
                while !processes_of(&t.state).is_empty() {
                    assert!(Instant::now() < deadline, "{point} job {job}: left behind: {:?}", processes_of(&t.state));
                    std::thread::sleep(Duration::from_millis(10));
                }
                t.norn(&["queue", "run", "--max", "2", "-q"]);
                resumed += count_kind(&t, "resumed");
                for j in jobs(&t) {
                    assert_eq!(j.state.word(), "completed", "{point} job {job}: job {}: {:?}", j.id, j.state);
                    let made_calls: Vec<_> = executions_of(&t, j.id).into_iter().filter(|(_, evs)| evs.iter().any(|e| e["type"] == "tool.requested")).collect();
                    assert_eq!(made_calls.len(), 1, "{point} job {job}: job {} ran in {:?}", j.id, made_calls.iter().map(|e| &e.0).collect::<Vec<_>>());
                    let patch = std::fs::read_to_string(t.exec_dir(&made_calls[0].0).join("result.patch")).unwrap();
                    assert_eq!(strip(&patch), strip(&reference), "{point} job {job}: job {}", j.id);
                }
            }
        }
        report.push(format!("{point}: {cells} cells, {killed} killed, {resumed} runs resumed after the restart"));
        assert!(killed > 0, "{point} never fired");
    }
    eprintln!("{}", report.join("\n"));
}

/// The process ids whose command line holds this state folder and these words.
fn pids_of(state: &Path, words: &[&str]) -> Vec<u32> {
    let needle = state.to_string_lossy().into_owned();
    let mut found = vec![];
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
        if let Ok(cmd) = std::fs::read(e.path().join("cmdline")) {
            let args: Vec<String> = cmd.split(|b| *b == 0).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
            if args.iter().any(|a| a.contains(&needle)) && words.iter().all(|w| args.iter().any(|a| a == w)) {
                found.push(pid);
            }
        }
    }
    found
}

/// F2 and F3: each job's run is in `norn-queue-<pid>/job-<n>/` with
/// `cpu.weight` ten times its priority, and the jobs' group has the
/// budget as `memory.max`; afterwards the groups are gone.
#[test]
fn each_job_runs_in_its_own_cgroup_with_its_weight_under_the_budget() {
    let t = TestEnv::new("queue-cg").with_policy_text(&policy_with_python(Some(300)));
    let slow = slow_script(&t, "slow.toml", 2.0);
    add(&t, &slow, &t.policy, 30);
    add(&t, &slow, &t.policy, 7);
    let mut runner = t.cmd(&["queue", "run", "--max", "2", "--memory-mb", "700", "-q"]).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = std::collections::BTreeMap::new();
    while seen.len() < 2 {
        assert!(Instant::now() < deadline, "the runs did not both start: {seen:?}");
        for (job, prio) in [(1u64, 30u32), (2, 7)] {
            if seen.contains_key(&job) {
                continue;
            }
            let Some(pid) = pids_of(&t.state, &["--job", &job.to_string()]).first().copied() else { continue };
            let Ok(cg) = std::fs::read_to_string(format!("/proc/{pid}/cgroup")) else { continue };
            let path = PathBuf::from("/sys/fs/cgroup").join(cg.trim().trim_start_matches("0::/"));
            // `norn run` moves itself into a leaf of the job's group.
            let job_group = path.ancestors().find(|p| p.file_name().is_some_and(|n| n == format!("job-{job}").as_str())).map(Path::to_path_buf);
            let Some(job_group) = job_group else { continue };
            let weight = std::fs::read_to_string(job_group.join("cpu.weight")).unwrap();
            assert_eq!(weight.trim(), (prio * 10).to_string(), "job {job}");
            let jobs_group = job_group.parent().unwrap();
            assert!(jobs_group.file_name().unwrap().to_string_lossy().starts_with("norn-queue-"), "{}", jobs_group.display());
            assert_eq!(std::fs::read_to_string(jobs_group.join("memory.max")).unwrap().trim(), (700u64 * 1024 * 1024).to_string());
            seen.insert(job, jobs_group.to_path_buf());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(runner.wait().unwrap().success());
    for j in jobs(&t) {
        assert_eq!(j.state.word(), "completed", "job {}", j.id);
    }
    let group = seen.values().next().unwrap();
    assert!(!group.exists(), "the runner removes its groups when it ends: {}", group.display());
}
