//! AC-7 of `r2.s4.w1`: the controller holds a call's directory to the seat's launch directory. A
//! hook form that reports the call's `cwd` (the Claude Code form) is denied with the rule
//! `cwd-outside-launch` when that directory is not the seat's own, and the deny is one audit line.
//! The OMP form reports no `cwd`, so the check does not run for it. A live controller, as
//! `hook_verb.rs`.

mod common;

use common::ctl::*;
use common::*;
use pf_engine::port::agent::LaunchPlan;
use serde_json::{Value, json};

/// A `close` seat: its launch `cwd` is the repo and its push directory is its worktree.
fn close_seat(live: &Live) -> LaunchPlan {
    let settings = live.role_settings("close", "u1");
    live.launch("close", "u1", &settings).unwrap()
}

/// Claude Code's `PreToolUse` input for a `Bash` call run in `cwd`.
fn cc_bash(command: &str, cwd: &std::path::Path) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "session_id": "s-1",
        "transcript_path": "/tmp/none.jsonl",
        "cwd": cwd.display().to_string(),
        "permission_mode": "default",
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": command },
        "tool_use_id": "toolu_1",
    }))
    .unwrap()
}

/// Run the Claude Code form of the hook. It returns what the hook printed and its exit code.
fn run_cc(plan: &LaunchPlan, stdin: &[u8]) -> (String, i32) {
    run_hook(plan, stdin, |e| {
        let hook = e.get_mut("PF_HOOK_CMD").unwrap();
        hook.push_str(" --format claude-code");
    })
}

/// The reason of a Claude Code deny, or `None` for an allow (no output).
fn reason_of(out: &str, code: i32) -> Option<String> {
    assert_eq!(code, 0, "{out}");
    if out.is_empty() {
        return None;
    }
    let v: Value = serde_json::from_str(out).unwrap_or_else(|e| panic!("not JSON ({e}): {out:?}"));
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny", "{v}");
    Some(
        v["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .to_string(),
    )
}

fn audit_lines(live: &Live) -> Vec<String> {
    std::fs::read_to_string(live.run_dir().join("out/u1/audit.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// Run `command` in `cwd` and assert the deny `cwd-outside-launch`: the reason names both
/// directories and ends with the rule, and the call adds one audit line that names the rule and
/// no key.
fn assert_outside(live: &Live, plan: &LaunchPlan, command: &str, cwd: &std::path::Path) {
    let key = plan.settings["env.PF_SESSION_KEY"].clone();
    let before = audit_lines(live).len();
    let (out, code) = run_cc(plan, &cc_bash(command, cwd));
    let reason =
        reason_of(&out, code).unwrap_or_else(|| panic!("{command} in {cwd:?} was allowed"));
    assert!(
        reason.ends_with(" [rule cwd-outside-launch]"),
        "{command} in {cwd:?}: {reason}"
    );
    assert!(reason.contains(&cwd.display().to_string()), "{reason}");
    assert!(reason.contains(&plan.settings["cwd"]), "{reason}");
    assert!(!out.contains(&key), "{out}");
    let lines = audit_lines(live);
    assert_eq!(
        lines.len(),
        before + 1,
        "one audit line for the deny: {lines:?}"
    );
    let line = lines.last().unwrap();
    assert!(
        line.contains("outcome=deny") && line.contains("rule=cwd-outside-launch"),
        "{line}"
    );
    assert!(!line.contains(&key), "{line}");
}

#[test]
fn a_call_from_the_launch_directory_is_judged_as_before() {
    let live = Live::start();
    live.arm();
    let plan = close_seat(&live);
    let launch = std::path::PathBuf::from(&plan.settings["cwd"]);
    assert_eq!(launch, live.sb.repo);
    let (out, code) = run_cc(&plan, &cc_bash("git status", &launch));
    assert_eq!(reason_of(&out, code), None, "an allow prints nothing");
    // The rules still judge the call: a merge from the launch directory is their deny.
    let (out, code) = run_cc(&plan, &cc_bash("gh pr merge 1", &launch));
    let reason = reason_of(&out, code).expect("the merge is denied");
    assert!(!reason.contains("cwd-outside-launch"), "{reason}");
}

#[test]
fn a_call_from_another_directory_is_denied_before_the_rules() {
    let live = Live::start();
    live.arm();
    let plan = close_seat(&live);
    let other = tempfile::tempdir().unwrap();
    assert_outside(&live, &plan, "git status", other.path());
    // The worktree is the seat's push directory, and still not its launch directory.
    assert_outside(&live, &plan, "git status", &live.sb.spine_dir.join("wt-u1"));
}

#[test]
fn a_directory_that_does_not_exist_is_denied() {
    let live = Live::start();
    live.arm();
    let plan = close_seat(&live);
    let missing = live.sb.root.path().join("no-such-directory");
    assert!(!missing.exists());
    assert_outside(&live, &plan, "git status", &missing);
}

#[test]
fn a_symlink_to_another_directory_is_denied_and_a_symlink_to_the_launch_directory_is_allowed() {
    let live = Live::start();
    live.arm();
    let plan = close_seat(&live);
    let links = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();

    let to_other = links.path().join("to-other");
    std::os::unix::fs::symlink(other.path(), &to_other).unwrap();
    assert_outside(&live, &plan, "git status", &to_other);

    // Both sides are made canonical, so a link to the launch directory is the launch directory.
    let to_launch = links.path().join("to-launch");
    std::os::unix::fs::symlink(&live.sb.repo, &to_launch).unwrap();
    let before = audit_lines(&live).len();
    let (out, code) = run_cc(&plan, &cc_bash("git status", &to_launch));
    assert_eq!(reason_of(&out, code), None, "{out}");
    assert_eq!(audit_lines(&live).len(), before + 1, "the allow is audited");
    assert!(
        audit_lines(&live).last().unwrap().contains("outcome=allow"),
        "{:?}",
        audit_lines(&live)
    );
}

#[test]
fn a_push_from_another_clone_is_denied_before_the_rules_judge_its_branch() {
    let live = Live::start();
    live.arm();
    let plan = close_seat(&live);
    // Another clone of the repo: `git push` with no target reads the branch of the directory it
    // runs in, so the rules must not judge it from there.
    let clone = tempfile::tempdir().unwrap();
    git(clone.path(), &["init", "--quiet", "--initial-branch=main"]);
    assert_outside(&live, &plan, "git push", clone.path());
}

#[test]
fn the_omp_form_sends_no_cwd_and_is_judged_as_it_is_today() {
    let live = Live::start();
    live.arm();
    let plan = close_seat(&live);
    let omp = |command: &str| {
        let (out, code) = run_hook(&plan, &call("bash", json!({ "command": command })), |_| {});
        assert_eq!(code, 0, "{out}");
        decision(&out)
    };
    assert_eq!(omp("git status")["decision"], "allow");
    assert_eq!(omp("gh pr merge 1")["decision"], "deny");
    // As `hook_verb.rs`: the seat's push is judged on the directory it runs in.
    let wt = live.sb.spine_dir.join("wt-u1");
    assert_eq!(
        omp(&format!("git -C {} push origin work/u1", wt.display()))["decision"],
        "allow"
    );
    assert_eq!(omp("git push origin work/u1")["decision"], "deny");
    for line in audit_lines(&live) {
        assert!(!line.contains("cwd-outside-launch"), "{line}");
    }
}
