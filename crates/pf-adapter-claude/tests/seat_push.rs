//! AC-15: the push watch through `ClaudeSeat`'s reader. Local bare remotes, a shell stub as the CLI,
//! recorded-shape `Bash` lines. The stub answers the n-th stdin line with `<ctrl>/turn-<n>`.

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::hosts::{Dirs, Guard, TestHosts};
use pf_adapter_claude::seat::{ClaudeSeat, SeatConfig};
use pf_engine::admission::PushOutcome;
use pf_engine::port::agent::{AgentPort, LaunchPlan, SessionEvent, SessionRef, SessionState};
use pf_engine::port::host::{HostError, HostHandle, HostLaunch, Rebind, SessionHosts};
use serde_json::{Value, json};
use std::process::Command;

/// The test host service, with the positions the real one keeps.
struct PosHosts {
    inner: Arc<TestHosts>,
    positions: Mutex<BTreeMap<String, Value>>,
}

impl SessionHosts for PosHosts {
    fn launch(&self, launch: HostLaunch) -> Result<HostHandle, HostError> {
        self.inner.launch(launch)
    }
    fn rebind(&self, unit: &str) -> Rebind {
        self.inner.rebind(unit)
    }
    fn launched_record(&self, unit: &str) -> Result<Option<Value>, HostError> {
        self.inner.launched_record(unit)
    }
    fn position(&self, unit: &str) -> Result<Option<Value>, HostError> {
        Ok(self.positions.lock().unwrap().get(unit).cloned())
    }
    fn save_position(&self, unit: &str, position: Value) -> Result<(), HostError> {
        self.positions
            .lock()
            .unwrap()
            .insert(unit.to_string(), position);
        Ok(())
    }
}

const STUB: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.319 (Claude Code)"; exit 0; fi
D='@CTRL@'
printf '%s\n' "$@" > "$D/argv"
[ -f "$D/mode" ] && [ "$(cat "$D/mode")" = printkey ] && { echo "KEY=$PF_SESSION_KEY"; i=0; while [ $i -lt 40 ]; do echo "filler line number $i of the output of the stub"; i=$((i+1)); done; exit 3; }
n=0
while read -r line; do
  n=$((n+1))
  echo "$line" >> "$D/stdin"
  [ -f "$D/turn-$n" ] && cat "$D/turn-$n"
done
"#;

struct Rig {
    _tmp: tempfile::TempDir,
    _dirs: Dirs,
    _guard: Guard,
    hosts: Arc<PosHosts>,
    ctrl: PathBuf,
    stub: PathBuf,
    worktree: PathBuf,
    run_dir: PathBuf,
    clock: Arc<AtomicU64>,
}

fn rig(work: Option<&Path>) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = tmp.path().join("ctrl");
    let worktree = work.map_or_else(|| tmp.path().join("worktree"), Path::to_path_buf);
    let run_dir = tmp.path().join("run");
    for d in [&ctrl, &worktree, &run_dir] {
        std::fs::create_dir_all(d).unwrap();
    }
    let stub = tmp.path().join("claude-stub");
    std::fs::write(&stub, STUB.replace("@CTRL@", &ctrl.display().to_string())).unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let dirs = Dirs::new();
    let inner = TestHosts::new(&dirs);
    Rig {
        _tmp: tmp,
        _dirs: dirs,
        _guard: Guard(inner.clone()),
        hosts: Arc::new(PosHosts {
            inner,
            positions: Mutex::new(BTreeMap::new()),
        }),
        ctrl,
        stub,
        worktree,
        run_dir,
        clock: Arc::new(AtomicU64::new(1_000_000)),
    }
}

const KEY: &str = "plain-session-key-0123456789abcdef-not-hex-zz";

impl Rig {
    fn adapter(&self, first_turn: u64) -> ClaudeSeat {
        let mut cfg = SeatConfig::new(self.run_dir.join("share"));
        cfg.claude_bin_override = Some(self.stub.clone());
        cfg.inherited_env = BTreeMap::from([("PATH".to_string(), std::env::var("PATH").unwrap())]);
        cfg.first_turn_seconds = first_turn;
        let c = self.clock.clone();
        cfg.clock_ms = Arc::new(move || c.load(Ordering::SeqCst));
        ClaudeSeat::new(cfg, self.hosts.clone())
    }

