//! Pause and unpause (v5, M29; D-185): `norn pause` stops a run at its next
//! safe point, between two calls; `norn unpause` takes the pause back, and
//! whatever goes on with the execution records it. A paused queue job gives
//! its slot to another; through MCP every call is answered "paused".
//!
//! Needs a delegated cgroup: systemd-run --user --scope -p Delegate=yes cargo test --test pause

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::mcp_client::McpClient;
use common::*;
use serde_json::{json, Value};

fn demo() -> PathBuf {
    repo_root().join("examples/demo-repo")
}

fn fix_script() -> PathBuf {
    repo_root().join("examples/scripts/fix-demo.toml")
}

fn policy_with_python() -> String {
    let base = std::fs::read_to_string(preset_policy()).unwrap().replace("  [\"pytest\"],\n", "  [\"pytest\"],\n  [\"python3\", \"-c\"],\n");
    assert!(base.contains("[\"python3\", \"-c\"]"), "the preset's exec list changed; update this test");
    base
}

/// A command that takes `seconds`, then two quick calls.
fn slow_script(t: &TestEnv, seconds: f64) -> PathBuf {
    t.write_script(
        "slow.toml",
        &format!(
            "task = \"slow\"\n[[step]]\ntool = \"exec\"\nargv = [\"python3\", \"-c\", \"import time; time.sleep({seconds})\"]\n\
             [[step]]\ntool = \"fs.read\"\npath = \"src/stats.py\"\n[[step]]\ntool = \"fs.list\"\npath = \".\"\n"
        ),
    )
}

fn of_type<'a>(events: &'a [Value], ty: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["type"] == ty).collect()
}

fn only_execution(t: &TestEnv) -> Option<String> {
    let dir = std::fs::read_dir(t.state.join("executions")).ok()?;
    let ids: Vec<String> = dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(ids.len() <= 1, "{ids:?}");
    ids.into_iter().next()
}

/// Wait until some execution's log shows its first call under way.
fn wait_for_intent(t: &TestEnv, pick: impl Fn(&TestEnv) -> Option<String>) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(id) = pick(t) {
            if norn::log::read_events(&t.exec_dir(&id).join("log.db")).is_ok_and(|evs| evs.iter().any(|e| e.body.type_name() == "tool.intent")) {
                return id;
            }
        }
        assert!(Instant::now() < deadline, "the run did not start its first call");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn pause_stops_a_run_between_calls_and_unpause_lets_it_go_on() {
    let t = TestEnv::new("pause-hand").with_policy_text(&policy_with_python());
    let script = slow_script(&t, 1.5);
    let run = t.cmd(&["run", "--repo", demo().to_str().unwrap(), "--policy", t.policy.to_str().unwrap(), "--script", script.to_str().unwrap()]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let id = wait_for_intent(&t, only_execution);
    assert!(t.norn(&["pause", &id]).contains("will pause before its next call"));
    assert!(t.norn(&["pause", &id]).contains("already paused or pausing"));
    let out = run.wait_with_output().unwrap();
    assert!(out.status.success(), "a pause is a normal end of the process");
    let printed = String::from_utf8_lossy(&out.stdout);
    assert!(printed.contains(&format!("{id}  PAUSED after 1 call(s)")), "{printed}");

    let events = t.events(&id);
    assert_eq!(of_type(&events, "tool.completed").len(), 1, "the call under way finished; no other was made");
    assert_eq!(events.last().unwrap()["type"], "execution.paused");
    assert_eq!(events.last().unwrap()["after_calls"], 1);
    assert!(t.norn(&["status", &id]).contains("paused (`norn unpause` lets it go on)"));

    // Resumed while still paused: nothing changes.
    let before = events.len();
    assert!(t.norn(&["run", "--resume", &id]).contains("PAUSED (still)"));
    assert_eq!(t.events(&id).len(), before, "a resume of a paused execution writes nothing");

    assert!(t.norn(&["unpause", &id]).contains(&format!("norn run --resume {id}")));
    let out = t.output(&["unpause", &id]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("is not paused"));
    t.norn(&["run", "--resume", &id]);

    let events = t.events(&id);
    assert_eq!(of_type(&events, "tool.completed").len(), 3);
    assert_eq!(events.last().unwrap()["status"], "completed");
    let seq = |e: &Value| e["seq"].as_u64().unwrap();
    let unpaused = of_type(&events, "execution.unpaused");
    assert_eq!(unpaused.len(), 1);
    assert_eq!(unpaused[0]["by"], "norn run --resume");
    let resumed = of_type(&events, "execution.resumed");
    assert!(seq(of_type(&events, "execution.paused")[0]) < seq(unpaused[0]) && seq(unpaused[0]) < seq(resumed[0]));
    assert!(of_type(&events, "tool.reconciled").is_empty(), "nothing was half done at the pause");

    let trace = t.norn(&["trace", &id]);
    let lines: Vec<&str> = trace.lines().collect();
    let at = lines.iter().position(|l| l.contains("-- paused (`norn pause`) after 1 call(s)")).unwrap_or_else(|| panic!("{trace}"));
    assert!(lines[at + 1].contains("-- unpaused, continued by `norn run --resume`"), "{trace}");
    assert!(lines[at - 1].starts_with("#1") && lines[at + 3].starts_with("#2"), "{trace}");
    let out = t.output(&["pause", &id]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("has finished"));
}

/// P3: a pause asked for an execution that was killed takes effect at the
/// first safe point after recovery, and the run then ends as it would have.
#[test]
fn a_pause_holds_through_a_crash() {
    let t = TestEnv::new("pause-crash");
    let out = t
        .cmd(&["run", "--quiet", "--repo", demo().to_str().unwrap(), "--policy", t.policy.to_str().unwrap(), "--script", fix_script().to_str().unwrap()])
        .env("NORN_CRASH_AT", "P4")
        .env("NORN_CRASH_CALL", "6")
        .output()
        .unwrap();
    assert!(!out.status.success(), "killed at P4 of call 6");
    let id = only_execution(&t).unwrap();
    assert!(t.norn(&["pause", &id]).contains("will stay paused"));
    let said = t.norn(&["run", "--resume", &id]);
    assert!(said.contains(&format!("{id}  PAUSED after 6 call(s)")), "{said}");
    let events = t.events(&id);
    assert_eq!(of_type(&events, "recovery.completed").len(), 1, "recovery ran first");
    assert_eq!(events.last().unwrap()["type"], "execution.paused");
    assert!(of_type(&events, "tool.requested").iter().all(|e| e["call_id"].as_u64().unwrap() <= 6));

    t.norn(&["unpause", &id]);
    t.norn(&["run", "--resume", &id]);
    let events = t.events(&id);
    assert_eq!(events.last().unwrap()["status"], "completed");
    // The same result as a run that was never stopped.
    let reference = TestEnv::new("pause-crash-ref");
    let ref_id = reference.run_script(fix_script().to_str().unwrap());
    let strip = |p: PathBuf| std::fs::read_to_string(p).unwrap().lines().filter(|l| !l.starts_with("--- ") && !l.starts_with("+++ ")).collect::<Vec<_>>().join("\n");
    assert_eq!(strip(t.exec_dir(&id).join("result.patch")), strip(reference.exec_dir(&ref_id).join("result.patch")));
}

fn queue_events(t: &TestEnv) -> Vec<(u64, String)> {
    let c = rusqlite::Connection::open(t.state.join("queue/queue.db")).unwrap();
    let mut s = c.prepare("select job, kind from events where kind != 'added' order by seq").unwrap();
    s.query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?))).unwrap().map(|r| r.unwrap()).collect()
}

