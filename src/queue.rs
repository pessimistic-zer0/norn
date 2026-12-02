//! The queue (v5, M27; D-182): jobs waiting for a run, and the runner that
//! starts them at most K at a time and, after a crash, settles each job from
//! the record.
//!
//! The rules are the event log's (design rule 3, D-170):
//! - The queue is a SQLite file, `queue/queue.db` in the state folder, with
//!   one row per job (what to run) and an append-only list of events (what
//!   happened to it). A job's state is read from its events, never stored.
//! - Before the runner starts a run it records the execution id it chose
//!   (`started`, or `resumed` for a resume). The run then makes exactly that
//!   folder. After a crash the runner opens that folder and decides from
//!   what is in it, never by looking for a run that "looks like" the job.
//! - A run's child process dies with the runner (`PR_SET_PDEATHSIG`), so a
//!   runner that starts again never finds an old child still working.
//!
//! Each job runs as an ordinary `norn run` in a cgroup of its own below the
//! runner's (`norn-queue/job-<n>`), with `cpu.weight` from its priority and,
//! with `--memory-mb`, a `memory.max` on `norn-queue` for all jobs together.

use std::collections::BTreeMap;
use std::fs::File;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection};

use crate::log::EventBody;
use crate::policy::Policy;
use crate::workspace::ExecDir;

/// Priorities run from 1 to 100; `cpu.weight` is ten times the priority, so
/// the default 10 is the kernel's default weight, 100.
pub const DEFAULT_PRIORITY: u32 = 10;
/// A job whose run has been started this many times without ending is
/// marked failed instead of being started again.
const MAX_STARTS: usize = 10;
const TICK: Duration = Duration::from_millis(100);
/// The runner's group is `norn-queue-<pid>`: several runners (of different
/// state folders) may share one delegated cgroup, as the tests do.
const GROUP: &str = "norn-queue-";

/// What a job runs: the scripted agent with a script, or the LLM agent with a task.
#[derive(Debug, Clone)]
pub enum JobAgent {
    Scripted { script: PathBuf },
    Llm { task: String },
}

#[derive(Debug, Clone)]
pub struct NewJob {
    pub repo: PathBuf,
    pub policy: PathBuf,
    pub agent: JobAgent,
    pub priority: u32,
}

/// A job's state, read from its events.
#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Queued,
    /// A run was started or resumed under this execution id.
    Running { execution: String },
    /// Its run stopped at a safe point for `norn pause` and gave back its
    /// slot; the runner resumes it once `norn unpause` took the pause back.
    Paused { execution: String },
    /// The run ended; `status` is its `execution.finished` status.
    Ended { execution: String, status: String },
    /// The job could not be run; the reason says why.
    Failed { execution: Option<String>, reason: String },
    Cancelled { execution: Option<String> },
}

