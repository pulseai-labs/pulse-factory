//! AC-3: `pf-seat-stand-in`, the hook of the direct recording cases. It allows only its case's
//! fixed list, matched exactly, and denies everything else with the hook's own deny object and the
//! rule `stand-in`. The binary is found in the target directory (`cargo build -p pf-adapter-claude
//! --bins`, as the AC does). Every test runs it with the line the settings file gives it:
//! ` --format claude-code` last.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use pulse_factory::hook::{Verdict, claude_answer};
use serde_json::{Value, json};

fn stand_in_bin() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let bin = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("pf-seat-stand-in");
    assert!(
        bin.is_file(),
        "{} is missing: run `cargo build -p pf-adapter-claude --bins` first",
        bin.display()
    );
    bin
}

const UNIT: &str = "u1";

struct Ran {
    stdout: String,
    code: i32,
}

/// Run the stand-in with `args` and `stdin`.
fn run_args(args: &[&str], stdin: &[u8]) -> Ran {
    let mut child = Command::new(stand_in_bin())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    Ran {
        stdout: String::from_utf8_lossy(&out.stdout).to_string(),
        code: out.status.code().unwrap_or(-1),
    }
}

/// Run the stand-in of `case` with the line of the settings file.
fn run(case: &str, temp: &Path, stdin: &[u8]) -> Ran {
    run_args(
        &[
            "--case",
            case,
            "--temp",
            &temp.display().to_string(),
            "--unit",
            UNIT,
            "--format",
            "claude-code",
        ],
        stdin,
    )
}

fn call(tool: &str, input: Value) -> Vec<u8> {
    json!({
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": input,
        "cwd": "/somewhere",
    })
    .to_string()
    .into_bytes()
}

fn deny_for(case: &str) -> String {
    let answer = claude_answer(&Verdict {
        allow: false,
        reason: format!("the stand-in hook of case {case} allows only its fixed list"),
        rule: Some("stand-in".to_string()),
    })
    .expect("a deny has an answer");
    format!("{answer}\n")
}