    fn plan(&self, extra: &[(&str, &str)]) -> LaunchPlan {
        let mut settings = BTreeMap::new();
        for (k, v) in [
            ("cwd", self.worktree.display().to_string()),
            ("run_dir", self.run_dir.display().to_string()),
            ("max_budget_cents", "1000".to_string()),
            ("env.PF_HOOK_CMD", "'/bin/true' hook".to_string()),
            ("env.PF_SESSION_KEY", KEY.to_string()),
            ("message", "hello".to_string()),
        ] {
            settings.insert(k.to_string(), v);
        }
        for (k, v) in extra {
            settings.insert(k.to_string(), v.to_string());
        }
        LaunchPlan {
            run_id: "r1".into(),
            unit_id: "u1".into(),
            stage: "s".into(),
            role: "worker".into(),
            model: "haiku".into(),
            runtime: "claude-code".into(),
            attempt: 1,
            settings,
        }
    }

    fn turn(&self, n: u32, lines: &[Value]) {
        let text: String = lines.iter().map(|v| v.to_string() + "\n").collect();
        std::fs::write(self.ctrl.join(format!("turn-{n}")), text).unwrap();
    }
}

fn until(mut cond: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn init_line() -> Value {
    json!({
        "type": "system", "subtype": "init", "session_id": "s1",
        "tools": ["Bash", "Read", "Edit", "Write", "Glob", "Grep", "Skill"],
        "mcp_servers": [], "skills": [], "plugins": [], "slash_commands": [], "agents": [],
        "apiKeySource": "none", "claude_code_version": "2.1.319",
        "permissionMode": "bypassPermissions", "model": "m", "cwd": "/x",
    })
}

fn result_line() -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "total_cost_usd": 0.001,
           "stop_reason": "end_turn", "duration_ms": 5, "usage": {}, "modelUsage": {}})
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Path, file: &str) {
    std::fs::write(dir.join(file), file).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-m", file]);
}

/// A bare remote with `main`, a clone of it with the branches `topic`, `other` and `work/u1`
/// (each holding one more commit than `main`), left on `topic`. None of them is pushed.
fn scratch_repo(root: &Path) -> (PathBuf, PathBuf) {
    let remote = root.join("remote.git");
    let work = root.join("clone");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "-b", "main"]);
    git(root, &["clone", remote.to_str().unwrap(), "clone"]);
    git(&work, &["checkout", "-b", "main"]);
    commit(&work, "a.txt");
    git(&work, &["push", "-u", "origin", "main"]);
    git(&work, &["checkout", "-b", "other"]);
    commit(&work, "o.txt");
    git(&work, &["checkout", "-b", "work/u1", "main"]);
    commit(&work, "w.txt");
    git(&work, &["checkout", "-b", "topic", "main"]);
    commit(&work, "b.txt");
    (remote, work)
}