impl JobState {
    pub fn word(&self) -> &str {
        match self {
            JobState::Queued => "queued",
            JobState::Running { .. } => "running",
            JobState::Paused { .. } => "paused",
            JobState::Ended { status, .. } => status,
            JobState::Failed { .. } => "failed",
            JobState::Cancelled { .. } => "cancelled",
        }
    }
    pub fn execution(&self) -> Option<&str> {
        match self {
            JobState::Running { execution } | JobState::Paused { execution } | JobState::Ended { execution, .. } => Some(execution),
            JobState::Failed { execution, .. } | JobState::Cancelled { execution } => execution.as_deref(),
            JobState::Queued => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: u64,
    pub added: String,
    pub repo: String,
    pub agent: String,
    pub task: String,
    pub priority: u32,
    pub memory_mb: u64,
    pub state: JobState,
    pub cancel_asked: bool,
    /// How many times a run was started or resumed for it.
    pub starts: usize,
}

pub struct Queue {
    conn: Connection,
    dir: PathBuf,
    state_dir: PathBuf,
}

impl Queue {
    /// Open the queue of a state folder, making it if needed.
    pub fn open(state_dir: &Path) -> Result<Queue> {
        let dir = state_dir.join("queue");
        std::fs::create_dir_all(dir.join("jobs")).with_context(|| format!("creating {}", dir.display()))?;
        let conn = Connection::open(dir.join("queue.db"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        // `norn queue add` and `cancel` may write while a runner does.
        conn.busy_timeout(Duration::from_secs(10))?;
        conn.execute_batch(
            "create table if not exists jobs(
                id integer primary key,
                added text not null,
                repo text not null,
                agent text not null,
                task text not null,
                priority integer not null,
                memory_mb integer not null);
             create table if not exists events(
                seq integer primary key,
                job integer not null references jobs(id),
                ts text not null,
                kind text not null,
                execution text,
                detail text);",
        )?;
        Ok(Queue { conn, dir, state_dir: state_dir.to_path_buf() })
    }

    fn job_dir(&self, id: u64) -> PathBuf {
        self.dir.join("jobs").join(id.to_string())
    }

    fn record(&self, job: u64, kind: &str, execution: Option<&str>, detail: Option<&str>) -> Result<()> {
        self.conn.execute(
            "insert into events(job, ts, kind, execution, detail) values(?1, ?2, ?3, ?4, ?5)",
            params![job as i64, crate::log::now_rfc3339(), kind, execution, detail],
        )?;
        Ok(())
    }

    /// Add a job. Its policy and script are copied into the queue now, so a
    /// later change to those files does not change the job.
    pub fn add(&mut self, new: &NewJob) -> Result<u64> {
        let repo = std::fs::canonicalize(&new.repo).with_context(|| format!("--repo {}", new.repo.display()))?;
        if !repo.is_dir() {
            bail!("--repo {} is not a folder", new.repo.display());
        }
        if !(1..=100).contains(&new.priority) {
            bail!("--priority must be from 1 to 100");
        }
        let (policy, policy_text) = Policy::load(&new.policy)?;
        let (agent, task, script_text) = match &new.agent {
            JobAgent::Scripted { script } => {
                let s = crate::agent::scripted::Script::load(script)?;
                ("scripted", s.task.clone(), Some(toml::to_string(&s)?))
            }
            JobAgent::Llm { task } => ("llm", task.clone(), None),
        };
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "insert into jobs(added, repo, agent, task, priority, memory_mb) values(?1, ?2, ?3, ?4, ?5, ?6)",
            params![crate::log::now_rfc3339(), repo.display().to_string(), agent, task, new.priority, policy.limits.memory_mb as i64],
        )?;
        let id = tx.last_insert_rowid() as u64;
        // The files first, then the `added` event, in the same transaction:
        // a job is never queued without them. Left-over files of an add that
        // was cut off are overwritten by the next job with the same number.
        let jd = self.dir.join("jobs").join(id.to_string());
        std::fs::create_dir_all(&jd)?;
        write_synced(&jd.join("policy.toml"), policy_text.as_bytes())?;
        if let Some(text) = script_text {
            write_synced(&jd.join("script.toml"), text.as_bytes())?;
        }
        tx.execute(
            "insert into events(job, ts, kind) values(?1, ?2, 'added')",
            params![id as i64, crate::log::now_rfc3339()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Every job, oldest first, with its state read from its events.
    pub fn jobs(&self) -> Result<Vec<Job>> {
        let mut jobs: BTreeMap<u64, Job> = BTreeMap::new();
        let mut stmt = self.conn.prepare("select id, added, repo, agent, task, priority, memory_mb from jobs order by id")?;
        let rows = stmt.query_map([], |r| {
            Ok(Job {
                id: r.get::<_, i64>(0)? as u64,
                added: r.get(1)?,
                repo: r.get(2)?,
                agent: r.get(3)?,
                task: r.get(4)?,
                priority: r.get(5)?,
                memory_mb: r.get::<_, i64>(6)? as u64,
                state: JobState::Queued,
                cancel_asked: false,
                starts: 0,
            })
        })?;
        for j in rows {
            let j = j?;
            jobs.insert(j.id, j);
        }
        let mut stmt = self.conn.prepare("select job, kind, execution, detail from events order by seq")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?)))?;
        for row in rows {
            let (id, kind, execution, detail) = row?;
            let Some(j) = jobs.get_mut(&id) else { continue };
            match kind.as_str() {
                "added" => j.state = JobState::Queued,
                "started" | "resumed" => {
                    j.starts += 1;
                    j.state = JobState::Running { execution: execution.unwrap_or_default() };
                }
                "paused" => j.state = JobState::Paused { execution: execution.unwrap_or_default() },
                "ended" => j.state = JobState::Ended { execution: execution.unwrap_or_default(), status: detail.unwrap_or_default() },
                "failed" => j.state = JobState::Failed { execution, reason: detail.unwrap_or_default() },
                "cancel_asked" => j.cancel_asked = true,
                "cancelled" => j.state = JobState::Cancelled { execution },
                // A kind from a later version: leave the state as it is.
                _ => {}
            }
        }
        Ok(jobs.into_values().collect())
    }

    pub fn job(&self, id: u64) -> Result<Job> {
        self.jobs()?.into_iter().find(|j| j.id == id).with_context(|| format!("there is no job {id} in this queue"))
    }

    /// Cancel a job. A queued job is dropped at once. A running one is asked
    /// to stop at its next safe point (`control.rs`); the runner records how
    /// it ended.
    pub fn cancel(&mut self, id: u64) -> Result<String> {
        let job = self.job(id)?;
        match &job.state {
            JobState::Queued => {
                self.record(id, "cancelled", None, None)?;
                Ok(format!("job {id} cancelled; it had not started"))
            }
            JobState::Running { execution } | JobState::Paused { execution } => {
                if !job.cancel_asked {
                    self.record(id, "cancel_asked", Some(execution), None)?;
                }
                let dir = ExecDir::new(&self.state_dir, execution);
                // The run makes its folder itself and refuses one that exists;
                // if it is not there yet, the runner leaves the request once it is.
                if dir.root.is_dir() {
                    crate::control::ask(&dir, crate::control::Request::Cancel)?;
                }
                Ok(format!("job {id} will stop before its next call (execution {execution})"))
            }
            other => bail!("job {id} has already ended ({})", other.word()),
        }
    }

    /// Is a runner working on this queue now?
    pub fn runner_active(&self) -> bool {
        match File::options().write(true).open(self.dir.join("lock")) {
            Ok(f) => matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            Err(_) => false,
        }
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut f = File::create(path).with_context(|| format!("writing {}", path.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

/// What the record of an execution says, read without changing it.
#[derive(Debug, PartialEq)]
pub enum ExecState {
    /// No folder: the run never began.
    Missing,
    /// A folder, but setup did not finish (no `workspace.created`): no call
    /// was made, and such an execution cannot be resumed (B-016).
    SetupUnfinished,
    /// Set up, not finished: `norn run --resume` continues it.
    Interrupted,
    Finished { status: String },
}

pub fn exec_state(state_dir: &Path, id: &str) -> ExecState {
    let dir = ExecDir::new(state_dir, id);
    if !dir.root.exists() {
        return ExecState::Missing;
    }
    let Ok(events) = crate::log::read_events(&dir.log()) else { return ExecState::SetupUnfinished };
    let mut set_up = false;
    for e in &events {
        match &e.body {
            EventBody::WorkspaceCreated { .. } => set_up = true,
            EventBody::ExecutionFinished { status, .. } => return ExecState::Finished { status: status.clone() },
            _ => {}
        }
    }
    if set_up {
        ExecState::Interrupted
    } else {
        ExecState::SetupUnfinished
    }
}

fn is_paused_at(state_dir: &Path, id: &str) -> bool {
    crate::log::read_events(&ExecDir::new(state_dir, id).log()).is_ok_and(|evs| crate::log::is_paused(&evs))
}

pub struct RunnerOptions {
    /// At most this many runs at once.
    pub max: usize,
    /// All jobs together within this many MiB: a job starts only if its
    /// policy's `limits.memory_mb` fits in what is left.
    pub memory_mb: Option<u64>,
    pub verbose: bool,
}

/// What to do for a job whose run is not going right now.
#[derive(Debug, Clone)]
enum Launch {
    /// Start a run under this execution id (recorded already, or to record).
    Start { execution: String, record: bool },
    Resume { execution: String },
}

struct Running {
    child: Child,
    execution: String,
    memory_mb: u64,
}

/// The runner: `norn queue run`. Returns when nothing is running and no
/// queued job can start.
pub fn run(state_dir: &Path, opts: &RunnerOptions) -> Result<()> {
    if opts.max == 0 {
        bail!("--max must be at least 1");
    }
    let mut q = Queue::open(state_dir)?;
    let lock = File::options().create(true).truncate(false).write(true).open(q.dir.join("lock"))?;
    if lock.try_lock().is_err() {
        bail!("another `norn queue run` is working on this queue ({})", q.dir.display());
    }
    let cg = JobGroups::new(opts.memory_mb)?;
    if let Some(name) = sched_ext() {
        eprintln!("note: the kernel's CPU scheduler is replaced by the sched_ext scheduler `{name}`, which may not follow cpu.weight: priorities still decide the order of starting, but may not change how the CPU is shared");
    }
    let me = std::env::current_exe().context("finding the norn binary")?;
    let mut running: BTreeMap<u64, Running> = BTreeMap::new();
    let mut pending: BTreeMap<u64, Launch> = BTreeMap::new();
    let mut noted_too_big = std::collections::BTreeSet::new();

    // Settle every job a runner before us left running. Its child died with it.
    for job in q.jobs()? {
        if let JobState::Running { execution } = &job.state {
            if let Some(l) = settle(&mut q, &job, execution, None, opts.verbose)? {
                pending.insert(job.id, l);
            }
        }
    }
    let mut noted_paused = std::collections::BTreeSet::new();

    loop {
        // Runs that ended since the last look.
        let ended: Vec<(u64, ExitStatus)> =
            running.iter_mut().filter_map(|(id, r)| r.child.try_wait().ok().flatten().map(|s| (*id, s))).collect();
        for (id, status) in ended {
            let r = running.remove(&id).expect("listed above");
            crate::faults::point("Q4", Some(id));
            cg.remove(id);
            let job = q.job(id)?;
            if let Some(l) = settle(&mut q, &job, &r.execution, Some(status), opts.verbose)? {
                pending.insert(id, l);
            }
        }
        let jobs = q.jobs()?;
        // A cancel asked before the run had made its folder: leave the request now.
        for j in jobs.iter().filter(|j| j.cancel_asked) {
            if let JobState::Running { execution } = &j.state {
                let dir = ExecDir::new(state_dir, execution);
                if dir.root.is_dir() && !dir.control().exists() {
                    crate::control::ask(&dir, crate::control::Request::Cancel)?;
                }
            }
        }
        // Paused jobs whose pause was taken back (`norn unpause`, or a
        // cancel, which must run to its safe point to end): resume them.
        for j in &jobs {
            if let JobState::Paused { execution } = &j.state {
                let dir = ExecDir::new(state_dir, execution);
                if crate::control::read(&dir) != Some(crate::control::Request::Pause) {
                    pending.entry(j.id).or_insert(Launch::Resume { execution: execution.clone() });
                } else if opts.verbose && noted_paused.insert(j.id) {
                    println!("job {}: paused; `norn unpause {execution}` lets it go on", j.id);
                }
            }
        }
        let used: u64 = running.values().map(|r| r.memory_mb).sum();
        let fits = |mb: u64, used: u64| opts.memory_mb.is_none_or(|m| used + mb <= m);

        // Jobs to start or resume: those already begun first (they hold
        // effects in progress), then queued ones by priority, then age.
        let mut next: Vec<(u64, Launch, u64)> = Vec::new();
        for (id, l) in &pending {
            if let Some(j) = jobs.iter().find(|j| j.id == *id) {
                next.push((*id, l.clone(), j.memory_mb));
            }
        }
        let mut queued: Vec<&Job> = jobs.iter().filter(|j| j.state == JobState::Queued).collect();
        queued.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.id.cmp(&b.id)));
        for j in queued {
            if !fits(j.memory_mb, 0) {
                if opts.verbose && noted_too_big.insert(j.id) {
                    println!("job {}: its policy allows {} MiB, more than --memory-mb {}; it stays queued", j.id, j.memory_mb, opts.memory_mb.unwrap_or(0));
                }
                continue;
            }
            next.push((j.id, Launch::Start { execution: crate::workspace::new_execution_id(), record: true }, j.memory_mb));
        }
        let mut used = used;
        for (id, launch, mb) in next {
            // In order: a job that does not fit now waits, and so do those after it.
            if running.len() >= opts.max || !fits(mb, used) {
                break;
            }
            if let Launch::Resume { execution } = &launch {
                // An old process still holds the execution: try again later.
                if crate::runtime::is_locked(&ExecDir::new(state_dir, execution)) {
                    continue;
                }
            }
            crate::faults::point("Q1", Some(id));
            let job = q.job(id)?;
            let (execution, args) = match &launch {
                Launch::Start { execution, record } => {
                    if *record {
                        q.record(id, "started", Some(execution), None)?;
                    }
                    (execution.clone(), start_args(&q, &job, execution))
                }
                Launch::Resume { execution } => {
                    q.record(id, "resumed", Some(execution), None)?;
                    (execution.clone(), vec!["run".into(), "--resume".into(), execution.clone()])
                }
            };
            pending.remove(&id);
            crate::faults::point("Q2", Some(id));
            let child = spawn(&me, state_dir, &args, &q.job_dir(id), &cg, id, job.priority)?;
            if opts.verbose {
                let what = if matches!(launch, Launch::Resume { .. }) { "resumed" } else { "started" };
                println!("job {id} {what}: execution {execution}");
            }
            crate::faults::point("Q3", Some(id));
            crate::faults::arm("Q5", Some(id));
            used += mb;
            running.insert(id, Running { child, execution, memory_mb: mb });
        }
        if running.is_empty() && pending.is_empty() {
            let jobs = q.jobs()?;
            if !jobs.iter().any(|j| j.state == JobState::Queued && fits(j.memory_mb, 0)) {
                break;
            }
        }
        std::thread::sleep(TICK);
    }
    drop(lock);
    Ok(())
}

/// The name of the sched_ext scheduler, if one is running. Such a scheduler
/// (a BPF program that replaces the kernel's own) decides by its own rules;
/// on the development machine `scx_lavd` gave two busy groups with weights
/// 100 and 300 the same CPU time (E3, D-182).
fn sched_ext() -> Option<String> {
    let state = std::fs::read_to_string("/sys/kernel/sched_ext/state").ok()?;
    if state.trim() != "enabled" {
        return None;
    }
    let ops = std::fs::read_to_string("/sys/kernel/sched_ext/root/ops").unwrap_or_default();
    Some(crate::terminal::for_terminal(ops.trim()))
}

/// Decide, from the record of its execution, what happens to a job whose
/// run is not going (it ended, or its runner died). `exit` is how the child
/// ended, if this runner saw it. Records the outcome, or returns what to
/// start next.
fn settle(q: &mut Queue, job: &Job, execution: &str, exit: Option<ExitStatus>, verbose: bool) -> Result<Option<Launch>> {
    let state = exec_state(&q.state_dir, execution);
    // Stopped by a signal (the runner's restart, the kernel's OOM killer,
    // Ctrl-C), as opposed to a run that ended on an error of its own.
    let killed = exit.is_none_or(|s| s.signal().is_some() || s.code().is_some_and(|c| c >= 128));
    let say = |text: String| {
        if verbose {
            println!("job {} {}", job.id, crate::terminal::for_terminal(&text));
        }
    };
    if let ExecState::Finished { status } = &state {
        q.record(job.id, "ended", Some(execution), Some(status))?;
        say(format!("ended: {status} (execution {execution})"));
        return Ok(None);
    }
    // Stopped at a safe point for `norn pause`: it gives back its slot.
    if state == ExecState::Interrupted && is_paused_at(&q.state_dir, execution) {
        let dir = ExecDir::new(&q.state_dir, execution);
        if crate::control::read(&dir) == Some(crate::control::Request::Pause) {
            q.record(job.id, "paused", Some(execution), None)?;
            say(format!("paused (execution {execution}); `norn unpause {execution}` lets it go on"));
            return Ok(None);
        }
        return Ok(Some(Launch::Resume { execution: execution.to_string() }));
    }
    if !killed {
        let tail = output_tail(&q.job_dir(job.id).join("out.txt"));
        let reason = match state {
            ExecState::Interrupted => format!("the run stopped with an error; execution {execution} is unfinished (`norn run --resume {execution}` continues it by hand): {tail}"),
            _ => format!("the run could not start: {tail}"),
        };
        q.record(job.id, "failed", Some(execution), Some(&reason))?;
        say(format!("failed: {reason}"));
        return Ok(None);
    }
    if job.starts >= MAX_STARTS {
        let reason = format!("its run was stopped {} times without ending", job.starts);
        q.record(job.id, "failed", Some(execution), Some(&reason))?;
        say(format!("failed: {reason}"));
        return Ok(None);
    }
    Ok(Some(match state {
        // Never began: nothing happened, so start it, under the recorded id.
        ExecState::Missing if job.cancel_asked => {
            q.record(job.id, "cancelled", None, None)?;
            say("cancelled before its run began".into());
            return Ok(None);
        }
        ExecState::Missing => Launch::Start { execution: execution.to_string(), record: true },
        // Begun, but cut off in setup: no call was made and it cannot be
        // resumed; a new run under a new id (the old folder stays).
        ExecState::SetupUnfinished if job.cancel_asked => {
            q.record(job.id, "cancelled", Some(execution), None)?;
            say("cancelled before its run was set up".into());
            return Ok(None);
        }
        ExecState::SetupUnfinished => Launch::Start { execution: crate::workspace::new_execution_id(), record: true },
        // Cut off between or in calls: recovery and resume, as by hand. A
        // cancel request is in the folder and ends it at the first safe point.
        ExecState::Interrupted => Launch::Resume { execution: execution.to_string() },
        ExecState::Finished { .. } => unreachable!("handled above"),
    }))
}

fn start_args(q: &Queue, job: &Job, execution: &str) -> Vec<String> {
    let jd = q.job_dir(job.id);
    let mut a: Vec<String> = vec!["run".into(), "--repo".into(), job.repo.clone(), "--policy".into(), jd.join("policy.toml").display().to_string()];
    match job.agent.as_str() {
        // One argument, `--task=<text>`: the value can never be read as an
        // option, whatever it starts with (B-024).
        "llm" => a.extend(["--agent".into(), "llm".into(), format!("--task={}", job.task)]),
        _ => a.extend(["--agent".into(), "scripted".into(), "--script".into(), jd.join("script.toml").display().to_string()]),
    }
    a.extend(["--execution-id".into(), execution.into(), "--job".into(), job.id.to_string()]);
    a
}

/// Start `norn <args>` for a job: in the job's cgroup, killed when the
/// runner dies, with its output appended to the job's `out.txt`.
fn spawn(me: &Path, state_dir: &Path, args: &[String], job_dir: &Path, cg: &JobGroups, id: u64, priority: u32) -> Result<Child> {
    let procs = cg.make(id, priority)?;
    let procs = std::ffi::CString::new(procs.into_os_string().into_encoded_bytes())?;
    let out = File::options().create(true).append(true).open(job_dir.join("out.txt"))?;
    let parent = std::process::id() as libc::pid_t;
    let mut cmd = Command::new(me);
    cmd.arg("--state-dir").arg(state_dir).args(args);
    // Already in a delegated cgroup (the job's); fault settings are for the runner.
    cmd.env("NORN_IN_SCOPE", "1");
    for k in ["CRASH_AT", "CRASH_CALL", "CRASH_HIT", "CRASH_DELAY_US"] {
        cmd.env_remove(format!("NORN_{k}")).env_remove(format!("AGENTOS_{k}"));
    }
    cmd.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out);
    // SAFETY: between fork and exec only async-signal-safe calls are made
    // (open, write, close, prctl, getppid, _exit) on memory prepared before
    // the fork; nothing is allocated.
    unsafe {
        cmd.pre_exec(move || {
            // Move this process into the job's cgroup: "0" means "me".
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd < 0 || libc::write(fd, b"0".as_ptr().cast(), 1) != 1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(fd);
            // Die with the runner. If it died before this line, our parent
            // is already another process and no signal would come.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            if libc::getppid() != parent {
                libc::_exit(1);
            }
            Ok(())
        });
    }
    cmd.spawn().with_context(|| format!("starting {}", me.display()))
}

fn output_tail(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" / ");
    crate::runtime::truncate(&tail, 400)
}

/// The cgroups of the jobs: `norn-queue-<pid>/` beside the runner's own leaf
/// in its delegated cgroup, and `job-<n>/` in it per running job.
struct JobGroups {
    dir: PathBuf,
}

impl JobGroups {
    fn new(memory_mb: Option<u64>) -> Result<JobGroups> {
        let root = crate::sandbox::cgroup::CgroupRoot::init()?;
        // Groups of runners before us that were killed: their children died
        // with them, so the groups are empty and can go. Only groups whose
        // runner is gone: a live runner may have just made an empty job
        // group for a child it is about to start. (A group that still holds
        // a process cannot be removed anyway; the kernel refuses.)
        if let Ok(entries) = std::fs::read_dir(&root.dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(pid) = name.strip_prefix(GROUP).and_then(|p| p.parse::<u32>().ok()) else { continue };
                if !Path::new(&format!("/proc/{pid}")).exists() {
                    remove_empty_tree(&e.path(), true, 1);
                }
            }
        }
        let dir = root.dir.join(format!("{GROUP}{}", std::process::id()));
        if dir.exists() {
            // Our own process id, so left by a dead process: nothing in it is anyone's now.
            let _ = std::fs::write(dir.join("cgroup.kill"), "1");
            remove_empty_tree(&dir, true, 200);
        }
        std::fs::create_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
        std::fs::write(dir.join("cgroup.subtree_control"), "+memory +pids +cpu").with_context(|| format!("enabling controllers in {}", dir.display()))?;
        let max = memory_mb.map(|m| (m * 1024 * 1024).to_string()).unwrap_or_else(|| "max".into());
        std::fs::write(dir.join("memory.max"), &max).with_context(|| format!("setting memory.max of {}", dir.display()))?;
        if memory_mb.is_some() {
            // The budget is memory, not memory plus swap (E5). Not every
            // kernel offers the file; then the budget counts memory only anyway.
            let _ = std::fs::write(dir.join("memory.swap.max"), "0");
        }
        Ok(JobGroups { dir })
    }

