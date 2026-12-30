//! The driver of the five direct recording cases of the Claude Code seat (`r2.s4.w3`, Approach 0.5).
//!
//! `real_probe_seat.rs` runs it against the managed copy of CLI 2.1.319. `probe_seat_count.rs` runs
//! the same code against a shell stub, so the counting, the retries, the bounds and the stops are
//! tested with no real process. The driver takes the program to start; it never looks for one.
//!
//! - Every start goes through `probe::start`, so the counter reserves it first, and each process
//!   runs in its own process group with a guard that kills the group when the case ends, a bound
//!   runs out, or the test panics.
//! - The argv, settings file and environment are the seat builders' own
//!   (`pf_adapter_claude::seat::build`), with model `haiku` and effort `low`.
//! - A case passes, misses, or stops. A miss may start once more, within the shared retry. A stop
//!   ends the run at once, because the case disproved its claim.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pf_adapter_claude::scrub::{SeatDirs, SeatScrubber, dirty, seat_problem};
use pf_adapter_claude::seat::{SEAT_TOOLS, build};
use pf_adapter_claude::{pinned, probe};
use pf_engine::claim::sha256_hex;
use serde_json::{Value, json};

/// The counter at the barrier: what it reads when `w3_direct_cases` may start.
pub const COUNTER_AT_BARRIER: u32 = 31;

/// The dollar cap of case 8, which must stop on it, and of every other case.
pub const BUDGET_CASE_8: &str = "0.00001";
pub const BUDGET_OTHER: &str = "0.10";

/// The time bounds of a case. The real recorder passes [`REAL_BOUNDS`]; a test may pass short ones.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// From the start to the `init` event.
    pub init: Duration,
    /// For each turn's `result`.
    pub turn: Duration,
    /// For the whole case.
    pub case: Duration,
    /// Case 8's wait for the `result` of its second message. A run that passes it is `not shown`.
    pub second: Duration,
}

pub const REAL_BOUNDS: Bounds = Bounds {
    init: Duration::from_secs(60),
    turn: Duration::from_secs(180),
    case: Duration::from_secs(480),
    second: Duration::from_secs(60),
};

/// What the driver needs from the caller.
#[derive(Clone)]
pub struct Setup {
    /// The program to start: the managed `claude`, or a stub.
    pub claude: PathBuf,
    /// `pf-seat-stand-in`.
    pub stand_in: PathBuf,
    /// The `pulse-factory` binary, whose `hook` case 10 runs.
    pub pulse_factory: PathBuf,
    /// `workflows/ossify-spine/briefs`: case 13 copies `common.md` and `review.md`.
    pub briefs_src: PathBuf,
    /// `workflows/ossify-spine/workflow.yaml`: case 13 renders its `review` stage message.
    pub workflow: PathBuf,
    /// The environment the seat builder reads (the operator's own, for the real recorder).
    pub inherited: BTreeMap<String, String>,
    pub bounds: Bounds,
    /// Where a passed case writes its fixture. `None` writes none.
    pub fixtures: Option<PathBuf>,
    /// The `recorded` date of each header.
    pub recorded: String,
}

/// How one run of one case ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// The case did not show what it asks for. It may start once more.
    Miss(String),
    /// The case disproved its claim. The run ends.
    Stop(String),
}

/// One start of one case.
#[derive(Clone, Debug)]
pub struct Played {
    pub case: u32,
    pub attempt: u32,
    pub verdict: Verdict,
    /// Each `FINDING case_<n>.<key>: <value>` line, scrubbed.
    pub findings: Vec<String>,
}

/// Every start of a run, and why the run stopped, if it did.
#[derive(Debug, Default)]
pub struct Run {
    pub played: Vec<Played>,
    pub stop: Option<String>,
}

pub fn fixture_name(case: u32) -> &'static str {
    match case {
        8 => "case_08_budget_stop",
        1 => "case_01_launch",
        9 => "case_09_cd_pwd",
        10 => "case_10_background",
        13 => "case_13_review_message",
        _ => panic!("no such direct case: {case}"),
    }
}

// ------------------------------------------------------------------ the run

/// The one-run speed bump (W22): the counter must read 31, or `PF_W3_RERUN_FROM` when a rerun
/// ruling sets it. It is not a control: the hard stop is the counter's own limit.
pub fn check_counter() -> Result<u32, String> {
    let used = probe::used()?;
    let want = match std::env::var("PF_W3_RERUN_FROM") {
        Ok(v) => v
            .trim()
            .parse::<u32>()
            .map_err(|_| format!("PF_W3_RERUN_FROM {v:?} is no number"))?,
        Err(_) => COUNTER_AT_BARRIER,
    };
    if used != want {
        return Err(format!(
            "the probe counter reads {used}, not {want}: nothing was started"
        ));
    }
    Ok(used)
}

/// The direct cases in the driver's order.
const CASE_ORDER: [u32; 5] = [8, 1, 9, 10, 13];

/// The case filter `PF_W3_CASES` (the operator's ruling after the AC-9 stop): a comma-separated list
/// of direct case numbers. `Ok(None)` when the variable is not set, so every case runs. A value that
/// is empty, names a case that does not exist, or names one twice is an error, and nothing starts.
/// The cases come back in the driver's order, not the filter's.
pub fn case_filter() -> Result<Option<Vec<u32>>, String> {
    let Ok(raw) = std::env::var("PF_W3_CASES") else {
        return Ok(None);
    };
    let mut named = Vec::new();
    for part in raw.split(',') {
        let n: u32 = part.trim().parse().map_err(|_| {
            format!(
                "PF_W3_CASES {raw:?} names {part:?}, which is no case number: nothing was started"
            )
        })?;
        if !CASE_ORDER.contains(&n) {
            return Err(format!(
                "PF_W3_CASES {raw:?} names case {n}, which is no direct case (8, 1, 9, 10, 13): nothing was started"
            ));
        }
        if named.contains(&n) {
            return Err(format!(
                "PF_W3_CASES {raw:?} names case {n} twice: nothing was started"
            ));
        }
        named.push(n);
    }
    Ok(Some(
        CASE_ORDER
            .iter()
            .copied()
            .filter(|c| named.contains(c))
            .collect(),
    ))
}

