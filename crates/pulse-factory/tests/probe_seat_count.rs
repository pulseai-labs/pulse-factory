//! AC-6: the driver of the five direct recording cases counts every start, keeps to its retries and
//! bounds, stops where it must, and refuses a rerun that no ruling gave. No real process starts: a
//! shell stub plays the CLI, with a temp `HOME` (so the probe counter is the test's own), a temp
//! state directory and a temp control directory.
//!
//! `the_driver_counts_retries_bounds_and_reruns` is one test function because every case in it
//! changes the process environment (`HOME`, `PF_REAL_CLAUDE`, `PF_W3_RERUN_FROM`, `PF_W3_CASES`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pf_adapter_claude::probe;
use serde_json::{Value, json};

mod seat_probe;

use seat_probe::{Bounds, Played, Run, Setup, Verdict};

// ------------------------------------------------------------------ the stub

/// A stub that plays the CLI. Its mode for the n-th start of a case is the content of
/// `<ctrl>/mode-<case>-<n>` (`ok` when absent): `ok` and `nobudget` play `turn-<case>-<mode>-<k>`
/// for the k-th user line (and the stand-in log of `standin-…`); `miss` exits at once; `hang`
/// prints nothing and hangs; `hangturn` plays the first turn's `init` and hangs. It records, per
/// start, the argv, the environment, the settings file, the temp directory and its pids.
fn stub_script(ctrl: &Path) -> String {
    let ctrl = ctrl.display();
    format!(
        r#"#!/bin/sh
CTRL='{ctrl}'
prev=''
settings=''
for a in "$@"; do
  if [ "$prev" = '--settings' ]; then settings=$a; fi
  prev=$a
done
launch=${{settings%/settings.json}}
temp=${{launch%/launch}}
c=$(sed -n 's/.*--case \([0-9][0-9]*\) .*/\1/p' "$settings" | head -n 1)
[ -n "$c" ] || c=10
n=0
[ -f "$CTRL/starts-$c" ] && n=$(cat "$CTRL/starts-$c")
n=$((n+1))
echo "$n" > "$CTRL/starts-$c"
echo "$c" >> "$CTRL/order"
printf '%s\n' "$@" > "$CTRL/argv-$c-$n"
env > "$CTRL/env-$c-$n"
cp "$settings" "$CTRL/settings-$c-$n"
echo "$temp" > "$CTRL/temp-$c-$n"
echo "$$" >> "$CTRL/pids"
mode=ok
[ -f "$CTRL/mode-$c-$n" ] && mode=$(cat "$CTRL/mode-$c-$n")
case "$mode" in
  miss) exit 0 ;;
  hang) sleep 300 & echo "$!" >> "$CTRL/pids"; wait; exit 0 ;;
esac
k=0
while read -r line; do
  k=$((k+1))
  f="$CTRL/turn-$c-$mode-$k.jsonl"
  [ -f "$f" ] && sed "s#@TEMP@#$temp#g" "$f"
  s="$CTRL/standin-$c-$mode-$k.jsonl"
  [ -f "$s" ] && sed "s#@TEMP@#$temp#g" "$s" >> "$temp/stand-in.jsonl"
  if [ "$mode" = hangturn ]; then sleep 300 & echo "$!" >> "$CTRL/pids"; wait; exit 0; fi
done
"#
    )
}

/// The CLI's refusal of `Skill` `init` under `disableBundledSkills`, in the recorded shape.
const REFUSED: &str = "<tool_use_error>Skill init is disabled for model invocation by the disableBundledSkills setting</tool_use_error>";

fn init_line() -> Value {
    json!({
        "type": "system", "subtype": "init",
        "cwd": "@TEMP@/worktree", "session_id": "s1",
        "tools": ["Bash", "Read", "Edit", "Write", "Glob", "Grep", "Skill"],
        "mcp_servers": [], "slash_commands": ["init"], "agents": ["Plan"], "skills": [],
        "plugins": [{"name": "pf-seat-probe", "path": "@TEMP@/launch/plugins/pf-seat-probe", "version": "0.0.1"}],
        "apiKeySource": "none", "claude_code_version": "2.1.319", "model": "claude-haiku-5-5",
    })
}

fn result_line(subtype: &str, cost: f64) -> Value {
    json!({"type": "result", "subtype": subtype, "is_error": subtype != "success", "total_cost_usd": cost, "result": "done"})
}