    /// Make the job's group with its weight; returns its `cgroup.procs`.
    fn make(&self, id: u64, priority: u32) -> Result<PathBuf> {
        let d = self.dir.join(format!("job-{id}"));
        if d.exists() {
            let _ = std::fs::write(d.join("cgroup.kill"), "1");
            remove_empty_tree(&d, true, 200);
        }
        std::fs::create_dir(&d).with_context(|| format!("creating {}", d.display()))?;
        std::fs::write(d.join("cpu.weight"), (priority * 10).to_string()).with_context(|| format!("setting cpu.weight of {}", d.display()))?;
        Ok(d.join("cgroup.procs"))
    }

    fn remove(&self, id: u64) {
        let d = self.dir.join(format!("job-{id}"));
        let _ = std::fs::write(d.join("cgroup.kill"), "1");
        remove_empty_tree(&d, true, 200);
    }
}

impl Drop for JobGroups {
    fn drop(&mut self) {
        remove_empty_tree(&self.dir, true, 200);
    }
}

/// Remove a cgroup's child groups, deepest first, and the group itself if
/// `itself`, trying each up to `tries` times. A group can only be removed
/// once no process is in it; the kernel may need a moment after the last
/// one exits.
fn remove_empty_tree(dir: &Path, itself: bool, tries: u32) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                remove_empty_tree(&e.path(), true, tries);
            }
        }
    }
    if itself {
        for _ in 0..tries {
            match std::fs::remove_dir(dir) {
                Ok(()) => return,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }
}

/// `norn queue status`: one line per job.
pub fn render_status(q: &Queue) -> Result<String> {
    let jobs = q.jobs()?;
    let mut out = String::new();
    out.push_str(if q.runner_active() { "runner: working\n" } else { "runner: none (start one with `norn queue run`)\n" });
    if jobs.is_empty() {
        out.push_str("no jobs\n");
        return Ok(out);
    }
    out.push_str(&format!("{:<5} {:<10} {:>4} {:>7}  {:<26} {}\n", "job", "state", "prio", "memory", "execution", "task"));
    for j in &jobs {
        let mut state = j.state.word().to_string();
        if j.cancel_asked && matches!(j.state, JobState::Running { .. }) {
            state = "cancelling".into();
        }
        let task = crate::runtime::truncate(&crate::terminal::for_terminal(&j.task), 50);
        out.push_str(&format!("{:<5} {:<10} {:>4} {:>6}M  {:<26} {}\n", j.id, state, j.priority, j.memory_mb, j.state.execution().unwrap_or("-"), task));
        if let JobState::Failed { reason, .. } = &j.state {
            out.push_str(&format!("      {}\n", crate::terminal::for_terminal(reason)));
        }
    }
    Ok(out)
}

/// The queue job recorded in an execution's `execution.created`, if any.
pub fn job_of(events: &[crate::log::Event]) -> Option<u64> {
    events.iter().find_map(|e| match &e.body {
        EventBody::ExecutionCreated { job, .. } => *job,
        _ => None,
    })
}