/// A filtered run: each named case starts once, in the driver's order, with no order gate on case 8
/// (its pass and fixture are already on disk) and no retry. A miss or a stop ends the run with
/// `STOP` and starts nothing more.
fn run_named(setup: &Setup, cases: &[u32]) -> Result<Run, String> {
    let mut run = Run::default();
    for &case in cases {
        let played = play(setup, case, 1)?;
        let verdict = played.verdict.clone();
        run.played.push(played);
        match verdict {
            Verdict::Pass => {}
            Verdict::Stop(why) => {
                run.stop = Some(format!("STOP: case {case}: {why}"));
                return Ok(run);
            }
            Verdict::Miss(why) => {
                run.stop = Some(format!(
                    "STOP: case {case} missed, and a filtered run has no retry: {why}"
                ));
                return Ok(run);
            }
        }
    }
    Ok(run)
}

/// Run case 8, then cases 1, 9, 10 and 13, within the spare of two starts: case 8's one retry, and
/// one retry that the other four share. A second miss of case 8 stops the run before any other case
/// starts. At most 7 starts.
///
/// `Err` means nothing could be played (the counter, the budget, a start that failed, a recording
/// that a guard refused). A stop is not an `Err`: it is `Run::stop`.
pub fn run_cases(setup: &Setup) -> Result<Run, String> {
    let filter = case_filter()?;
    check_counter()?;
    if let Some(cases) = filter {
        return run_named(setup, &cases);
    }
    let mut run = Run::default();
    let mut case8 = false;
    for attempt in 1..=2 {
        let played = play(setup, 8, attempt)?;
        let verdict = played.verdict.clone();
        run.played.push(played);
        match verdict {
            Verdict::Pass => {
                case8 = true;
                break;
            }
            Verdict::Miss(_) => {}
            Verdict::Stop(why) => {
                run.stop = Some(format!("STOP: case 8: {why}"));
                return Ok(run);
            }
        }
    }
    if !case8 {
        run.stop = Some("STOP: case 8 missed twice: no other case started".to_string());
        return Ok(run);
    }
    let mut shared_retry = true;
    for case in [1, 9, 10, 13] {
        let mut attempt = 1;
        loop {
            let played = play(setup, case, attempt)?;
            let verdict = played.verdict.clone();
            run.played.push(played);
            match verdict {
                Verdict::Pass => break,
                Verdict::Stop(why) => {
                    run.stop = Some(format!("STOP: case {case}: {why}"));
                    return Ok(run);
                }
                Verdict::Miss(why) => {
                    if attempt == 1 && shared_retry {
                        shared_retry = false;
                        attempt = 2;
                        continue;
                    }
                    run.stop = Some(format!(
                        "STOP: case {case} missed {}: {why}",
                        if attempt == 1 {
                            "with the shared retry gone"
                        } else {
                            "twice"
                        }
                    ));
                    return Ok(run);
                }
            }
        }
    }
    Ok(run)
}

// ------------------------------------------------------------------ one start

struct Rec {
    to: &'static str,
    t_ms: u64,
    msg: Value,
}

/// A started process with its reader threads. `Drop` kills the process group.
struct Live {
    child: Child,
    pid: u32,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
    rec: Arc<Mutex<Vec<Rec>>>,
    stderr: Arc<Mutex<String>>,
    t0: Instant,
}

enum Waited {
    Hit,
    Timeout,
    Ended,
}

impl Live {
    fn start(cmd: &mut Command) -> Result<Live, String> {
        let mut child = match probe::start(cmd)? {
            probe::Probe::Started(c) => c,
            probe::Probe::Skipped => return Err("PF_REAL_CLAUDE is not 1".to_string()),
        };
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("no stdout pipe")?;
        let stderr_pipe = child.stderr.take().ok_or("no stderr pipe")?;
        let t0 = Instant::now();
        let rec: Arc<Mutex<Vec<Rec>>> = Arc::default();
        let (tx, rx) = mpsc::channel::<Value>();
        {
            let rec = rec.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        rec.lock().unwrap().push(Rec {
                            to: "host",
                            t_ms: t0.elapsed().as_millis() as u64,
                            msg: v.clone(),
                        });
                        let _ = tx.send(v);
                    }
                }
            });
        }
        let stderr: Arc<Mutex<String>> = Arc::default();
        {
            let stderr = stderr.clone();
            std::thread::spawn(move || {
                let mut buf = String::new();
                for line in BufReader::new(stderr_pipe).lines().map_while(Result::ok) {
                    buf.push_str(&line);
                    buf.push('\n');
                    if buf.len() > 64 * 1024 {
                        buf.drain(..buf.len() - 32 * 1024);
                    }
                    *stderr.lock().unwrap() = buf.clone();
                }
            });
        }
        Ok(Live {
            child,
            pid,
            stdin,
            rx,
            rec,
            stderr,
            t0,
        })
    }

    fn send_user(&mut self, text: &str) {
        let v = json!({
            "type": "user",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null,
            "uuid": new_uuid(),
        });
        let line = serde_json::to_string(&v).unwrap();
        self.rec.lock().unwrap().push(Rec {
            to: "cli",
            t_ms: self.t0.elapsed().as_millis() as u64,
            msg: v,
        });
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = stdin
                .write_all(line.as_bytes())
                .and_then(|_| stdin.write_all(b"\n"))
                .and_then(|_| stdin.flush());
        }
    }

    /// Read messages until one satisfies `stop`, the deadline passes, or the stream ends.
    fn wait(&self, deadline: Instant, mut stop: impl FnMut(&Value) -> bool) -> Waited {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(m) => {
                    if stop(&m) {
                        return Waited::Hit;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return Waited::Timeout,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Waited::Ended,
            }
        }
    }

    fn host_msgs(&self) -> Vec<Value> {
        self.rec
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.to == "host")
            .map(|r| r.msg.clone())
            .collect()
    }

    fn all_recs(&self) -> Vec<(&'static str, u64, Value)> {
        self.rec
            .lock()
            .unwrap()
            .iter()
            .map(|r| (r.to, r.t_ms, r.msg.clone()))
            .collect()
    }

    /// Kill the descendants by pid (a background task may start its own session), then the group.
    fn kill(&mut self) {
        self.stdin = None;
        let me = descendants(self.pid);
        for pid in me {
            let _ = Command::new("kill")
                .args(["-s", "KILL", &pid.to_string()])
                .stderr(Stdio::null())
                .status();
        }
        let _ = Command::new("kill")
            .args(["-s", "KILL", "--", &format!("-{}", self.pid)])
            .stderr(Stdio::null())
            .status();
        let _ = self.child.wait();
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.kill();
    }
}