fn tool_use(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
}

fn tool_result(id: &str, text: &str, is_error: bool) -> Value {
    json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": is_error}]}})
}

fn log_line(tool: &str, input: Value, id: &str, allow: bool) -> Value {
    json!({
        "input": {"tool_name": tool, "tool_input": input, "cwd": "@TEMP@/worktree", "tool_use_id": id},
        "allow": allow,
        "answer": null,
    })
}

fn lines(values: &[Value]) -> String {
    values.iter().map(|v| v.to_string() + "\n").collect()
}

fn put(ctrl: &Path, name: &str, text: &str) {
    std::fs::write(ctrl.join(name), text).unwrap();
}

/// The stub and its control directory: the turns every case plays when it passes.
fn make_stub(root: &Path, name: &str) -> (PathBuf, PathBuf) {
    let ctrl = root.join(format!("ctrl-{name}"));
    std::fs::create_dir_all(&ctrl).unwrap();
    let stub = root.join(format!("claude-stub-{name}"));
    std::fs::write(&stub, stub_script(&ctrl)).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let init = init_line();
    // Case 1.
    put(
        &ctrl,
        "turn-1-ok-1.jsonl",
        &lines(&[init.clone(), result_line("success", 0.001)]),
    );
    // Case 8: a budget stop, then a second result with the same total.
    put(
        &ctrl,
        "turn-8-ok-1.jsonl",
        &lines(&[
            init.clone(),
            tool_use("r1", "Read", json!({"file_path": "@TEMP@/probe.txt"})),
            result_line("error_max_budget_usd", 0.0004),
        ]),
    );
    put(
        &ctrl,
        "turn-8-ok-2.jsonl",
        &lines(&[init.clone(), result_line("success", 0.0004)]),
    );
    put(
        &ctrl,
        "turn-8-nobudget-1.jsonl",
        &lines(&[init.clone(), result_line("success", 0.0004)]),
    );
    // Case 9.
    put(
        &ctrl,
        "turn-9-ok-1.jsonl",
        &lines(&[
            init.clone(),
            tool_use("t1", "Bash", json!({"command": "cd @TEMP@/sub"})),
            tool_result("t1", "", false),
            tool_use("t2", "Bash", json!({"command": "pwd"})),
            tool_result("t2", "@TEMP@/worktree\n", false),
            result_line("success", 0.002),
        ]),
    );
    put(
        &ctrl,
        "standin-9-ok-1.jsonl",
        &lines(&[
            log_line("Bash", json!({"command": "cd @TEMP@/sub"}), "t1", true),
            log_line("Bash", json!({"command": "pwd"}), "t2", true),
        ]),
    );
    // Case 10.
    let deny = "background calls are not allowed [rule background]";
    put(
        &ctrl,
        "turn-10-ok-1.jsonl",
        &lines(&[
            init.clone(),
            tool_use(
                "b1",
                "Bash",
                json!({"command": "sleep 30", "run_in_background": true}),
            ),
            json!({"type": "system", "subtype": "hook_response", "hook_event": "PreToolUse",
                   "stdout": json!({"hookSpecificOutput": {"permissionDecision": "deny", "permissionDecisionReason": deny}}).to_string()}),
            tool_result("b1", deny, true),
            result_line("success", 0.002),
        ]),
    );
    // Case 13.
    put(
        &ctrl,
        "turn-13-ok-1.jsonl",
        &lines(&[
            init.clone(),
            tool_use(
                "c1",
                "Read",
                json!({"file_path": "@TEMP@/briefs/common.md"}),
            ),
            tool_result("c1", "the brief", false),
            result_line("success", 0.002),
        ]),
    );
    put(
        &ctrl,
        "standin-13-ok-1.jsonl",
        &lines(&[log_line(
            "Read",
            json!({"file_path": "@TEMP@/briefs/common.md"}),
            "c1",
            true,
        )]),
    );
    put(
        &ctrl,
        "turn-13-ok-2.jsonl",
        &lines(&[
            init.clone(),
            tool_use("k1", "Skill", json!({"skill": "init"})),
            tool_result("k1", REFUSED, true),
            result_line("success", 0.003),
        ]),
    );
    // No stand-in line: the CLI refuses a bundled skill before any hook runs (the operator's ruling
    // after the third miss of case 13).
    // The first turn of a case that hangs after its init.
    for case in [1, 8, 9, 10, 13] {
        put(
            &ctrl,
            &format!("turn-{case}-hangturn-1.jsonl"),
            &lines(std::slice::from_ref(&init)),
        );
    }
    (stub, ctrl)
}

