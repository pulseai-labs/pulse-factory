//! AC-14: `ClaudeSeat` over a test host service (`pf_host`'s detached launcher), with a shell stub
//! as the CLI. The stub reads stdin, records every line, and answers the n-th line with the
//! contents of `<ctrl>/turn-<n>` (nothing when the file is absent). No real CLI starts.

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::hosts::{Dirs, Guard, TestHosts};
use pf_adapter_claude::seat::{ClaudeSeat, SeatConfig};
use pf_engine::port::agent::{
    AgentError, AgentPort, LaunchPlan, RebindOutcome, RuleSet, SessionEvent, SessionRef,
    SessionState,
};
use pf_engine::port::host::{
    HostError, HostHandle, HostLaunch, HostTransport, Rebind, SessionHosts,
};
use pf_engine::status::REDACTED;
use serde_json::{Value, json};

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
[ -f "$D/mode" ] && [ "$(cat "$D/mode")" = printkey ] && { i=0; while [ $i -lt 40 ]; do echo "filler line number $i of the output of the stub"; i=$((i+1)); done; echo "the seat key is $PF_SESSION_KEY"; exit 3; }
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

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let ctrl = tmp.path().join("ctrl");
    let worktree = tmp.path().join("worktree");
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

    fn plan(&self) -> LaunchPlan {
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

    fn stdin(&self) -> Vec<Value> {
        std::fs::read_to_string(self.ctrl.join("stdin"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn launched(&self) -> Vec<HostLaunch> {
        self.hosts.inner.launched.lock().unwrap().clone()
    }

    fn started(&self) -> usize {
        self.hosts.inner.starts.load(Ordering::SeqCst)
    }

    fn unit_gone(&self, unit: &str) -> bool {
        until(|| !self.hosts.inner.is_live(unit))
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

fn result_line(total: f64) -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "total_cost_usd": total,
           "stop_reason": "end_turn", "duration_ms": 5, "usage": {}, "modelUsage": {}})
}

fn status_is(seat: &ClaudeSeat, s: &SessionRef, state: SessionState) -> bool {
    until(|| seat.status(s).unwrap().state == state)
}

fn log_text(seat: &ClaudeSeat, s: &SessionRef) -> String {
    std::fs::read_to_string(seat.log_file(s).unwrap()).unwrap_or_default()
}

#[test]
fn a_passing_init_reaches_the_first_turn_and_a_result_makes_it_idle() {
    let r = rig();
    r.turn(1, &[init_line(), result_line(0.002)]);
    let seat = r.adapter(10);
    let s = seat.launch(&r.plan()).unwrap();
    let launch = &r.launched()[0];
    assert!(matches!(launch.transport, HostTransport::Pipes));
    assert_eq!(launch.resume, json!({"kind": "none"}));
    assert_eq!(launch.session_kind, "seat");
    assert_eq!(launch.session_key, "r1/u1");
    assert_eq!(
        launch.runtime["delivered"],
        json!({"plugins": [], "skills": []})
    );
    assert_eq!(launch.runtime["id"], "claude-code");
    assert!(launch.secrets.contains_key("PF_SESSION_KEY"));
    assert!(!launch.env.contains_key("PF_SESSION_KEY"));
    assert!(launch.argv.iter().any(|a| a == "--setting-sources="));
    // The first message was written to stdin, as a stream-json user message.
    assert!(until(|| r.stdin().len() == 1));
    assert_eq!(r.stdin()[0]["message"]["content"], "hello");
    assert!(status_is(&seat, &s, SessionState::Idle));
    let st = seat.status(&s).unwrap();
    assert!(st.turn_ended && st.first_turn_started);
    assert!(seat.process_id(&s).is_some());
    assert!(seat.is_alive(&s).unwrap());
    assert_eq!(seat.usage(&s).unwrap().cost_micros, 2000);
    seat.stop(&s).unwrap();
}

#[test]
fn an_init_that_differs_fails_the_launch_with_the_field_named_and_leaves_no_process() {
    let r = rig();
    let mut init = init_line();
    init["tools"].as_array_mut().unwrap().push(json!("Agent"));
    r.turn(1, &[init, result_line(0.001)]);
    let err = r.adapter(10).launch(&r.plan()).unwrap_err();
    assert!(matches!(err, AgentError::Refused(_)), "{err:?}");
    assert!(err.to_string().contains("Agent"), "{err}");
    let unit = r.hosts.inner.units.lock().unwrap()[0].clone();
    assert!(r.unit_gone(&unit), "the host and its group are gone");
}

#[test]
fn a_silent_cli_fails_with_no_first_turn() {
    let r = rig();
    let err = r.adapter(1).launch(&r.plan()).unwrap_err();
    assert!(
        err.to_string().contains("no first turn in 1 s; output:"),
        "{err}"
    );
    let unit = r.hosts.inner.units.lock().unwrap()[0].clone();
    assert!(r.unit_gone(&unit));
}

#[test]
fn a_cli_that_prints_the_key_and_exits_gives_a_cut_redacted_reason() {
    let r = rig();
    std::fs::write(r.ctrl.join("mode"), "printkey").unwrap();
    let err = r.adapter(10).launch(&r.plan()).unwrap_err();
    let AgentError::Failed(why) = &err else {
        panic!("{err:?}")
    };
    assert!(
        why.contains("the CLI exited with 3 before a first turn; output:"),
        "{why}"
    );
    assert!(!why.contains(KEY), "{why}");
    // The key's line is in the tail, and it came out redacted.
    assert!(
        why.contains(&format!("the seat key is {REDACTED}")),
        "{why}"
    );
    let tail = why.split("output: ").nth(1).unwrap();
    assert!(tail.chars().count() <= 450, "{}", tail.chars().count());
    // The engine adds "launch failed: " and cuts at 500 characters.
    assert!(
        why.chars().count() + "launch failed: ".len() <= 500,
        "{}",
        why.chars().count()
    );
}

#[test]
fn deliver_interrupt_and_usage() {
    let r = rig();
    r.turn(1, &[init_line(), result_line(0.002)]);
    r.turn(3, &[init_line(), result_line(0.005)]);
    let seat = r.adapter(10);
    let s = seat.launch(&r.plan()).unwrap();
    assert!(status_is(&seat, &s, SessionState::Idle));
    // `deliver` on the idle seat writes one user message; the seat is working (turn 2 is silent).
    seat.deliver(&s, "second").unwrap();
    assert!(until(|| r.stdin().len() == 2));
    assert_eq!(r.stdin()[1]["type"], "user");
    assert_eq!(r.stdin()[1]["message"]["content"], "second");
    assert_eq!(seat.status(&s).unwrap().state, SessionState::Working);
    // `deliver` on a working seat is `Failed` and writes nothing.
    let err = seat.deliver(&s, "third").unwrap_err();
    assert!(matches!(err, AgentError::Failed(_)), "{err:?}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(r.stdin().len(), 2);
    // `interrupt` writes one interrupt control request; line 3 makes the stub end the turn.
    seat.interrupt(&s).unwrap();
    assert!(until(|| r.stdin().len() == 3));
    let ctl = &r.stdin()[2];
    assert_eq!(ctl["type"], "control_request");
    assert_eq!(ctl["request"]["subtype"], "interrupt");
    assert!(status_is(&seat, &s, SessionState::Idle));
    // On an idle seat, `interrupt` does nothing.
    seat.interrupt(&s).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(r.stdin().len(), 3);
    // The usage is the sum of both turns' usage.
    assert_eq!(seat.usage(&s).unwrap().cost_micros, 5000);
    seat.stop(&s).unwrap();
}

#[test]
fn an_error_result_ends_the_turn_and_the_log_names_its_subtype() {
    let r = rig();
    let mut res = result_line(0.01);
    res["subtype"] = json!("error_max_budget_usd");
    res["is_error"] = json!(true);
    r.turn(1, &[init_line(), res]);
    let seat = r.adapter(10);
    let s = seat.launch(&r.plan()).unwrap();
    assert!(status_is(&seat, &s, SessionState::Idle));
    assert!(seat.status(&s).unwrap().turn_ended);
    assert!(until(
        || log_text(&seat, &s).contains("error_max_budget_usd")
    ));
    seat.stop(&s).unwrap();
}

#[test]
fn inbound_requests_get_a_deny_or_an_error_and_never_an_allow() {
    let r = rig();
    let req = |id: &str, sub: &str, tool: &str, input: Value| {
        json!({"type": "control_request", "request_id": id,
               "request": {"subtype": sub, "tool_name": tool, "input": input}})
    };
    r.turn(
        1,
        &[
            init_line(),
            req("r1", "can_use_tool", "Bash", json!({"command": "ls"})),
            req(
                "r2",
                "can_use_tool",
                "AskUserQuestion",
                json!({"questions": []}),
            ),
            req("r3", "hook_callback", "", json!({})),
            result_line(0.001),
        ],
    );
    let seat = r.adapter(10);
    let s = seat.launch(&r.plan()).unwrap();
    assert!(status_is(&seat, &s, SessionState::Idle));
    assert!(until(|| r.stdin().len() == 4), "{:?}", r.stdin());
    std::thread::sleep(Duration::from_millis(300));
    seat.status(&s).unwrap();
    let lines = r.stdin();
    assert_eq!(lines.len(), 4, "each request is answered once: {lines:?}");
    let answer = |id: &str| -> &Value {
        lines
            .iter()
            .find(|l| l["response"]["request_id"] == id)
            .unwrap_or_else(|| panic!("no answer to {id}"))
    };
    for id in ["r1", "r2"] {
        let a = answer(id);
        assert_eq!(a["type"], "control_response");
        assert_eq!(a["response"]["subtype"], "success");
        assert_eq!(a["response"]["response"]["behavior"], "deny", "{id}");
    }
    assert_eq!(answer("r3")["response"]["subtype"], "error");
    assert!(!lines.iter().any(|l| l.to_string().contains("allow")));
    seat.stop(&s).unwrap();
}

#[test]
fn a_violation_or_a_later_init_that_differs_ends_the_session() {
    // An `init` with another `apiKeySource` (the decoder's violation).
    let r = rig();
    r.turn(1, &[init_line(), result_line(0.001)]);
    let mut bad = init_line();
    bad["apiKeySource"] = json!("ANTHROPIC_API_KEY");
    r.turn(2, &[bad, result_line(0.002)]);
    let seat = r.adapter(10);
    let s = seat.launch(&r.plan()).unwrap();
    let unit = s.0.clone();
    assert!(status_is(&seat, &s, SessionState::Idle));
    seat.deliver(&s, "again").unwrap();
    assert!(status_is(&seat, &s, SessionState::Ended));
    assert!(r.unit_gone(&unit));
    assert!(until(|| log_text(&seat, &s).contains("apiKeySource")));
    // A second `init` that differs from the first (an extra tool): the field is named.
    let r = rig();
    r.turn(1, &[init_line(), result_line(0.001)]);
    let mut extra = init_line();
    extra["tools"].as_array_mut().unwrap().push(json!("Agent"));
    r.turn(2, &[extra, result_line(0.002)]);
    let seat = r.adapter(10);
    let s = seat.launch(&r.plan()).unwrap();
    assert!(status_is(&seat, &s, SessionState::Idle));
    seat.deliver(&s, "again").unwrap();
    assert!(status_is(&seat, &s, SessionState::Ended));
    assert!(r.unit_gone(&s.0));
    assert!(until(|| log_text(&seat, &s).contains("tools differ")));
}

#[test]
fn a_plan_with_no_budget_cap_is_refused_and_starts_no_process() {
    let r = rig();
    let mut plan = r.plan();
    plan.settings.remove("max_budget_cents");
    let err = r.adapter(10).launch(&plan).unwrap_err();
    assert!(matches!(err, AgentError::Refused(_)));
    assert!(err.to_string().contains("max_budget_cents"), "{err}");
    assert_eq!(r.started(), 0);
    assert!(!r.ctrl.join("argv").exists());
}

/// A key of the shape the controller makes: `pfk_` and 48 hex digits.
const HEX_KEY: &str = "pfk_0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn after_a_rebind_nothing_the_adapter_logs_holds_the_key() {
    let r = rig();
    let mut plan = r.plan();
    plan.settings
        .insert("env.PF_SESSION_KEY".into(), HEX_KEY.into());
    // The first turn is quiet; the second, after the restart, echoes the key in each text the
    // adapter logs: a line that is not JSON, an error result, and a decoder violation.
    r.turn(1, &[init_line(), result_line(0.002)]);
    let mut bad_init = init_line();
    bad_init["apiKeySource"] = json!(format!("from {HEX_KEY}"));
    let mut res = result_line(0.01);
    res["subtype"] = json!("error_during_execution");
    res["is_error"] = json!(true);
    res["result"] = json!(format!("the call failed with {HEX_KEY} in it"));
    let text = format!(
        "{}\nnot json, the key is {HEX_KEY}\n{}\n{}\n",
        init_line(),
        res,
        bad_init
    );
    std::fs::write(r.ctrl.join("turn-2"), text).unwrap();
    let first = r.adapter(10);
    let s = first.launch(&plan).unwrap();
    assert!(status_is(&first, &s, SessionState::Idle));
    first.drain_events(&s).unwrap();
    let second = r.adapter(10);
    assert_eq!(second.rebind(&s).unwrap(), RebindOutcome::Survived);
    second.deliver(&s, "next").unwrap();
    assert!(until(|| {
        let _ = second.drain_events(&s);
        log_text(&second, &s).contains("violation:")
    }));
    let log = log_text(&second, &s);
    assert!(log.contains("error result, subtype error_during_execution"));
    assert!(log.contains("skipped a line that is not JSON"));
    assert!(log.contains(REDACTED), "{log}");
    assert!(!log.contains(HEX_KEY), "{log}");
    assert!(!log.contains("0123456789abcdef0123456789abcdef"), "{log}");
}

#[test]
fn a_launch_directory_that_cannot_be_written_refuses_and_starts_no_process() {
    let r = rig();
    // `run_dir` is a file, so `<run_dir>/claude-seats/...` cannot be made.
    let file = r.run_dir.join("a-file");
    std::fs::write(&file, "x").unwrap();
    let mut plan = r.plan();
    plan.settings
        .insert("run_dir".into(), file.display().to_string());
    let seat = r.adapter(10);
    match seat.launch(&plan) {
        Err(AgentError::Refused(why)) => assert!(why.contains("a-file"), "{why}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(r.started(), 0);
}

#[test]
fn a_stalled_seat_gives_one_stalled_event_with_a_redacted_tail() {
    let r = rig();
    // After the `init`: more than 450 characters of output, then a line that holds the key.
    let filler: String = (0..20)
        .map(|i| format!("filler line number {i} of the output of the stub\n"))
        .collect();
    std::fs::write(
        r.ctrl.join("turn-1"),
        format!("{}\n{filler}the seat key is {KEY}\n", init_line()),
    )
    .unwrap();
    let seat = r.adapter(10);
    let mut plan = r.plan();
    plan.settings.insert("stall_minutes".into(), "1".into());
    let s = seat.launch(&plan).unwrap();
    // The key's line is read, and the log holds it redacted.
    assert!(until(|| {
        seat.status(&s).unwrap();
        log_text(&seat, &s).contains("the seat key is")
    }));
    assert!(!log_text(&seat, &s).contains(KEY));
    assert_eq!(seat.status(&s).unwrap().state, SessionState::Working);
    assert!(
        !seat
            .drain_events(&s)
            .unwrap()
            .iter()
            .any(|e| matches!(e, SessionEvent::Stalled { .. }))
    );
    r.clock.fetch_add(61 * 60_000, Ordering::SeqCst);
    let ev = seat.drain_events(&s).unwrap();
    let stalls: Vec<&SessionEvent> = ev
        .iter()
        .filter(|e| matches!(e, SessionEvent::Stalled { .. }))
        .collect();
    assert_eq!(stalls.len(), 1, "{ev:?}");
    if let SessionEvent::Stalled { screen_tail } = stalls[0] {
        assert!(screen_tail.chars().count() <= 450);
        assert!(!screen_tail.contains(KEY), "{screen_tail}");
        assert!(
            screen_tail.contains(&format!("the seat key is {REDACTED}")),
            "{screen_tail}"
        );
    }
    assert!(
        !seat
            .drain_events(&s)
            .unwrap()
            .iter()
            .any(|e| matches!(e, SessionEvent::Stalled { .. })),
        "one stall, not one per drain"
    );
    seat.stop(&s).unwrap();
}

#[test]
fn stop_leaves_no_process_and_is_ok_twice() {
    let r = rig();
    r.turn(1, &[init_line(), result_line(0.001)]);
    let seat = r.adapter(10);
    let s = seat.launch(&r.plan()).unwrap();
    seat.stop(&s).unwrap();
    seat.stop(&s).unwrap();
    assert!(r.unit_gone(&s.0));
    assert!(!seat.is_alive(&s).unwrap());
    assert_eq!(seat.process_id(&s), None);
    // An unknown reference is `Ok`.
    seat.stop(&SessionRef("nope".into())).unwrap();
}

#[test]
fn a_rebind_reads_on_with_state_and_usage_kept_and_a_gone_host_is_lost() {
    let r = rig();
    r.turn(1, &[init_line(), result_line(0.002)]);
    r.turn(2, &[init_line(), result_line(0.005)]);
    let first = r.adapter(10);
    let s = first.launch(&r.plan()).unwrap();
    assert!(status_is(&first, &s, SessionState::Idle));
    first.drain_events(&s).unwrap();
    // The controller restarts: a second adapter over the same host service.
    let second = r.adapter(10);
    assert_eq!(second.rebind(&s).unwrap(), RebindOutcome::Survived);
    assert!(status_is(&second, &s, SessionState::Idle));
    let st = second.status(&s).unwrap();
    assert!(st.turn_ended && st.first_turn_started);
    assert_eq!(
        second.usage(&s).unwrap().cost_micros,
        2000,
        "the usage is kept, not counted twice"
    );
    // It reads on: a delivered message gives the next turn.
    second.deliver(&s, "next").unwrap();
    assert!(until(|| second.usage(&s).unwrap().cost_micros == 5000));
    assert!(status_is(&second, &s, SessionState::Idle));
    // A gone host is `Lost`.
    second.stop(&s).unwrap();
    assert!(r.unit_gone(&s.0));
    let third = r.adapter(10);
    assert!(matches!(
        third.rebind(&s).unwrap(),
        RebindOutcome::Lost { .. }
    ));
}

/// Drain until the saved position says the lines up to `bytes` of output were handed over.
fn drain_past(r: &Rig, seat: &ClaudeSeat, s: &SessionRef, bytes: u64) -> bool {
    until(|| {
        seat.drain_events(s).unwrap();
        r.hosts.position(&s.0).unwrap().unwrap()["handed"]
            .as_u64()
            .unwrap()
            >= bytes
    })
}

/// The bytes of output the stub writes for these lines.
fn bytes_of(lines: &[Value]) -> u64 {
    lines.iter().map(|v| v.to_string().len() as u64 + 1).sum()
}

#[test]
fn a_second_rebind_in_the_middle_of_a_turn_still_counts_the_turn() {
    let r = rig();
    let first_turn = [init_line(), result_line(0.002)];
    r.turn(1, &first_turn);
    // Turn 2 starts and stays open; the stub's third line ends it.
    r.turn(2, &[init_line()]);
    r.turn(3, &[result_line(0.005)]);
    let first = r.adapter(10);
    let s = first.launch(&r.plan()).unwrap();
    assert!(status_is(&first, &s, SessionState::Idle));
    first.drain_events(&s).unwrap();
    // Restart one. The turn starts, and its position is saved while it is open.
    let second = r.adapter(10);
    assert_eq!(second.rebind(&s).unwrap(), RebindOutcome::Survived);
    second.deliver(&s, "next").unwrap();
    let handed = bytes_of(&first_turn) + bytes_of(&[init_line()]);
    assert!(drain_past(&r, &second, &s, handed));
    // Restart two, in the middle of the turn.
    let third = r.adapter(10);
    assert_eq!(third.rebind(&s).unwrap(), RebindOutcome::Survived);
    assert_eq!(third.status(&s).unwrap().state, SessionState::Working);
    third.interrupt(&s).unwrap();
    assert!(status_is(&third, &s, SessionState::Idle));
    assert!(third.status(&s).unwrap().turn_ended);
    assert_eq!(third.usage(&s).unwrap().cost_micros, 5000);
    third.stop(&s).unwrap();
}

#[test]
fn a_restart_after_deliver_and_before_new_output_keeps_the_turn_running() {
    let r = rig();
    r.turn(1, &[init_line(), result_line(0.002)]);
    let first = r.adapter(10);
    let s = first.launch(&r.plan()).unwrap();
    assert!(status_is(&first, &s, SessionState::Idle));
    first.drain_events(&s).unwrap();
    // Turn 2 is silent.
    first.deliver(&s, "next").unwrap();
    first.drain_events(&s).unwrap();
    let second = r.adapter(10);
    assert_eq!(second.rebind(&s).unwrap(), RebindOutcome::Survived);
    let st = second.status(&s).unwrap();
    assert_eq!(st.state, SessionState::Working);
    assert!(!st.turn_ended && st.first_turn_started);
    assert!(matches!(
        second.deliver(&s, "another"),
        Err(AgentError::Failed(_))
    ));
    second.stop(&s).unwrap();
}

#[test]
fn a_restart_in_a_turn_keeps_the_time_of_the_last_output() {
    let r = rig();
    let first_turn = [init_line(), result_line(0.002)];
    r.turn(1, &first_turn);
    r.turn(2, &[init_line()]);
    let mut plan = r.plan();
    plan.settings.insert("stall_minutes".into(), "1".into());
    let first = r.adapter(10);
    let s = first.launch(&plan).unwrap();
    assert!(status_is(&first, &s, SessionState::Idle));
    first.drain_events(&s).unwrap();
    // Half an hour later, a new turn writes one line.
    r.clock.fetch_add(30 * 60_000, Ordering::SeqCst);
    first.deliver(&s, "next").unwrap();
    // The line is read before the clock moves again.
    let handed = bytes_of(&first_turn) + bytes_of(&[init_line()]);
    assert!(drain_past(&r, &first, &s, handed));
    // The restart comes 50 s after that line: no stall yet.
    r.clock.fetch_add(50_000, Ordering::SeqCst);
    let second = r.adapter(10);
    assert_eq!(second.rebind(&s).unwrap(), RebindOutcome::Survived);
    let stalled =
        |ev: &[SessionEvent]| ev.iter().any(|e| matches!(e, SessionEvent::Stalled { .. }));
    let ev = second.drain_events(&s).unwrap();
    assert!(!stalled(&ev), "{ev:?}");
    // 70 s after that line, the seat is stalled: the restart did not start the time again.
    r.clock.fetch_add(20_000, Ordering::SeqCst);
    let ev = second.drain_events(&s).unwrap();
    assert!(stalled(&ev), "{ev:?}");
    second.stop(&s).unwrap();
}

#[test]
fn rules_with_prompts_on_are_refused_and_a_plugin_is_never_resolved() {
    let r = rig();
    let seat = r.adapter(10);
    let mut plan = r.plan();
    let on = RuleSet {
        name: "x".into(),
        prompts_off: false,
        deny: vec![],
    };
    assert!(matches!(
        seat.apply_rules(&mut plan, &on),
        Err(AgentError::Refused(_))
    ));
    let off = RuleSet {
        name: "x".into(),
        prompts_off: true,
        deny: vec!["a".into(), "b".into()],
    };
    seat.apply_rules(&mut plan, &off).unwrap();
    assert_eq!(plan.settings["rule_set"], "x");
    assert_eq!(plan.settings["rule_deny"], "a,b");
    seat.remove_ask_tool(&mut plan).unwrap();
    assert_eq!(plan.settings["ask_tool"], "off");
    let err = seat.resolve_plugin("ossify", "1.0.0").unwrap_err();
    assert!(matches!(err, AgentError::Refused(_)));
    assert!(err.to_string().contains("resolves no plugin"));
    let _ = Path::new("");
}