fn add(t: &TestEnv, script: &Path, priority: u32) {
    t.norn(&["queue", "add", "--repo", demo().to_str().unwrap(), "--policy", t.policy.to_str().unwrap(), "--script", script.to_str().unwrap(), "--priority", &priority.to_string(), "-q"]);
}

/// P2: a paused job gives its slot back; the runner resumes it once unpaused.
#[test]
fn a_paused_queue_job_gives_its_slot_to_the_next() {
    let t = TestEnv::new("pause-queue").with_policy_text(&policy_with_python());
    add(&t, &slow_script(&t, 1.5), 50);
    add(&t, &fix_script(), 10);
    let runner = t.cmd(&["queue", "run", "--max", "1"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let id = wait_for_intent(&t, |t| norn::queue::Queue::open(&t.state).ok()?.job(1).ok()?.state.execution().map(str::to_string));
    t.norn(&["pause", &id]);
    let out = runner.wait_with_output().unwrap();
    assert!(out.status.success());
    let printed = String::from_utf8_lossy(&out.stdout);
    assert!(printed.contains(&format!("job 1 paused (execution {id})")), "{printed}");
    assert_eq!(
        queue_events(&t),
        vec![(1, "started".into()), (1, "paused".into()), (2, "started".into()), (2, "ended".into())],
        "with --max 1, job 2 ran while job 1 was paused; a runner left with only a paused job ends"
    );
    let status = t.norn(&["queue", "status"]);
    assert!(status.lines().any(|l| l.starts_with("1 ") && l.contains("paused")), "{status}");
    assert!(t.norn(&["unpause", &id]).contains("the queue runner resumes it"));
    t.norn(&["queue", "run"]);
    let ev = queue_events(&t);
    assert_eq!(&ev[4..], &[(1, "resumed".into()), (1, "ended".into())]);
    let js = norn::queue::Queue::open(&t.state).unwrap().jobs().unwrap();
    assert!(js.iter().all(|j| j.state.word() == "completed"), "{js:?}");
}

/// Through MCP the execution is paused between two requests: every call is
/// answered "paused" and nothing is done, until `norn unpause`.
#[test]
fn a_paused_mcp_execution_answers_paused_and_goes_on_after_unpause() {
    let t = TestEnv::new("pause-mcp");
    let mut c = McpClient::start(&t, &demo());
    let (err, _) = c.call("fs_list", json!({"path": "."}));
    assert!(!err);
    let id = only_execution(&t).unwrap();
    assert!(t.norn(&["pause", &id]).contains("will pause before its next call"));
    let write = json!({"path": "src/note.txt", "content": "x\n"});
    for _ in 0..2 {
        let (err, text) = c.call("fs_write", write.clone());
        assert!(err && text.starts_with(&format!("PAUSED: execution {id} is paused")), "{text}");
    }
    assert!(!t.exec_dir(&id).join("work/src/note.txt").exists(), "nothing was done while paused");
    assert!(t.norn(&["status", &id]).contains("paused"));
    assert!(t.norn(&["unpause", &id]).contains("its client's next call goes on"));
    let (err, text) = c.call("fs_write", write);
    assert!(!err, "{text}");
    c.close();
    let events = t.events(&id);
    assert_eq!(of_type(&events, "execution.paused").len(), 1, "one pause, however many calls it refused");
    assert_eq!(of_type(&events, "execution.unpaused")[0]["by"], "norn mcp");
    assert_eq!(of_type(&events, "tool.requested").len(), 2, "the refused calls never reached the gateway");
}