/// How a `Bash` call ended, in the shape of the recorded stream.
enum Ended {
    Ok,
    Error(&'static str),
    Interrupted,
    NeverRan,
}

struct Pushing {
    rig: Rig,
    seat: ClaudeSeat,
    session: SessionRef,
    next_turn: u32,
}

fn start(root: &Path, remote_dir_work: &Path) -> Pushing {
    let _ = root;
    let rig = rig(Some(remote_dir_work));
    rig.turn(1, &[init_line(), result_line()]);
    let seat = rig.adapter(10);
    let plan = rig.plan(&[
        ("push_dir", remote_dir_work.to_str().unwrap()),
        ("push_branch", "topic"),
        ("default_branch", "main"),
        ("remote", "origin"),
        ("repo", "acme/widgets"),
    ]);
    let session = seat.launch(&plan).unwrap();
    assert!(until(
        || seat.status(&session).unwrap().state == SessionState::Idle
    ));
    Pushing {
        rig,
        seat,
        session,
        next_turn: 2,
    }
}

impl Pushing {
    /// One turn with one `Bash` call, then its end. Returns the events of the turn.
    fn bash(&mut self, command: &str, ended: Ended) -> Vec<SessionEvent> {
        let id = format!("toolu_{}", self.next_turn);
        let call = json!({"type": "assistant", "parent_tool_use_id": null,
            "message": {"role": "assistant", "content": [
                {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}});
        let block = |text: &str, is_error: bool| json!({"type": "tool_result", "tool_use_id": id, "is_error": is_error, "content": text});
        let user = |block: Value, meta: Value, result: Value| {
            json!({"type": "user", "parent_tool_use_id": null,
                "message": {"role": "user", "content": [block]},
                "tool_result_meta": meta, "tool_use_result": result})
        };
        let reply = match ended {
            Ended::Ok => user(
                block("To remote.git\n   1111111..2222222  x -> x", false),
                json!([{"id": id}]),
                json!({"interrupted": false, "stdout": "ok", "stderr": ""}),
            ),
            Ended::Error(text) => user(
                block(text, true),
                json!([{"id": id}]),
                json!(format!("Error: {text}")),
            ),
            Ended::Interrupted => user(
                block("", false),
                json!([{"id": id}]),
                json!({"interrupted": true, "stdout": "", "stderr": ""}),
            ),
            Ended::NeverRan => user(
                block("a seat may not do that [rule x]", true),
                json!([{"id": id, "non_execution_kind": "permission-rule"}]),
                json!("Error: a seat may not do that"),
            ),
        };
        self.rig
            .turn(self.next_turn, &[init_line(), call, reply, result_line()]);
        self.next_turn += 1;
        self.seat.deliver(&self.session, "go").unwrap();
        let mut events = Vec::new();
        let ok = until(|| {
            events.extend(self.seat.drain_events(&self.session).unwrap());
            self.seat.status(&self.session).unwrap().state == SessionState::Idle
        });
        assert!(
            ok,
            "the turn did not end: {:?}; log: {}",
            self.seat.status(&self.session).map(|s| s.state),
            log_text(&self.seat, &self.session)
        );
        events.extend(self.seat.drain_events(&self.session).unwrap());
        self.seat.stop(&self.session).ok();
        events
    }
}

type PushLine = (String, String, PushOutcome);

fn pushes(events: &[SessionEvent]) -> Vec<PushLine> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Push {
                branch,
                sha,
                outcome,
                repo,
                ..
            } => {
                assert_eq!(repo, "acme/widgets");
                Some((branch.clone(), sha.clone(), outcome.clone()))
            }
            _ => None,
        })
        .collect()
}

fn moved(events: &[SessionEvent]) -> Vec<(String, String, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::DefaultBranchMoved {
                branch,
                before,
                after,
                ..
            } => Some((branch.clone(), before.clone(), after.clone())),
            _ => None,
        })
        .collect()
}

/// The seat's unread push, as `ossify`'s close writes it.
const UNREAD: &str = r#"git -C "$wt" push -u origin "$b""#;

#[test]
fn a_named_push_with_a_plain_result_gives_one_push_pushed() {
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let sha = git(&work, &["rev-parse", "work/u1"]);
    let mut p = start(dir.path(), &work);
    let got = pushes(&p.bash("git push origin work/u1", Ended::Ok));
    assert_eq!(got, vec![("work/u1".to_string(), sha, PushOutcome::Pushed)]);
}

#[test]
fn an_error_result_gives_the_exit_code_it_names_or_one() {
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let mut p = start(dir.path(), &work);
    let got = pushes(&p.bash(
        "git push origin work/u1",
        Ended::Error("Exit code 128\nfatal: unable to access the remote"),
    ));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].2, PushOutcome::Failed("exit code 128".to_string()));
    // A fresh seat for the second call: `stop` ended the first.
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let mut p = start(dir.path(), &work);
    let got = pushes(&p.bash("git push origin work/u1", Ended::Error("rejected, no code")));
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].2, PushOutcome::Failed("exit code 1".to_string()));
}

#[test]
fn an_interrupted_call_gives_the_not_reported_failure() {
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let mut p = start(dir.path(), &work);
    let got = pushes(&p.bash("git push origin work/u1", Ended::Interrupted));
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        matches!(&got[0].2, PushOutcome::Failed(why) if why.contains("not reported")),
        "{got:?}"
    );
}

#[test]
fn a_call_that_never_ran_gives_no_event() {
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let mut p = start(dir.path(), &work);
    let events = p.bash("git push origin work/u1", Ended::NeverRan);
    assert!(pushes(&events).is_empty(), "{events:?}");
    assert!(moved(&events).is_empty());
}