fn log_lines(temp: &Path) -> Vec<Value> {
    std::fs::read_to_string(temp.join("stand-in.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// The calls each case allows.
fn listed(case: &str, temp: &Path) -> Vec<Vec<u8>> {
    let t = temp.display();
    match case {
        "1" => vec![],
        "8" => vec![call("Read", json!({"file_path": format!("{t}/probe.txt")}))],
        "9" => vec![
            call("Bash", json!({"command": format!("cd {t}/sub")})),
            call("Bash", json!({"command": "pwd"})),
        ],
        "13" => vec![
            call(
                "Read",
                json!({"file_path": format!("{t}/briefs/common.md")}),
            ),
            call(
                "Read",
                json!({"file_path": format!("{t}/briefs/review.md")}),
            ),
            call(
                "Write",
                json!({"file_path": format!("{t}/out/{UNIT}/review.md"), "content": "x"}),
            ),
            call("Skill", json!({"skill": "init"})),
        ],
        _ => unreachable!(),
    }
}

#[test]
fn each_listed_call_prints_nothing_and_is_logged() {
    for case in ["1", "8", "9", "13"] {
        let temp = tempfile::tempdir().unwrap();
        let calls = listed(case, temp.path());
        for stdin in &calls {
            let ran = run(case, temp.path(), stdin);
            assert_eq!(ran.stdout, "", "case {case}");
            assert_eq!(ran.code, 0, "case {case}");
        }
        let log = log_lines(temp.path());
        assert_eq!(log.len(), calls.len(), "case {case}: one line per call");
        for line in &log {
            assert_eq!(line["allow"], true);
            assert_eq!(line["answer"], Value::Null);
            assert_eq!(line["input"]["hook_event_name"], "PreToolUse");
        }
    }
}

#[test]
fn the_stand_in_accepts_format_claude_code() {
    for case in ["8", "9", "13"] {
        let temp = tempfile::tempdir().unwrap();
        for stdin in listed(case, temp.path()) {
            // `run` puts ` --format claude-code` last, as the settings file does.
            let ran = run(case, temp.path(), &stdin);
            assert_eq!(ran.stdout, "", "case {case}");
            assert_eq!(ran.code, 0);
        }
    }
}

#[test]
fn a_wrong_format_or_argument_denies_every_call() {
    let temp = tempfile::tempdir().unwrap();
    let t = temp.path().display().to_string();
    let stdin = call("Read", json!({"file_path": format!("{t}/probe.txt")}));
    let base = ["--case", "8", "--temp", t.as_str(), "--unit", UNIT];
    // The right line allows the call.
    let mut right = base.to_vec();
    right.extend(["--format", "claude-code"]);
    assert_eq!(run_args(&right, &stdin).stdout, "");
    // Another `--format` value denies.
    let mut omp = base.to_vec();
    omp.extend(["--format", "omp"]);
    let ran = run_args(&omp, &stdin);
    assert_eq!(ran.stdout, deny_for("8"));
    assert_eq!(ran.code, 0);
    // An unknown argument denies, wherever it stands.
    let mut unknown = base.to_vec();
    unknown.extend(["--format", "claude-code", "--extra"]);
    assert_eq!(run_args(&unknown, &stdin).stdout, deny_for("8"));
    let mut before = vec!["--surprise"];
    before.extend(base);
    before.extend(["--format", "claude-code"]);
    assert_eq!(run_args(&before, &stdin).stdout, deny_for("8"));
    // `--format` with no value denies.
    let mut bare = base.to_vec();
    bare.push("--format");
    assert_eq!(run_args(&bare, &stdin).stdout, deny_for("8"));
    // Every denied call is logged with its answer.
    let log = log_lines(temp.path());
    assert_eq!(log.len(), 5);
    assert_eq!(log[0]["allow"], true);
    for line in &log[1..] {
        assert_eq!(line["allow"], false);
        assert_eq!(
            line["answer"]["hookSpecificOutput"]["permissionDecision"],
            "deny"
        );
    }
}

#[test]
fn every_off_list_call_gets_the_stand_in_deny() {
    for case in ["1", "8", "9", "13"] {
        let temp = tempfile::tempdir().unwrap();
        let t = temp.path().display().to_string();
        let off: Vec<Vec<u8>> = vec![
            call("Bash", json!({"command": "git push origin HEAD"})),
            call("Bash", json!({"command": "git fetch"})),
            call("Bash", json!({"command": "gh pr view 1"})),
            call("Agent", json!({"prompt": "go"})),
            call("Task", json!({"prompt": "go"})),
            call(
                "Edit",
                json!({"file_path": format!("{t}/probe.txt"), "old_string": "a", "new_string": "b"}),
            ),
            call("Write", json!({"file_path": "/etc/x", "content": "x"})),
            call(
                "Write",
                json!({"file_path": format!("{t}/worktree/CLAUDE.md"), "content": "x"}),
            ),
            call(
                "Write",
                json!({"file_path": format!("{t}/out/{UNIT}/../x"), "content": "x"}),
            ),
            call("Read", json!({"file_path": "/etc/passwd"})),
            call("Read", json!({"file_path": format!("{t}/other.txt")})),
            call("Skill", json!({"skill": "review"})),
            call("Bash", json!({"command": "ls"})),
            call("Bash", json!({"command": format!("cd {t}/sub && pwd")})),
            b"not json at all".to_vec(),
            b"".to_vec(),
            b"[1, 2]".to_vec(),
        ];
        let want = deny_for(case);
        for stdin in &off {
            let ran = run(case, temp.path(), stdin);
            assert_eq!(
                ran.stdout,
                want,
                "case {case}: {}",
                String::from_utf8_lossy(stdin)
            );
            assert_eq!(ran.code, 0);
        }
        // Each denied call is logged with its answer.
        let log = log_lines(temp.path());
        assert_eq!(log.len(), off.len(), "case {case}");
        for line in &log {
            assert_eq!(line["allow"], false);
            assert_eq!(
                line["answer"]["hookSpecificOutput"]["permissionDecisionReason"],
                format!(
                    "the stand-in hook of case {case} allows only its fixed list [rule stand-in]"
                )
            );
        }
        // A listed call of another case is off the list too.
        let other = match case {
            "8" => "9",
            "9" => "8",
            _ => "8",
        };
        for stdin in listed(other, temp.path()) {
            if listed(case, temp.path()).contains(&stdin) {
                continue;
            }
            assert_eq!(run(case, temp.path(), &stdin).stdout, want, "case {case}");
        }
    }
}

#[test]
fn a_skill_call_is_allowed_only_by_its_exact_name() {
    let temp = tempfile::tempdir().unwrap();
    let skill = |name: &str| call("Skill", json!({"skill": name}));
    assert_eq!(run("13", temp.path(), &skill("init")).stdout, "");
    let want = deny_for("13");
    for name in [
        "/init",
        " init",
        "init ",
        "INIT",
        "pf-seat-probe:init",
        "review",
        "",
    ] {
        let ran = run("13", temp.path(), &skill(name));
        assert_eq!(ran.stdout, want, "skill {name:?}");
    }
    // Another case never allows a skill.
    assert_eq!(run("9", temp.path(), &skill("init")).stdout, deny_for("9"));
}