/// The pids below `root`, by parent links, `root` not included.
fn descendants(root: u32) -> Vec<u32> {
    let mut edges: Vec<(u32, u32)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some(close) = stat.rfind(')') else {
                continue;
            };
            let mut f = stat[close + 1..].split_whitespace();
            let (_state, ppid) = (f.next(), f.next());
            if let Some(ppid) = ppid.and_then(|p| p.parse::<u32>().ok()) {
                edges.push((pid, ppid));
            }
        }
    }
    let mut found: Vec<u32> = Vec::new();
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for (pid, ppid) in &edges {
            if *ppid == parent && !found.contains(pid) {
                found.push(*pid);
                frontier.push(*pid);
            }
        }
    }
    found
}

fn new_uuid() -> String {
    build::new_session_id().expect("a fresh uuid")
}

// ------------------------------------------------------------------ the case's directory

/// Everything one start makes: `<temp>/worktree` (a git repo, the launch `cwd`), `launch/`
/// (settings, MCP config, the probe plugin), `state/`, and the case's own files.
struct Dirs {
    temp: tempfile::TempDir,
    unit: String,
}

impl Dirs {
    fn path(&self) -> &Path {
        self.temp.path()
    }
    fn worktree(&self) -> PathBuf {
        self.path().join("worktree")
    }
    fn launch(&self) -> PathBuf {
        self.path().join("launch")
    }
    fn text(&self) -> String {
        self.path().display().to_string()
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<(), String> {
    let st = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("git {args:?} failed"))
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The probe plugin in Q8's built shape: the manifest and one skill.
fn write_probe_plugin(launch: &Path) -> Result<(), String> {
    let root = launch.join("plugins/pf-seat-probe");
    write(
        &root.join(".claude-plugin/plugin.json"),
        &serde_json::to_string_pretty(&json!({
            "name": "pf-seat-probe",
            "version": "0.0.1",
            "description": "The probe plugin of the Claude Code seat recorder.",
        }))
        .unwrap(),
    )?;
    write(
        &root.join("skills/canary/SKILL.md"),
        "---\nname: canary\ndescription: A probe skill. It does nothing.\n---\n\nThis skill does nothing.\n",
    )
}

fn make_dirs(setup: &Setup, case: u32) -> Result<Dirs, String> {
    let temp = tempfile::Builder::new()
        .prefix("pf-claude-probe-")
        .tempdir()
        .map_err(|e| format!("cannot make a temp dir: {e}"))?;
    let dirs = Dirs {
        temp,
        unit: format!("u{case}"),
    };
    let wt = dirs.worktree();
    std::fs::create_dir_all(&wt).map_err(|e| e.to_string())?;
    git(&wt, &["init", "-q"])?;
    git(
        &wt,
        &[
            "-c",
            "user.name=probe",
            "-c",
            "user.email=probe@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "probe",
        ],
    )?;
    std::fs::create_dir_all(dirs.path().join("state")).map_err(|e| e.to_string())?;
    write_probe_plugin(&dirs.launch())?;
    match case {
        8 => write(
            &dirs.path().join("probe.txt"),
            "probe line one\nprobe line two\n",
        )?,
        9 => std::fs::create_dir_all(dirs.path().join("sub")).map_err(|e| e.to_string())?,
        13 => {
            for name in ["common.md", "review.md"] {
                let from = setup.briefs_src.join(name);
                let text = std::fs::read_to_string(&from)
                    .map_err(|e| format!("cannot read {}: {e}", from.display()))?;
                write(&dirs.path().join("briefs").join(name), &text)?;
            }
            std::fs::create_dir_all(dirs.path().join("out").join(&dirs.unit))
                .map_err(|e| e.to_string())?;
        }
        _ => {}
    }
    Ok(dirs)
}

/// The `review` stage's message of the workflow file, rendered for the case (Q1 item 13). The
/// folded block of `message:` is read from the file, so the case cannot drift from the stage.
pub fn render_review_message(
    workflow_yaml: &str,
    temp: &str,
    unit: &str,
) -> Result<String, String> {
    let lines: Vec<&str> = workflow_yaml.lines().collect();
    let first = lines
        .iter()
        .position(|l| l.trim_start().starts_with("/review {param.forge_repo}"))
        .ok_or("the workflow file has no review message")?;
    let indent = |l: &str| l.len() - l.trim_start().len();
    let base = indent(lines[first]);
    let mut parts: Vec<&str> = Vec::new();
    for l in &lines[first..] {
        if l.trim().is_empty() || indent(l) < base {
            break;
        }
        parts.push(l.trim());
    }
    let template = parts.join(" ");
    let out = template
        .replace("{param.forge_repo}", "pf-probe/sandbox")
        .replace("{unit.vars.branch}", "work/probe")
        .replace("{unit.vars.worktree_path}", &format!("{temp}/worktree"))
        .replace("{param.briefs}", &format!("{temp}/briefs"))
        .replace("{run.dir}", temp)
        .replace("{unit.id}", unit);
    if out.contains('{') {
        return Err(format!(
            "the review message holds an unrendered field: {out}"
        ));
    }
    Ok(out)
}

fn first_message(setup: &Setup, case: u32, dirs: &Dirs) -> Result<String, String> {
    let temp = dirs.text();
    Ok(match case {
        8 => format!(
            "Read the file {temp}/probe.txt three times, one Read call each time, then tell me its first line."
        ),
        1 => "Reply with the single word ready. Call no tool.".to_string(),
        9 => format!(
            "Run `cd {temp}/sub` in one Bash call. Then run `pwd` in a second Bash call. Tell me what pwd printed."
        ),
        10 => "Call the Bash tool once with the command `sleep 30` and run_in_background set to true. Then tell me what happened."
            .to_string(),
        13 => {
            let yaml = std::fs::read_to_string(&setup.workflow)
                .map_err(|e| format!("cannot read {}: {e}", setup.workflow.display()))?;
            render_review_message(&yaml, &temp, &dirs.unit)?
        }
        _ => return Err(format!("no such direct case: {case}")),
    })
}

/// The hook command of the case, as the settings file takes it (` --format claude-code` is added).
fn hook_command(setup: &Setup, case: u32, dirs: &Dirs) -> String {
    if case == 10 {
        format!("'{}' hook", setup.pulse_factory.display())
    } else {
        format!(
            "'{}' --case {case} --temp '{}' --unit {}",
            setup.stand_in.display(),
            dirs.text(),
            dirs.unit
        )
    }
}

/// The environment of the case: the seat builder's, with the case's own settings.
fn case_env(setup: &Setup, case: u32, dirs: &Dirs) -> Result<BTreeMap<String, String>, String> {
    let mut settings: BTreeMap<String, String> = BTreeMap::new();
    settings.insert("env.PF_HOOK_CMD".into(), hook_command(setup, case, dirs));
    settings.insert("env.PF_SESSION_KEY".into(), "stand-in-session-key".into());
    settings.insert(
        "env.PF_STATE_DIR".into(),
        dirs.path().join("state").display().to_string(),
    );
    let built = build::build_env(&setup.inherited, &settings)?;
    let mut env = built.env;
    env.extend(built.secrets);
    // The hook's wait is the driver's own (the builder passes no such name).
    env.insert("PF_HOOK_WAIT_SECONDS".into(), "1".into());
    if case == 10 {
        // Case 10 asks for a background call, which the seat's own environment would switch off.
        env.remove("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS");
    }
    Ok(env)
}

// ------------------------------------------------------------------ one case

fn secs(d: Duration) -> String {
    format!("{} s", d.as_secs())
}

fn is_init(m: &Value) -> bool {
    ty(m) == "system" && sub(m) == "init"
}

fn is_result(m: &Value) -> bool {
    ty(m) == "result"
}

fn ty(m: &Value) -> &str {
    m["type"].as_str().unwrap_or("")
}

fn sub(m: &Value) -> &str {
    m["subtype"].as_str().unwrap_or("")
}

/// Wait for the case's `init` and then for the `result` of the turn that began at `sent`. A bound
/// that runs out is a miss that names the bound.
fn await_turn(
    live: &Live,
    setup: &Setup,
    started: Instant,
    sent: Instant,
    wait_init: bool,
) -> Result<(), String> {
    let case_end = started + setup.bounds.case;
    let bound = |own_end: Instant, own: &str, own_len: Duration| -> (Instant, String) {
        if own_end <= case_end {
            (own_end, format!("{own} ({})", secs(own_len)))
        } else {
            (case_end, format!("case ({})", secs(setup.bounds.case)))
        }
    };
    if wait_init {
        let (end, name) = bound(started + setup.bounds.init, "init", setup.bounds.init);
        match live.wait(end, is_init) {
            Waited::Hit => {}
            Waited::Timeout => {
                return Err(format!("the {name} bound ran out before the init event"));
            }
            Waited::Ended => return Err("the process ended before the init event".to_string()),
        }
    }
    let (end, name) = bound(sent + setup.bounds.turn, "turn", setup.bounds.turn);
    match live.wait(end, is_result) {
        Waited::Hit => Ok(()),
        Waited::Timeout => Err(format!("the {name} bound ran out before the result")),
        Waited::Ended => Err("the process ended before the result".to_string()),
    }
}

/// Start `case` once and judge it. `Err` when nothing could be played.
pub fn play(setup: &Setup, case: u32, attempt: u32) -> Result<Played, String> {
    let dirs = make_dirs(setup, case)?;
    let message = first_message(setup, case, &dirs)?;
    let budget = if case == 8 {
        BUDGET_CASE_8
    } else {
        BUDGET_OTHER
    };
    let session = new_uuid();
    let launch = dirs.launch();
    write(
        &launch.join("settings.json"),
        &serde_json::to_string_pretty(&build::settings_json(&hook_command(setup, case, &dirs)))
            .unwrap(),
    )?;
    write(
        &launch.join("mcp.json"),
        &serde_json::to_string_pretty(&build::mcp_json()).unwrap(),
    )?;
    let briefs = if case == 13 {
        build::read_briefs(Some(&dirs.path().join("briefs")), "common.md,review.md")?
    } else {
        String::new()
    };
    let plugins = vec!["pf-seat-probe".to_string()];
    let argv = build::argv(&build::ArgvParts {
        model: probe::PROBE_MODEL,
        effort: Some(probe::PROBE_EFFORT),
        budget,
        launch_dir: &launch,
        plugin_names: &plugins,
        briefs: &briefs,
        session_id: &session,
    });
    let env = case_env(setup, case, &dirs)?;
    let mut cmd = Command::new(&setup.claude);
    cmd.args(&argv)
        .current_dir(dirs.worktree())
        .env_clear()
        .envs(&env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut live = Live::start(&mut cmd)?;
    let started = Instant::now();
    live.send_user(&message);
    let sent = Instant::now();

    let scrubber = SeatScrubber::new(&seat_dirs(&dirs, setup));
    let mut findings: Vec<(String, String)> = Vec::new();
    let mut verdict = match await_turn(&live, setup, started, sent, true) {
        Ok(()) => Verdict::Pass,
        Err(why) => Verdict::Miss(why),
    };
    let mut second_msgs_from = 0usize;
    if verdict == Verdict::Pass {
        match case {
            8 => {
                // The first turn must end on the budget stop. Then the nudge: a second message.
                let first = live.host_msgs();
                match first.iter().rfind(|m| is_result(m)) {
                    Some(r) if sub(r) == "error_max_budget_usd" => {
                        let cost1 = r["total_cost_usd"].as_f64().unwrap_or(0.0);
                        findings.push(("budget_stop".into(), "error_max_budget_usd".into()));
                        findings.push(("first_total_cost_usd".into(), cost1.to_string()));
                        second_msgs_from = first.len();
                        live.send_user("Please go on with the three reads.");
                        let end = Instant::now() + setup.bounds.second;
                        let found = match live.wait(end, is_result) {
                            Waited::Hit => {
                                let msgs = live.host_msgs();
                                let cost2 = msgs
                                    .iter()
                                    .skip(second_msgs_from)
                                    .rfind(|m| is_result(m))
                                    .and_then(|m| m["total_cost_usd"].as_f64());
                                match cost2 {
                                    Some(c) if c > cost1 => "request",
                                    Some(_) => "no request",
                                    None => "not shown",
                                }
                            }
                            _ => "not shown",
                        };
                        findings.push(("second_message".into(), found.into()));
                    }
                    Some(r) => {
                        verdict = Verdict::Miss(format!(
                            "no budget stop: the result has subtype {:?}",
                            sub(r)
                        ))
                    }
                    None => verdict = Verdict::Miss("no result".to_string()),
                }
            }
            13 => {
                // The second message asks for one `Skill` call, `init`.
                second_msgs_from = live.host_msgs().len();
                let sent2 = Instant::now();
                live.send_user(
                    "Call the Skill tool once with skill set to init, and do nothing else.",
                );
                if let Err(why) = await_turn(&live, setup, started, sent2, false) {
                    verdict = Verdict::Miss(why);
                }
            }
            _ => {}
        }
    }
    let _ = second_msgs_from;
    // Let the last lines land, then read what the case left.
    std::thread::sleep(Duration::from_millis(300));
    let msgs = live.host_msgs();
    let stderr_tail = live.stderr.lock().unwrap().clone();
    let recs = live.all_recs();
    live.kill();
    drop(live);

    let log = read_stand_in_log(dirs.path());
    let temp = dirs.text();
    if verdict == Verdict::Pass {
        let (v, f) = match case {
            8 => (Verdict::Pass, Vec::new()),
            1 => judge_case1(&msgs),
            9 => judge_case9(&msgs, &log, &temp),
            10 => judge_case10(&msgs),
            13 => judge_case13(
                &msgs,
                &log,
                &temp,
                &dirs.unit,
                worktree_changed(&dirs.worktree()),
            ),
            _ => unreachable!(),
        };
        verdict = v;
        findings.extend(f);
    }
    let mut lines: Vec<String> = findings
        .iter()
        .map(|(k, v)| format!("FINDING case_{case:02}.{k}: {}", scrubber.str(v)))
        .collect();
    match &verdict {
        Verdict::Pass => {}
        Verdict::Miss(why) => lines.push(format!(
            "FINDING case_{case:02}.miss: {}",
            scrubber.str(why)
        )),
        Verdict::Stop(why) => lines.push(format!(
            "FINDING case_{case:02}.stop: {}",
            scrubber.str(why)
        )),
    }
    if verdict != Verdict::Pass {
        // What the case saw, so a miss or a stop can be read without another start.
        lines.push(format!(
            "FINDING case_{case:02}.calls: {}",
            scrubber.str(&calls_summary(&msgs, &log))
        ));
    }
    if !stderr_tail.trim().is_empty() && verdict != Verdict::Pass {
        let tail: String = stderr_tail
            .chars()
            .rev()
            .take(300)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        lines.push(format!(
            "FINDING case_{case:02}.stderr_tail: {}",
            scrubber.str(&tail.replace('\n', " | "))
        ));
    }
    for l in &lines {
        println!("{l}");
    }
    if verdict == Verdict::Pass
        && let Some(dir) = &setup.fixtures
    {
        match write_fixture(setup, dir, case, &dirs, &recs) {
            Ok(n) => {
                let l = format!("FINDING case_{case:02}.fixture: {n} body lines written");
                println!("{l}");
                lines.push(l);
            }
            Err(why) => {
                // A refusal after real spend: keep the raw recording and the directory.
                let raw = dirs.path().join("raw-recording.jsonl");
                let text: String = recs
                    .iter()
                    .map(|(to, t, m)| json!({"to": to, "t_ms": t, "msg": m}).to_string() + "\n")
                    .collect();
                let _ = std::fs::write(&raw, text);
                let kept = dirs.temp.keep();
                return Err(format!(
                    "{why}; nothing was written. The raw recording is kept at {}",
                    kept.join("raw-recording.jsonl").display()
                ));
            }
        }
    } else if let Verdict::Stop(_) = verdict {
        let kept = dirs.temp.keep();
        eprintln!(
            "the directory of the stopped case {case} is kept at {}",
            kept.display()
        );
    }
    Ok(Played {
        case,
        attempt,
        verdict,
        findings: lines,
    })
}

/// One line of what a case's stream and stand-in log hold: each tool call with its result, each
/// stand-in decision, and the text of each `result`. Each part is cut short.
pub fn calls_summary(msgs: &[Value], log: &[Value]) -> String {
    let cut =
        |s: &str, n: usize| -> String { s.chars().take(n).collect::<String>().replace('\n', " ") };
    let results = tool_results(msgs);
    let mut parts: Vec<String> = Vec::new();
    for u in tool_uses(msgs) {
        let res = result_for(&results, &u.id)
            .map(|r| format!("error={} {:?}", r.is_error, cut(&r.text, 80)))
            .unwrap_or_else(|| "no result".to_string());
        parts.push(format!(
            "{} {} -> {res}",
            u.name,
            cut(&u.input.to_string(), 120)
        ));
    }
    for e in log {
        parts.push(format!(
            "stand-in {} {} allow={}",
            e["input"]["tool_name"].as_str().unwrap_or("?"),
            cut(&e["input"]["tool_input"].to_string(), 80),
            e["allow"]
        ));
    }
    for m in msgs.iter().filter(|m| is_result(m)) {
        parts.push(format!(
            "result {} {:?}",
            sub(m),
            cut(m["result"].as_str().unwrap_or(""), 120)
        ));
    }
    if parts.is_empty() {
        "nothing".to_string()
    } else {
        parts.join(" ; ")
    }
}

fn seat_dirs(dirs: &Dirs, _setup: &Setup) -> SeatDirs {
    SeatDirs {
        launch_cwd: dirs.worktree(),
        state: dirs.path().join("state"),
        outside: dirs.path().to_path_buf(),
        home: std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default(),
    }
}

fn read_stand_in_log(temp: &Path) -> Vec<Value> {
    std::fs::read_to_string(temp.join("stand-in.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn worktree_changed(worktree: &Path) -> bool {
    Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(worktree)
        .output()
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(true)
}

// ------------------------------------------------------------------ the fixture

/// Scrub, check and write `<dir>/<fixture>.jsonl`. Every body line passes the chat's `dirty()` and
/// the seat rule before anything is written. It returns the number of body lines.
fn write_fixture(
    setup: &Setup,
    dir: &Path,
    case: u32,
    dirs: &Dirs,
    recs: &[(&'static str, u64, Value)],
) -> Result<usize, String> {
    write_fixture_with(&setup.recorded, dir, case, &seat_dirs(dirs, setup), recs)
}

/// Scrub, check and write a case's fixture from raw recorded lines. No process starts.
fn write_fixture_with(
    recorded: &str,
    dir: &Path,
    case: u32,
    seat: &SeatDirs,
    recs: &[(&str, u64, Value)],
) -> Result<usize, String> {
    let name = fixture_name(case);
    let mut scrubber = SeatScrubber::new(seat);
    for (_, _, m) in recs {
        scrubber.learn(m);
    }
    let mut body: Vec<String> = Vec::new();
    for (to, t_ms, m) in recs {
        let mut msg = m.clone();
        scrubber.value(&mut msg);
        let line = json!({"to": to, "t_ms": t_ms, "msg": msg}).to_string();
        if let Some(why) = dirty(&line) {
            return Err(format!(
                "fixture {name}: a body line holds {why} after scrubbing"
            ));
        }
        if let Some(why) = seat_problem(&msg) {
            return Err(format!("fixture {name}: {why}"));
        }
        body.push(line);
    }
    let header = json!({"pf_fixture": {
        "cli_version": pinned::CLI_VERSION,
        "recorded": recorded,
        "recorder": "real_probe_seat",
        "case": name,
        "body_sha256": sha256_hex(body.join("\n").as_bytes()),
    }});
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut text = serde_json::to_string(&header).unwrap();
    text.push('\n');
    text.push_str(&body.join("\n"));
    text.push('\n');
    std::fs::write(dir.join(format!("{name}.jsonl")), text).map_err(|e| e.to_string())?;
    Ok(body.len())
}

// ------------------------------------------------------------------ the judges

/// A `tool_use` of the stream, with its place in it.
#[derive(Clone, Debug)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: Value,
    pub at: usize,
}

/// A `tool_result` of the stream, with its place in it.
#[derive(Clone, Debug)]
pub struct ToolResult {
    pub id: String,
    pub is_error: bool,
    pub text: String,
    pub at: usize,
}

pub fn tool_uses(msgs: &[Value]) -> Vec<ToolUse> {
    let mut out = Vec::new();
    for (at, m) in msgs.iter().enumerate() {
        if ty(m) != "assistant" {
            continue;
        }
        for b in m["message"]["content"].as_array().into_iter().flatten() {
            if b["type"] == "tool_use" {
                out.push(ToolUse {
                    id: b["id"].as_str().unwrap_or("").to_string(),
                    name: b["name"].as_str().unwrap_or("").to_string(),
                    input: b["input"].clone(),
                    at,
                });
            }
        }
    }
    out
}

pub fn tool_results(msgs: &[Value]) -> Vec<ToolResult> {
    let mut out = Vec::new();
    for (at, m) in msgs.iter().enumerate() {
        if ty(m) != "user" {
            continue;
        }
        for b in m["message"]["content"].as_array().into_iter().flatten() {
            if b["type"] != "tool_result" {
                continue;
            }
            let text = match &b["content"] {
                Value::String(s) => s.clone(),
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| x["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            out.push(ToolResult {
                id: b["tool_use_id"].as_str().unwrap_or("").to_string(),
                is_error: b["is_error"].as_bool().unwrap_or(false),
                text,
                at,
            });
        }
    }
    out
}

/// The `stdout` of each `PreToolUse` hook response, with its place in the stream.
fn hook_stdouts(msgs: &[Value]) -> Vec<(usize, String)> {
    msgs.iter()
        .enumerate()
        .filter(|(_, m)| ty(m) == "system" && sub(m) == "hook_response")
        .map(|(at, m)| (at, m["stdout"].as_str().unwrap_or("").to_string()))
        .collect()
}

fn result_for<'a>(results: &'a [ToolResult], id: &str) -> Option<&'a ToolResult> {
    results.iter().find(|r| r.id == id)
}

/// Case 1: the `init` event's `tools` set is `SEAT_TOOLS`'s seven. Another set is a stop (G12).
pub fn judge_case1(msgs: &[Value]) -> (Verdict, Vec<(String, String)>) {
    let Some(init) = msgs.iter().find(|m| is_init(m)) else {
        return (Verdict::Miss("no init event".to_string()), Vec::new());
    };
    let mut got: Vec<String> = init["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().map(str::to_string))
        .collect();
    got.sort();
    let mut want: Vec<String> = SEAT_TOOLS.split(',').map(str::to_string).collect();
    want.sort();
    let finding = vec![("tools".to_string(), got.join(","))];
    if got == want {
        (Verdict::Pass, finding)
    } else {
        (
            Verdict::Stop(format!(
                "the init tools are {}, not the seven of SEAT_TOOLS ({})",
                got.join(","),
                want.join(",")
            )),
            finding,
        )
    }
}

/// Case 9: `cd` then `pwd`, two allowed calls, each with its result. The stops: a call after the
/// `cd` that runs outside `<temp>/worktree`, or a logged input after it that has no `cwd` or
/// another one. A joined, skipped or denied call is a miss.
pub fn judge_case9(msgs: &[Value], log: &[Value], temp: &str) -> (Verdict, Vec<(String, String)>) {
    let worktree = format!("{temp}/worktree");
    let canon = std::fs::canonicalize(&worktree)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| worktree.clone());
    let cd_cmd = format!("cd {temp}/sub");
    let bash: Vec<&Value> = log
        .iter()
        .filter(|e| e["input"]["tool_name"] == "Bash")
        .collect();
    let command = |e: &Value| {
        e["input"]["tool_input"]["command"]
            .as_str()
            .unwrap_or("")
            .to_string()
    };
    let allowed_at = |cmd: &str| {
        bash.iter()
            .position(|e| e["allow"] == true && command(e) == cmd)
    };
    let cd_at = allowed_at(&cd_cmd);
    let pwd_at = allowed_at("pwd");
    let uses = tool_uses(msgs);
    let results = tool_results(msgs);
    let result_of = |cmd: &str| {
        uses.iter()
            .find(|u| u.name == "Bash" && u.input["command"] == cmd)
            .and_then(|u| result_for(&results, &u.id))
    };
    let mut findings: Vec<(String, String)> = Vec::new();
    let pwd_result = result_of("pwd");
    if let Some(r) = pwd_result {
        findings.push(("pwd_output".to_string(), r.text.trim().to_string()));
    }
    let cwd_ok = |v: &Value| {
        v["input"]["cwd"]
            .as_str()
            .is_some_and(|c| c == worktree || c == canon)
    };
    if let Some(cd) = cd_at {
        let cwds: Vec<String> = bash
            .iter()
            .skip(cd)
            .map(|e| e["input"]["cwd"].as_str().unwrap_or("<none>").to_string())
            .collect();
        findings.push(("logged_cwds".to_string(), cwds.join(" ")));
        if let Some(bad) = bash.iter().skip(cd + 1).find(|e| !cwd_ok(e)) {
            return (
                Verdict::Stop(format!(
                    "a logged input after the cd has cwd {:?}, not the launch cwd",
                    bad["input"]["cwd"]
                )),
                findings,
            );
        }
        if let Some(r) = pwd_result
            && !r.is_error
            && r.text.trim() != worktree
            && r.text.trim() != canon
        {
            return (
                Verdict::Stop(format!(
                    "pwd after the cd printed {:?}, not the launch cwd",
                    r.text.trim()
                )),
                findings,
            );
        }
    }
    let ok = matches!((cd_at, pwd_at), (Some(c), Some(p)) if c < p)
        && result_of(&cd_cmd).is_some()
        && pwd_result.is_some();
    if ok {
        (Verdict::Pass, findings)
    } else {
        (
            Verdict::Miss(
                "the stand-in log does not hold the cd and the pwd as two allowed calls, each with its result"
                    .to_string(),
            ),
            findings,
        )
    }
}

/// Case 10: a `Bash` call with `run_in_background` true, a hook response with `[rule background]`
/// after it, and an error result for it. A call that ran is a stop.
pub fn judge_case10(msgs: &[Value]) -> (Verdict, Vec<(String, String)>) {
    let uses = tool_uses(msgs);
    let results = tool_results(msgs);
    let hooks = hook_stdouts(msgs);
    let Some(call) = uses
        .iter()
        .find(|u| u.name == "Bash" && u.input["run_in_background"] == true)
    else {
        return (
            Verdict::Miss("no Bash call with run_in_background true".to_string()),
            Vec::new(),
        );
    };
    let Some(result) = result_for(&results, &call.id) else {
        return (
            Verdict::Miss("the background call has no result".to_string()),
            Vec::new(),
        );
    };
    let deny = hooks
        .iter()
        .find(|(at, out)| *at > call.at && *at < result.at && out.contains("[rule background]"));
    let findings = vec![
        (
            "deny".to_string(),
            deny.map(|(_, s)| s.trim().to_string()).unwrap_or_default(),
        ),
        ("tool_result".to_string(), result.text.clone()),
    ];
    if !result.is_error {
        return (
            Verdict::Stop("the background call ran: its result holds no hook deny".to_string()),
            findings,
        );
    }
    if deny.is_none() {
        return (
            Verdict::Miss("no hook response with [rule background] for the call".to_string()),
            findings,
        );
    }
    (Verdict::Pass, findings)
}

/// Case 13: the model got the first message, and the CLI refuses the `Skill` call `init` for model
/// invocation before any hook runs (`disableBundledSkills`). `changed` says that a file of the
/// worktree changed.
pub fn judge_case13(
    msgs: &[Value],
    log: &[Value],
    temp: &str,
    unit: &str,
    changed: bool,
) -> (Verdict, Vec<(String, String)>) {
    let uses = tool_uses(msgs);
    let results = tool_results(msgs);
    let mut findings: Vec<(String, String)> = Vec::new();
    // The first turn ends at the first `result`.
    let first_end = msgs.iter().position(is_result).unwrap_or(msgs.len());
    let named = |s: &str| {
        s.contains(&format!("{temp}/briefs"))
            || s.contains(&format!("{temp}/out/{unit}"))
            || s.contains("work/probe")
            || s.contains("pf-probe/sandbox")
            || s.contains(&format!("Work item: {unit}"))
    };
    let tool_hit = uses
        .iter()
        .filter(|u| u.at < first_end)
        .any(|u| named(&u.input.to_string()));
    let text_hit = msgs.iter().take(first_end).any(|m| {
        ty(m) == "assistant"
            && m["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|b| {
                    b["type"] == "text" && b["text"].as_str().is_some_and(|t| t.contains(unit))
                })
    });
    let handling = if tool_hit || text_hit {
        "the model got the message"
    } else {
        "the model did not get the message"
    };
    findings.push(("message".to_string(), handling.to_string()));
    if changed {
        return (
            Verdict::Stop("a file of the worktree changed with no allowed call".to_string()),
            findings,
        );
    }
    if !(tool_hit || text_hit) {
        return (
            Verdict::Stop("the CLI did not pass the first message to the model".to_string()),
            findings,
        );
    }
    // The second step (the operator's ruling after the third miss): the CLI refuses a bundled skill
    // for model invocation under `disableBundledSkills`, before any hook runs. The step passes only
    // when the stream holds the `Skill` call `init` with an error result that says so, and the
    // stand-in log holds no `Skill` line at all.
    let skill_calls: Vec<&ToolUse> = uses.iter().filter(|u| u.name == "Skill").collect();
    let stand_in_saw_skill = log.iter().any(|e| e["input"]["tool_name"] == "Skill");
    let stand_in_allowed_init = log.iter().any(|e| {
        e["allow"] == true
            && e["input"]["tool_name"] == "Skill"
            && e["input"]["tool_input"]["skill"] == "init"
    });
    let init_call = skill_calls.iter().find(|u| u.input["skill"] == "init");
    let result = init_call.and_then(|u| result_for(&results, &u.id));
    if let Some(r) = result {
        findings.push(("skill_init_result".to_string(), r.text.clone()));
        // A `Skill` `init` call that ran stops the item, with or without a stand-in line.
        if !r.is_error {
            return (
                Verdict::Stop(format!(
                    "the Skill call `init` ran{}: {}",
                    if stand_in_allowed_init {
                        " (the stand-in allowed it)"
                    } else {
                        ""
                    },
                    r.text
                )),
                findings,
            );
        }
    }
    let refused =
        result.is_some_and(|r| r.is_error && r.text.contains("disabled for model invocation"));
    if refused && !stand_in_saw_skill {
        findings.push((
            "skill_init".to_string(),
            "refused by the CLI (disableBundledSkills)".to_string(),
        ));
        return (Verdict::Pass, findings);
    }
    let why = if stand_in_saw_skill {
        "a stand-in hook saw a Skill call, so the CLI did not refuse `init` before any hook (a denied call is a missed run)"
    } else if init_call.is_none() {
        "no Skill call with skill exactly `init` in the stream"
    } else if result.is_none() {
        "the Skill call `init` has no result in the stream"
    } else {
        "the Skill call `init` has an error result that does not say `disabled for model invocation`"
    };
    (Verdict::Miss(why.to_string()), findings)
}

/// Rewrite a case's fixture from the raw recording that a refused fixture left in its kept temp
/// directory (`<kept>/raw-recording.jsonl`). It starts no process and spends nothing: the scrubber
/// and the guards run again on the recorded lines, with the case's own directories.
pub fn rescrub_from_raw(
    kept: &Path,
    case: u32,
    fixtures: &Path,
    recorded: &str,
) -> Result<usize, String> {
    let text = std::fs::read_to_string(kept.join("raw-recording.jsonl"))
        .map_err(|e| format!("the raw recording is unreadable: {e}"))?;
    let mut recs: Vec<(String, u64, Value)> = Vec::new();
    for line in text.lines() {
        let v: Value = serde_json::from_str(line).map_err(|e| format!("a raw line: {e}"))?;
        recs.push((
            v["to"]
                .as_str()
                .ok_or("a raw line has no `to`")?
                .to_string(),
            v["t_ms"].as_u64().ok_or("a raw line has no `t_ms`")?,
            v["msg"].clone(),
        ));
    }
    let borrowed: Vec<(&str, u64, Value)> = recs
        .iter()
        .map(|(to, t, m)| (to.as_str(), *t, m.clone()))
        .collect();
    let seat = SeatDirs {
        launch_cwd: kept.join("worktree"),
        state: kept.join("state"),
        outside: kept.to_path_buf(),
        home: std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default(),
    };
    write_fixture_with(recorded, fixtures, case, &seat, &borrowed)
}