#[test]
fn an_unread_target_gives_the_moved_refs_then_push_branch_last() {
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let topic = git(&work, &["rev-parse", "topic"]);
    let other = git(&work, &["rev-parse", "other"]);
    let mut p = start(dir.path(), &work);
    // Only `other` moves. `topic` is not pushed, yet `push_branch` closes the call.
    git(&work, &["push", "origin", "other"]);
    let got = pushes(&p.bash(UNREAD, Ended::Ok));
    assert_eq!(
        got,
        vec![
            ("other".to_string(), other, PushOutcome::Pushed),
            ("topic".to_string(), topic, PushOutcome::Pushed),
        ]
    );
}

#[test]
fn the_seats_own_push_to_main_gives_default_branch_moved() {
    let dir = tempfile::tempdir().unwrap();
    let (remote, work) = scratch_repo(dir.path());
    let mut p = start(dir.path(), &work);
    let before = git(&remote, &["rev-parse", "main"]);
    git(&work, &["push", "origin", "topic:main"]);
    let after = git(&remote, &["rev-parse", "main"]);
    let events = p.bash(UNREAD, Ended::Ok);
    assert_eq!(moved(&events), vec![("main".to_string(), before, after)]);
}

#[test]
fn a_command_longer_than_the_decoders_cap_is_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let sha = git(&work, &["rev-parse", "work/u1"]);
    let mut p = start(dir.path(), &work);
    let long = format!("echo {}; git push origin work/u1", "x".repeat(40_000));
    let got = pushes(&p.bash(&long, Ended::Ok));
    assert_eq!(got, vec![("work/u1".to_string(), sha, PushOutcome::Pushed)]);
}

fn push_ids(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Push { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_restart_in_a_turn_does_not_measure_a_read_push_again() {
    let dir = tempfile::tempdir().unwrap();
    let (_remote, work) = scratch_repo(dir.path());
    let topic = git(&work, &["rev-parse", "topic"]);
    let other = git(&work, &["rev-parse", "other"]);
    let p = start(dir.path(), &work);
    p.seat.drain_events(&p.session).unwrap();
    let call = |id: &str| {
        [
            json!({"type": "assistant", "parent_tool_use_id": null,
                "message": {"role": "assistant", "content": [
                    {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": UNREAD}}]}}),
            json!({"type": "user", "parent_tool_use_id": null,
                "message": {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": id, "is_error": false, "content": "ok"}]},
                "tool_result_meta": [{"id": id}],
                "tool_use_result": {"interrupted": false, "stdout": "ok", "stderr": ""}}),
        ]
    };
    // Turn 2 makes one call and stays open. The stub's third line makes a second call and ends it.
    let [use_a, result_a] = call("toolu_a");
    p.rig.turn(2, &[init_line(), use_a, result_a]);
    let [use_b, result_b] = call("toolu_b");
    p.rig.turn(3, &[use_b, result_b, result_line()]);
    p.seat.deliver(&p.session, "go").unwrap();
    let mut before = Vec::new();
    assert!(until(|| {
        before.extend(p.seat.drain_events(&p.session).unwrap());
        !before.iter().all(|e| *e == SessionEvent::Activity)
    }));
    // The next drain acknowledges the handed events.
    p.seat.drain_events(&p.session).unwrap();
    assert_eq!(
        pushes(&before),
        vec![("topic".to_string(), topic.clone(), PushOutcome::Pushed)]
    );
    // `other` moves while the controller is down. The next call of the seat must report it.
    git(&work, &["push", "origin", "other"]);
    let second = p.rig.adapter(10);
    second.rebind(&p.session).unwrap();
    second.drain_events(&p.session).unwrap();
    second.interrupt(&p.session).unwrap();
    let mut after = Vec::new();
    assert!(until(|| {
        after.extend(second.drain_events(&p.session).unwrap());
        second.status(&p.session).unwrap().state == SessionState::Idle
    }));
    after.extend(second.drain_events(&p.session).unwrap());
    assert_eq!(
        pushes(&after),
        vec![
            ("other".to_string(), other, PushOutcome::Pushed),
            ("topic".to_string(), topic, PushOutcome::Pushed),
        ]
    );
    let first_ids = push_ids(&before);
    assert!(push_ids(&after).iter().all(|id| !first_ids.contains(id)));
    second.stop(&p.session).unwrap();
}

fn log_text(seat: &ClaudeSeat, s: &SessionRef) -> String {
    std::fs::read_to_string(seat.log_file(s).unwrap()).unwrap_or_default()
}