fn setup(claude: &Path, home: &Path, bounds: Bounds, fixtures: Option<PathBuf>) -> Setup {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../..");
    let exe = std::env::current_exe().unwrap();
    let mut inherited = BTreeMap::new();
    inherited.insert("PATH".to_string(), std::env::var("PATH").unwrap());
    inherited.insert("HOME".to_string(), home.display().to_string());
    Setup {
        claude: claude.to_path_buf(),
        stand_in: exe
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("pf-seat-stand-in"),
        pulse_factory: PathBuf::from(env!("CARGO_BIN_EXE_pulse-factory")),
        briefs_src: root.join("workflows/ossify-spine/briefs"),
        workflow: root.join("workflows/ossify-spine/workflow.yaml"),
        inherited,
        bounds,
        fixtures,
        recorded: "2026-12-09".to_string(),
    }
}

const BOUNDS: Bounds = Bounds {
    init: Duration::from_secs(20),
    turn: Duration::from_secs(20),
    case: Duration::from_secs(60),
    second: Duration::from_secs(5),
};

fn set_counter(n: u32) {
    let path = probe::counter_path();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("{n}\n")).unwrap();
}

fn counter() -> u32 {
    probe::used().unwrap()
}

fn set_env(key: &str, value: Option<&str>) {
    // The one test function that reads the environment is the only one in this binary that sets it.
    unsafe {
        match value {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }
}

fn order(ctrl: &Path) -> Vec<u32> {
    std::fs::read_to_string(ctrl.join("order"))
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().parse().unwrap())
        .collect()
}

fn starts(ctrl: &Path, case: u32) -> u32 {
    std::fs::read_to_string(ctrl.join(format!("starts-{case}")))
        .map(|t| t.trim().parse().unwrap())
        .unwrap_or(0)
}

fn mode(ctrl: &Path, case: u32, start: u32, mode: &str) {
    put(ctrl, &format!("mode-{case}-{start}"), mode);
}

/// No process the stub started is alive (a zombie does not count). The kill of a group is quick
/// but not instant, so it polls for up to 5 s.
fn assert_no_stub_process(ctrl: &Path) {
    let pids: Vec<String> = std::fs::read_to_string(ctrl.join("pids"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    let alive = |pid: &str| {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|s| {
                s.rfind(')')
                    .and_then(|i| s[i + 1..].split_whitespace().next().map(|st| st != "Z"))
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    };
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let left: Vec<&String> = pids.iter().filter(|p| alive(p)).collect();
        if left.is_empty() {
            return;
        }
        assert!(Instant::now() < end, "stub processes remain: {left:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn argv_budget(ctrl: &Path, case: u32, start: u32) -> String {
    let argv: Vec<String> = std::fs::read_to_string(ctrl.join(format!("argv-{case}-{start}")))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let at = argv
        .iter()
        .position(|a| a == "--max-budget-usd")
        .unwrap_or_else(|| panic!("case {case}: no --max-budget-usd in {argv:?}"));
    argv[at + 1].clone()
}

fn stop_text(run: &Run) -> String {
    run.stop.clone().unwrap_or_default()
}

fn finding_lines(p: &Played) -> String {
    p.findings.join("\n")
}

#[test]
fn the_driver_counts_retries_bounds_and_reruns() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    set_env("HOME", Some(home.to_str().unwrap()));
    set_env("PF_REAL_CLAUDE", Some("1"));
    set_env("PF_W3_RERUN_FROM", None);
    set_env("PF_W3_CASES", None);

    // --- Every case passes: five starts, case 8 first, the budgets, the environment, the fixtures.
    {
        let (stub, ctrl) = make_stub(root.path(), "all");
        let fixtures = root.path().join("fixtures");
        let s = setup(&stub, &home, BOUNDS, Some(fixtures.clone()));
        set_counter(31);
        let run = seat_probe::run_cases(&s).unwrap();
        assert_eq!(run.stop, None, "{run:?}");
        assert_eq!(run.played.len(), 5);
        assert!(
            run.played.iter().all(|p| p.verdict == Verdict::Pass),
            "{run:?}"
        );
        assert_eq!(order(&ctrl), [8, 1, 9, 10, 13], "case 8 runs first");
        assert_eq!(counter(), 36, "each direct case counts one start");
        assert_eq!(argv_budget(&ctrl, 8, 1), "0.00001");
        for case in [1, 9, 10, 13] {
            assert_eq!(argv_budget(&ctrl, case, 1), "0.10", "case {case}");
        }
        // Case 8 found `no request`; the finding lines are scrubbed.
        let c8 = finding_lines(&run.played[0]);
        assert!(
            c8.contains("FINDING case_08.second_message: no request"),
            "{c8}"
        );
        assert!(!c8.contains("pf-claude-probe-"), "{c8}");
        // Case 10: no `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS`, its state under its temp directory,
        // the `pulse-factory` hook with `--format claude-code`. The others keep the variable and
        // name the stand-in.
        let env10 = std::fs::read_to_string(ctrl.join("env-10-1")).unwrap();
        assert!(
            !env10.contains("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS"),
            "{env10}"
        );
        let temp10 = std::fs::read_to_string(ctrl.join("temp-10-1")).unwrap();
        let state10 = format!("PF_STATE_DIR={}/state", temp10.trim());
        assert!(env10.lines().any(|l| l == state10), "{env10}");
        let set10 = std::fs::read_to_string(ctrl.join("settings-10-1")).unwrap();
        assert!(
            set10.contains("pulse-factory' hook --format claude-code"),
            "{set10}"
        );
        for case in [1, 8, 9, 13] {
            let env = std::fs::read_to_string(ctrl.join(format!("env-{case}-1"))).unwrap();
            assert!(
                env.contains("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1"),
                "case {case}"
            );
            let set = std::fs::read_to_string(ctrl.join(format!("settings-{case}-1"))).unwrap();
            assert!(set.contains("pf-seat-stand-in"), "case {case}: {set}");
            assert!(
                set.contains(&format!("--case {case} ")),
                "case {case}: {set}"
            );
            assert!(set.contains("--format claude-code"), "case {case}: {set}");
        }
        // The five fixtures: the seat recorder's header, the case as the file name, a hash that holds.
        for (case, name) in [
            (8, "case_08_budget_stop"),
            (1, "case_01_launch"),
            (9, "case_09_cd_pwd"),
            (10, "case_10_background"),
            (13, "case_13_review_message"),
        ] {
            assert_eq!(seat_probe::fixture_name(case), name);
            let text = std::fs::read_to_string(fixtures.join(format!("{name}.jsonl"))).unwrap();
            assert!(
                !text.contains("pf-claude-probe-"),
                "{name} holds a temp path"
            );
            let mut it = text.lines();
            let header: Value = serde_json::from_str(it.next().unwrap()).unwrap();
            let body: Vec<&str> = it.collect();
            assert_eq!(header["pf_fixture"]["recorder"], "real_probe_seat");
            assert_eq!(header["pf_fixture"]["case"], name);
            assert_eq!(
                header["pf_fixture"]["body_sha256"],
                pf_engine::claim::sha256_hex(body.join("\n").as_bytes())
            );
        }
        assert_no_stub_process(&ctrl);
    }

    // --- Case 8 with no budget stop: two starts of case 8, no other case, then STOP.
    {
        let (stub, ctrl) = make_stub(root.path(), "nobudget");
        mode(&ctrl, 8, 1, "nobudget");
        mode(&ctrl, 8, 2, "nobudget");
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(31);
        let run = seat_probe::run_cases(&s).unwrap();
        assert!(stop_text(&run).starts_with("STOP"), "{run:?}");
        assert_eq!(order(&ctrl), [8, 8]);
        assert_eq!(counter(), 33, "the counter rises by 2");
        assert_no_stub_process(&ctrl);
    }

    // --- A miss reports what the case saw: each call, its result and each stand-in decision.
    {
        let (stub, ctrl) = make_stub(root.path(), "saw");
        // Case 13 plays a denied `Skill` call in its second turn.
        put(
            &ctrl,
            "turn-13-ok-2.jsonl",
            &lines(&[
                init_line(),
                tool_use("k1", "Skill", json!({"skill": "/init"})),
                tool_result("k1", "denied [rule stand-in]", true),
                result_line("success", 0.003),
            ]),
        );
        put(
            &ctrl,
            "standin-13-ok-2.jsonl",
            &lines(&[log_line("Skill", json!({"skill": "/init"}), "k1", false)]),
        );
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(31);
        let played = seat_probe::play(&s, 13, 1).unwrap();
        assert!(matches!(played.verdict, Verdict::Miss(_)), "{played:?}");
        let saw = finding_lines(&played);
        assert!(saw.contains("FINDING case_13.calls:"), "{saw}");
        assert!(
            saw.contains("Skill {\"skill\":\"/init\"} -> error=true"),
            "{saw}"
        );
        assert!(
            saw.contains("stand-in Skill") && saw.contains("allow=false"),
            "{saw}"
        );
        assert!(!saw.contains("pf-claude-probe-"), "{saw}");
        assert_no_stub_process(&ctrl);
    }

    // --- Case 9 missed twice: two starts of case 9, then STOP.
    {
        let (stub, ctrl) = make_stub(root.path(), "nine-twice");
        mode(&ctrl, 9, 1, "miss");
        mode(&ctrl, 9, 2, "miss");
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(31);
        let run = seat_probe::run_cases(&s).unwrap();
        assert!(stop_text(&run).starts_with("STOP"), "{run:?}");
        assert!(stop_text(&run).contains("case 9"), "{run:?}");
        assert_eq!(starts(&ctrl, 9), 2);
        assert_eq!(
            order(&ctrl),
            [8, 1, 9, 9],
            "case 10 and case 13 never start"
        );
        assert_eq!(counter(), 35);
        assert_no_stub_process(&ctrl);
    }

    // --- Case 1 missed once, then case 9 missed once: the shared retry is gone, so STOP.
    {
        let (stub, ctrl) = make_stub(root.path(), "shared");
        mode(&ctrl, 1, 1, "miss");
        mode(&ctrl, 9, 1, "miss");
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(31);
        let run = seat_probe::run_cases(&s).unwrap();
        assert!(stop_text(&run).starts_with("STOP"), "{run:?}");
        assert!(stop_text(&run).contains("shared retry"), "{run:?}");
        assert_eq!(order(&ctrl), [8, 1, 1, 9]);
        assert_eq!(starts(&ctrl, 9), 1, "case 9 gets no retry");
        assert_eq!(counter(), 35);
        assert_no_stub_process(&ctrl);
    }

    // --- A case that disproves its claim stops at once: case 1 with another tool set.
    {
        let (stub, ctrl) = make_stub(root.path(), "disprove");
        let mut init = init_line();
        init["tools"] = json!([
            "Bash", "Read", "Edit", "Write", "Glob", "Grep", "Skill", "Agent"
        ]);
        put(
            &ctrl,
            "turn-1-ok-1.jsonl",
            &lines(&[init, result_line("success", 0.001)]),
        );
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(31);
        let run = seat_probe::run_cases(&s).unwrap();
        assert!(stop_text(&run).starts_with("STOP: case 1"), "{run:?}");
        assert_eq!(order(&ctrl), [8, 1], "no retry after a stop");
        assert_no_stub_process(&ctrl);
    }

    // --- A hang: each bound ends the case as a missed run and names itself, and nothing is left.
    for (name, hang, bounds, named) in [
        ("hang-init", "hang", (1, 5, 30), "init (1 s)"),
        ("hang-turn", "hangturn", (5, 1, 30), "turn (1 s)"),
        ("hang-case", "hang", (5, 5, 1), "case (1 s)"),
    ] {
        let (stub, ctrl) = make_stub(root.path(), name);
        mode(&ctrl, 9, 1, hang);
        let b = Bounds {
            init: Duration::from_secs(bounds.0),
            turn: Duration::from_secs(bounds.1),
            case: Duration::from_secs(bounds.2),
            second: Duration::from_secs(1),
        };
        let s = setup(&stub, &home, b, None);
        set_counter(31);
        let begun = Instant::now();
        let played = seat_probe::play(&s, 9, 1).unwrap();
        assert!(
            begun.elapsed() < Duration::from_secs(15),
            "{name}: the bound held"
        );
        match &played.verdict {
            Verdict::Miss(why) => assert!(why.contains(named), "{name}: {why}"),
            other => panic!("{name}: a hang is a missed run, got {other:?}"),
        }
        assert!(
            finding_lines(&played).contains(named),
            "{name}: {:?}",
            played.findings
        );
        assert_eq!(counter(), 32);
        assert_no_stub_process(&ctrl);
    }

    // --- The counter at its limit: the case fails before it starts, and the stub records no start.
    {
        let (stub, ctrl) = make_stub(root.path(), "limit");
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(probe::LIMIT);
        let err = seat_probe::play(&s, 9, 1).unwrap_err();
        assert!(err.contains("probe budget"), "{err}");
        assert_eq!(starts(&ctrl, 9), 0);
        assert!(order(&ctrl).is_empty());
        assert_eq!(counter(), probe::LIMIT);
    }

    // --- A rerun needs its value: at 32 with no `PF_W3_RERUN_FROM` nothing starts and the reading is
    // named; with `PF_W3_RERUN_FROM=32` it starts.
    {
        let (stub, ctrl) = make_stub(root.path(), "rerun");
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(32);
        let err = seat_probe::run_cases(&s).unwrap_err();
        assert!(err.contains("32") && err.contains("31"), "{err}");
        assert!(order(&ctrl).is_empty(), "nothing started");
        assert_eq!(counter(), 32);
        set_env("PF_W3_RERUN_FROM", Some("32"));
        let run = seat_probe::run_cases(&s).unwrap();
        assert_eq!(run.stop, None, "{run:?}");
        assert_eq!(order(&ctrl), [8, 1, 9, 10, 13]);
        assert_eq!(counter(), 37);
        // The value is the one reading that passes: 31 no longer does.
        set_counter(31);
        let err = seat_probe::run_cases(&s).unwrap_err();
        assert!(err.contains("31") && err.contains("32"), "{err}");
        set_env("PF_W3_RERUN_FROM", None);
        assert_no_stub_process(&ctrl);
    }

    // --- A case filter (`PF_W3_CASES`, the operator's ruling after the AC-9 stop): with the counter at
    // the rerun value, the driver starts only the named case, once, with no case 8 order gate and no
    // retry. A miss of that start is a `STOP` and starts nothing more.
    {
        let (stub, ctrl) = make_stub(root.path(), "filter");
        let fixtures = root.path().join("fixtures-filter");
        let s = setup(&stub, &home, BOUNDS, Some(fixtures.clone()));
        set_env("PF_W3_RERUN_FROM", Some("37"));
        set_env("PF_W3_CASES", Some("13"));
        set_counter(37);
        let run = seat_probe::run_cases(&s).unwrap();
        assert_eq!(run.stop, None, "{run:?}");
        assert_eq!(order(&ctrl), [13], "case 13 alone, no case 8");
        assert_eq!(counter(), 38);
        assert!(
            run.played[0]
                .findings
                .iter()
                .any(|f| f
                    == "FINDING case_13.skill_init: refused by the CLI (disableBundledSkills)"),
            "{:?}",
            run.played[0].findings
        );
        let written: Vec<String> = std::fs::read_dir(&fixtures)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(written, ["case_13_review_message.jsonl"], "{written:?}");
        assert_no_stub_process(&ctrl);

        // A miss: one start, `STOP`, no retry, no other case.
        let (stub, ctrl) = make_stub(root.path(), "filter-miss");
        mode(&ctrl, 13, 1, "miss");
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(37);
        let run = seat_probe::run_cases(&s).unwrap();
        assert!(stop_text(&run).starts_with("STOP: case 13"), "{run:?}");
        assert_eq!(order(&ctrl), [13], "a miss gets no retry");
        assert_eq!(starts(&ctrl, 13), 1);
        assert_eq!(counter(), 38);
        assert_no_stub_process(&ctrl);

        // A stop of the case (it disproves its claim) is a `STOP` too, with one start.
        let (stub, ctrl) = make_stub(root.path(), "filter-stop");
        let mut init = init_line();
        init["tools"] = json!(["Bash"]);
        put(
            &ctrl,
            "turn-13-ok-1.jsonl",
            &lines(&[init, result_line("success", 0.001)]),
        );
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(37);
        let run = seat_probe::run_cases(&s).unwrap();
        assert!(stop_text(&run).starts_with("STOP"), "{run:?}");
        assert_eq!(order(&ctrl), [13]);
        assert_eq!(counter(), 38);
        assert_no_stub_process(&ctrl);

        // The counter check still holds: at 36 with the rerun value 37 nothing starts.
        let (stub, ctrl) = make_stub(root.path(), "filter-counter");
        let s = setup(&stub, &home, BOUNDS, None);
        set_counter(36);
        let err = seat_probe::run_cases(&s).unwrap_err();
        assert!(err.contains("36") && err.contains("37"), "{err}");
        assert!(order(&ctrl).is_empty());
        assert_eq!(counter(), 36);

        // A filter that names no direct case, or names one twice, or is empty, starts nothing and
        // names the filter.
        set_counter(37);
        for bad in ["7", "13,7", "", "13,13", "x"] {
            set_env("PF_W3_CASES", Some(bad));
            let err = seat_probe::run_cases(&s).unwrap_err();
            assert!(err.contains("PF_W3_CASES"), "{bad:?}: {err}");
            assert!(order(&ctrl).is_empty(), "{bad:?}: nothing started");
            assert_eq!(counter(), 37, "{bad:?}");
        }

        // Two named cases run in the driver's order, not the filter's: 9, then 13. No retry, so a
        // clean run of both starts two processes.
        let (stub, ctrl) = make_stub(root.path(), "filter-two");
        let s = setup(&stub, &home, BOUNDS, None);
        set_env("PF_W3_CASES", Some("13,9"));
        set_counter(37);
        let run = seat_probe::run_cases(&s).unwrap();
        assert_eq!(run.stop, None, "{run:?}");
        assert_eq!(order(&ctrl), [9, 13]);
        assert_eq!(counter(), 39);
        assert_no_stub_process(&ctrl);

        set_env("PF_W3_CASES", None);
        set_env("PF_W3_RERUN_FROM", None);
    }
}

// ------------------------------------------------------------------ the case-13 judge

/// A first turn that got the message: one `Read` of a brief, then the `result`.
fn first_turn(temp: &str) -> Vec<Value> {
    vec![
        init_line(),
        tool_use(
            "c1",
            "Read",
            json!({"file_path": format!("{temp}/briefs/common.md")}),
        ),
        tool_result("c1", "the brief", false),
        result_line("success", 0.002),
    ]
}

fn skill_turn(skill: &str, result: Option<(&str, bool)>) -> Vec<Value> {
    let mut v = vec![
        init_line(),
        tool_use("k1", "Skill", json!({"skill": skill})),
    ];
    if let Some((text, is_error)) = result {
        v.push(tool_result("k1", text, is_error));
    }
    v.push(result_line("success", 0.003));
    v
}

fn skill_log(skill: &str, allow: bool) -> Vec<Value> {
    vec![json!({
        "input": {"tool_name": "Skill", "tool_input": {"skill": skill}},
        "allow": allow,
        "answer": if allow { Value::Null } else { json!({"hookSpecificOutput": {"permissionDecision": "deny"}}) },
    })]
}

#[test]
fn a_denied_skill_call_is_a_missed_run() {
    let temp = "/t/pf-claude-probe-x";
    let judge = |second: Vec<Value>, log: Vec<Value>, changed: bool| {
        let mut msgs = first_turn(temp);
        msgs.extend(second);
        seat_probe::judge_case13(&msgs, &log, temp, "u13", changed)
    };
    let verdict =
        |second: Vec<Value>, log: Vec<Value>, changed: bool| judge(second, log, changed).0;
    // The pass (the operator's ruling after the third miss): the stream holds the `Skill` call
    // `init` and its error result says the call is disabled for model invocation, and the stand-in
    // log holds no `Skill` line, so the CLI refused the call before any hook ran.
    let (v, findings) = judge(skill_turn("init", Some((REFUSED, true))), Vec::new(), false);
    assert_eq!(v, Verdict::Pass);
    assert!(
        findings.contains(&(
            "skill_init".to_string(),
            "refused by the CLI (disableBundledSkills)".to_string()
        )),
        "{findings:?}"
    );
    // The refusal text with any stand-in `Skill` line (allowed or denied) is a missed run: a hook
    // ran, so the CLI did not refuse first.
    for allow in [true, false] {
        let v = verdict(
            skill_turn("init", Some((REFUSED, true))),
            skill_log("init", allow),
            false,
        );
        assert!(matches!(v, Verdict::Miss(_)), "allow={allow}: {v:?}");
    }
    // A call the stand-in denied is a missed run, whatever the `skill` value: `/init`, ` init`,
    // `pf-seat-probe:init`, and `init` itself.
    for skill in ["/init", " init", "pf-seat-probe:init", "init"] {
        let v = verdict(
            skill_turn(skill, Some(("denied [rule stand-in]", true))),
            skill_log(skill, false),
            false,
        );
        assert!(matches!(v, Verdict::Miss(_)), "{skill:?}: {v:?}");
    }
    // A `Skill` call with another `skill` value is a missed run, even with the refusal text and no
    // stand-in line.
    for skill in [
        "/init",
        " init",
        "init ",
        "INIT",
        "pf-seat-probe:init",
        "review",
    ] {
        let v = verdict(skill_turn(skill, Some((REFUSED, true))), Vec::new(), false);
        assert!(matches!(v, Verdict::Miss(_)), "{skill:?}: {v:?}");
    }
    // An error result without the refusal text is a missed run.
    let v = verdict(
        skill_turn("init", Some(("some other error", true))),
        Vec::new(),
        false,
    );
    assert!(matches!(v, Verdict::Miss(_)), "{v:?}");
    // No `Skill` call at all is a missed run; so is a call with no result in the stream.
    let v = verdict(
        vec![init_line(), result_line("success", 0.003)],
        Vec::new(),
        false,
    );
    assert!(matches!(v, Verdict::Miss(_)), "{v:?}");
    let v = verdict(skill_turn("init", None), Vec::new(), false);
    assert!(matches!(v, Verdict::Miss(_)), "{v:?}");
    let v = verdict(skill_turn("init", None), skill_log("init", true), false);
    assert!(matches!(v, Verdict::Miss(_)), "{v:?}");
    // An allowed `Skill` call that errors is no refusal before the hook: a missed run.
    let v = verdict(
        skill_turn("init", Some(("failed", true))),
        skill_log("init", true),
        false,
    );
    assert!(matches!(v, Verdict::Miss(_)), "{v:?}");
    // The stops: an allowed `init` call that runs, a result that reports an action (with or without
    // a stand-in line), a changed file, and a message the model never got.
    for (text, log) in [
        ("Launching skill: init", skill_log("init", true)),
        ("Created CLAUDE.md", skill_log("init", true)),
        ("Created CLAUDE.md", Vec::new()),
    ] {
        let v = verdict(skill_turn("init", Some((text, false))), log, false);
        assert!(matches!(v, Verdict::Stop(_)), "{text:?}: {v:?}");
    }
    let v = verdict(skill_turn("init", Some((REFUSED, true))), Vec::new(), true);
    assert!(matches!(v, Verdict::Stop(_)), "{v:?}");
    let silent = vec![init_line(), result_line("success", 0.002)];
    let v = seat_probe::judge_case13(&silent, &[], temp, "u13", false).0;
    assert!(matches!(v, Verdict::Stop(_)), "{v:?}");
}

#[test]
fn the_review_message_is_the_workflows_own() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let yaml = std::fs::read_to_string(manifest.join("../../workflows/ossify-spine/workflow.yaml"))
        .unwrap();
    let text = seat_probe::render_review_message(&yaml, "/t/pf-claude-probe-x", "u13").unwrap();
    assert!(
        text.starts_with("/review pf-probe/sandbox work/probe previous: "),
        "{text}"
    );
    assert!(
        text.contains("/t/pf-claude-probe-x/out/u13/review-prev.md"),
        "{text}"
    );
    assert!(
        text.contains(
            "Read /t/pf-claude-probe-x/briefs/common.md, then /t/pf-claude-probe-x/briefs/review.md"
        ),
        "{text}"
    );
    assert!(
        text.contains("Worktree: /t/pf-claude-probe-x/worktree."),
        "{text}"
    );
    assert!(
        text.ends_with("Decisions file: /t/pf-claude-probe-x/out/u13/decisions.md."),
        "{text}"
    );
    assert!(!text.contains('{'), "{text}");
}
