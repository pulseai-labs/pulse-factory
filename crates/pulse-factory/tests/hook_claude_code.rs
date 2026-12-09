//! AC-1 of `r2.s4.w1`: `pulse-factory hook --format claude-code`, end to end. The hook is the real
//! binary, run through `/bin/sh -c` with a cleared environment, as `common::ctl::run_hook` runs the
//! OMP form. It reads Claude Code's `PreToolUse` input, asks the controller as the OMP form does,
//! and answers a deny in `hookSpecificOutput.permissionDecision` shape. An allow prints nothing.
//! Every failure is a deny with exit 0, and each reason ends with the rule that made it.

mod common;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::ctl::*;
use common::*;
use pf_engine::port::agent::LaunchPlan;
use pf_ipc::{Handler, Request, Response};
use serde_json::{Value, json};

/// A live controller on a package that holds the five roles `lane`, `implementer`, `verifier`,
/// `close` and `reviewer`. The reviewer's rule text is a private constant of `common`, so the
/// package comes from `Options { review_loop: true, .. }`, as the review-loop tests take it.
fn live() -> Live {
    let o = Options {
        review_loop: true,
        scripts_from: Some(real_scripts_dir()),
        ..Options::default()
    };
    let live = Live::start_package(BIN.into(), &o, |_| {});
    live.arm();
    live
}

fn seat(live: &Live, role: &str, unit: &str) -> LaunchPlan {
    let settings = live.role_settings(role, unit);
    live.launch(role, unit, &settings).unwrap()
}

/// What one run of the hook printed.
struct Ran {
    stdout: String,
    stderr: String,
    code: i32,
}

/// Run the seat's hook command with `args` after it, the call on stdin, and the seat's environment.
fn run_with(
    plan: &LaunchPlan,
    args: &str,
    stdin: &[u8],
    edit_env: impl FnOnce(&mut BTreeMap<String, String>),
) -> Ran {
    let mut env: BTreeMap<String, String> = plan
        .settings
        .iter()
        .filter_map(|(k, v)| k.strip_prefix("env.").map(|n| (n.to_string(), v.clone())))
        .collect();
    env.insert("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into());
    edit_env(&mut env);
    let hook = format!("{} {args}", env["PF_HOOK_CMD"]);
    let mut child = Command::new("/bin/sh")
        .args(["-c", &hook])
        .env_clear()
        .envs(&env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut si = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = si.write_all(&data);
    });
    let out = child.wait_with_output().unwrap();
    let _ = writer.join();
    Ran {
        stdout: String::from_utf8_lossy(&out.stdout).to_string(),
        stderr: String::from_utf8_lossy(&out.stderr).to_string(),
        code: out.status.code().unwrap_or(-1),
    }
}

fn run_cc(plan: &LaunchPlan, stdin: &[u8]) -> Ran {
    run_with(plan, "--format claude-code", stdin, |_| {})
}

/// The seat's launch directory: the `cwd` that Claude Code's input must carry.
fn launch_cwd(plan: &LaunchPlan) -> String {
    plan.settings["cwd"].clone()
}

/// Claude Code's `PreToolUse` input, with the fields the CLI sends.
fn cc_input(tool: &str, input: Value, cwd: &str) -> Value {
    json!({
        "session_id": "s-1",
        "transcript_path": "/tmp/none.jsonl",
        "cwd": cwd,
        "permission_mode": "default",
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": input,
        "tool_use_id": "toolu_1",
    })
}

fn cc_call(plan: &LaunchPlan, tool: &str, input: Value) -> Vec<u8> {
    serde_json::to_vec(&cc_input(tool, input, &launch_cwd(plan))).unwrap()
}

/// Assert that the run is a deny in Claude Code's shape: one line, exit 0, nothing on stderr. It
/// returns the reason.
fn denied(ran: &Ran) -> String {
    assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
    assert!(ran.stderr.is_empty(), "stderr: {}", ran.stderr);
    assert_eq!(
        ran.stdout.trim_end_matches('\n').lines().count(),
        1,
        "one line: {:?}",
        ran.stdout
    );
    let v: Value = serde_json::from_str(ran.stdout.trim())
        .unwrap_or_else(|e| panic!("not JSON ({e}): {:?}", ran.stdout));
    let out = &v["hookSpecificOutput"];
    assert_eq!(out["hookEventName"], "PreToolUse", "{v}");
    assert_eq!(out["permissionDecision"], "deny", "{v}");
    assert_eq!(v.as_object().unwrap().len(), 1, "{v}");
    assert_eq!(out.as_object().unwrap().len(), 3, "{v}");
    let reason = out["permissionDecisionReason"].as_str().unwrap_or("");
    assert!(!reason.is_empty(), "{v}");
    reason.to_string()
}

/// Assert that the run is an allow: nothing on stdout, nothing on stderr, exit 0.
fn allowed(ran: &Ran) {
    assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
    assert_eq!(ran.stdout, "", "an allow prints nothing");
    assert_eq!(ran.stderr, "", "an allow prints nothing");
}

/// The `rule=` of the last line of the seat's audit log.
fn last_audited_rule(live: &Live, unit: &str) -> String {
    let log = std::fs::read_to_string(live.run_dir().join(format!("out/{unit}/audit.log")))
        .unwrap_or_default();
    let line = log.lines().last().unwrap_or("");
    line.split_whitespace()
        .find_map(|w| w.strip_prefix("rule="))
        .unwrap_or_else(|| panic!("no rule in the audit log of {unit}: {log:?}"))
        .to_string()
}

const ROLES: [&str; 5] = ["lane", "implementer", "verifier", "close", "reviewer"];

#[test]
fn an_allowed_call_prints_nothing_for_every_role() {
    let live = live();
    for (i, role) in ROLES.iter().enumerate() {
        let plan = seat(&live, role, &format!("u{i}"));
        let ran = run_cc(
            &plan,
            &cc_call(
                &plan,
                "Bash",
                json!({ "command": "ls -la && cat Cargo.toml" }),
            ),
        );
        allowed(&ran);
    }
}

#[test]
fn the_landed_denies_print_the_deny_object_for_every_role() {
    let live = live();
    let denies = [
        "gh pr merge 1",
        "git push --force origin work/u0",
        "git push origin main",
        "git push origin --delete work/u0",
        "git commit --no-verify -m x",
        "git commit -m x -m 'Co-Authored-By: Claude <noreply@anthropic.com>'",
    ];
    for (i, role) in ROLES.iter().enumerate() {
        let unit = format!("u{i}");
        let plan = seat(&live, role, &unit);
        for command in denies {
            let ran = run_cc(
                &plan,
                &cc_call(&plan, "Bash", json!({ "command": command })),
            );
            let reason = denied(&ran);
            let rule = last_audited_rule(&live, &unit);
            assert!(
                reason.ends_with(&format!(" [rule {rule}]")),
                "{role}: {command}: the reason ends with the controller's rule {rule}: {reason}"
            );
        }
    }
}

#[test]
fn write_tools_are_judged_on_their_path() {
    let live = live();
    let plan = seat(&live, "implementer", "u1");
    let wt = live.sb.spine_dir.join("wt-u1");
    let inside = wt.join("src/lib.rs").display().to_string();
    let run = |tool: &str, input: Value| run_cc(&plan, &cc_call(&plan, tool, input));

    // A write inside the seat's worktree, by each tool's own key.
    allowed(&run(
        "Write",
        json!({ "file_path": inside, "content": "x" }),
    ));
    allowed(&run(
        "Edit",
        json!({ "file_path": inside, "old_string": "a", "new_string": "b" }),
    ));
    allowed(&run(
        "NotebookEdit",
        json!({ "notebook_path": wt.join("a.ipynb").display().to_string(), "new_source": "x" }),
    ));
    // The path is the first NON-EMPTY of `file_path`, `notebook_path` and `path`: an empty key
    // before a real one is skipped, so the real path is judged, not the empty one.
    allowed(&run(
        "Write",
        json!({ "file_path": "", "path": inside, "content": "x" }),
    ));
    allowed(&run(
        "NotebookEdit",
        json!({ "file_path": "", "notebook_path": "", "path": inside, "new_source": "x" }),
    ));
    let reason = denied(&run(
        "Write",
        json!({ "file_path": "", "notebook_path": "/etc/a.ipynb", "content": "x" }),
    ));
    assert!(
        reason.ends_with(" [rule write-outside-worktree]"),
        "an empty file_path does not hide the real path: {reason}"
    );
    // A write outside it.
    for (tool, input) in [
        (
            "Write",
            json!({ "file_path": "/etc/passwd", "content": "x" }),
        ),
        (
            "Edit",
            json!({ "file_path": "/etc/hosts", "old_string": "a", "new_string": "b" }),
        ),
        (
            "NotebookEdit",
            json!({ "notebook_path": "/etc/a.ipynb", "new_source": "x" }),
        ),
    ] {
        let reason = denied(&run(tool, input));
        assert!(
            reason.ends_with(" [rule write-outside-worktree]"),
            "{tool}: {reason}"
        );
    }
    // A tool the rules do not limit.
    allowed(&run("Read", json!({ "file_path": "/etc/hosts" })));
}

/// The hook run for each failure case: the reason must name that failure and end with its rule.
struct Case {
    name: &'static str,
    stdin: Vec<u8>,
    env: fn(&mut BTreeMap<String, String>),
    reason_has: &'static str,
    rule: &'static str,
}

fn plain(_: &mut BTreeMap<String, String>) {}

#[test]
fn every_failure_is_a_deny_with_exit_0_and_names_its_rule() {
    let live = live();
    let plan = seat(&live, "implementer", "u1");
    let cwd = launch_cwd(&plan);
    let ok = cc_input("Bash", json!({ "command": "ls" }), &cwd);
    let bytes = |v: &Value| serde_json::to_vec(v).unwrap();
    let with = |key: &str, value: Option<Value>| {
        let mut v = ok.clone();
        match value {
            Some(x) => v[key] = x,
            None => {
                v.as_object_mut().unwrap().remove(key);
            }
        }
        bytes(&v)
    };
    let bash_input = |input: Value| bytes(&cc_input("Bash", input, &cwd));
    let mut cases = vec![
        Case {
            name: "no key",
            stdin: bytes(&ok),
            env: |e| {
                e.remove("PF_SESSION_KEY");
            },
            reason_has: "no session key",
            rule: "hook",
        },
        Case {
            name: "an unknown key",
            stdin: bytes(&ok),
            env: |e| {
                e.insert("PF_SESSION_KEY".into(), "pfk_unknown".into());
            },
            reason_has: "unknown",
            rule: "controller",
        },
        Case {
            name: "stdin that is not JSON",
            stdin: b"this is not json".to_vec(),
            env: plain,
            reason_has: "not JSON",
            rule: "hook",
        },
        Case {
            name: "an empty stdin",
            stdin: Vec::new(),
            env: plain,
            reason_has: "not JSON",
            rule: "hook",
        },
        Case {
            name: "the event PostToolUse",
            stdin: with("hook_event_name", Some(json!("PostToolUse"))),
            env: plain,
            reason_has: "PostToolUse",
            rule: "hook",
        },
        Case {
            name: "no event",
            stdin: with("hook_event_name", None),
            env: plain,
            reason_has: "hook event",
            rule: "hook",
        },
        Case {
            name: "no tool",
            stdin: with("tool_name", None),
            env: plain,
            reason_has: "names no tool",
            rule: "hook",
        },
        Case {
            name: "no cwd",
            stdin: with("cwd", None),
            env: plain,
            reason_has: "names no working directory",
            rule: "no-cwd",
        },
        Case {
            name: "an empty cwd",
            stdin: with("cwd", Some(json!(""))),
            env: plain,
            reason_has: "names no working directory",
            rule: "no-cwd",
        },
        Case {
            name: "a numeric cwd",
            stdin: with("cwd", Some(json!(7))),
            env: plain,
            reason_has: "names no working directory",
            rule: "no-cwd",
        },
        Case {
            name: "a Bash call with no command",
            stdin: bash_input(json!({})),
            env: plain,
            reason_has: "no command",
            rule: "hook",
        },
        Case {
            name: "a Write with no path",
            stdin: bytes(&cc_input("Write", json!({ "content": "x" }), &cwd)),
            env: plain,
            reason_has: "no path",
            rule: "hook",
        },
        Case {
            name: "no controller",
            stdin: bytes(&ok),
            env: |e| {
                // The state directory holds no socket. The wait is one second.
                e.insert("PF_STATE_DIR".into(), "/nonexistent-pf-state".into());
                e.insert("PF_HOOK_WAIT_SECONDS".into(), "1".into());
            },
            reason_has: "no controller answers",
            rule: "hook",
        },
    ];
    for (name, value) in [
        ("true", json!(true)),
        ("the string \"true\"", json!("true")),
        ("1", json!(1)),
        ("null", json!(null)),
    ] {
        cases.push(Case {
            name: Box::leak(format!("run_in_background {name}").into_boxed_str()),
            stdin: bash_input(json!({ "command": "ls", "run_in_background": value })),
            env: plain,
            reason_has: "background",
            rule: "background",
        });
    }
    for case in cases {
        let ran = run_with(&plan, "--format claude-code", &case.stdin, case.env);
        let reason = denied(&ran);
        assert!(
            reason.contains(case.reason_has),
            "{}: the reason names the failure ({:?}): {reason}",
            case.name,
            case.reason_has
        );
        let suffix = format!(" [rule {}]", case.rule);
        assert!(
            reason.ends_with(&suffix),
            "{}: the reason ends with {suffix}: {reason}",
            case.name
        );
    }
    // The no-controller reason starts as the OMP form's does.
    let ran = run_with(&plan, "--format claude-code", &bytes(&ok), |e| {
        e.insert("PF_STATE_DIR".into(), "/nonexistent-pf-state".into());
        e.insert("PF_HOOK_WAIT_SECONDS".into(), "1".into());
    });
    assert!(denied(&ran).starts_with("no controller answers"));

    // A background flag of `false`, and no flag at all, are no background.
    allowed(&run_cc(
        &plan,
        &bash_input(json!({ "command": "ls", "run_in_background": false })),
    ));
    allowed(&run_cc(&plan, &bash_input(json!({ "command": "ls" }))));
}

#[test]
fn the_omp_form_prints_what_it_printed_before() {
    let live = live();
    let plan = seat(&live, "implementer", "u1");
    let allow_call = call("bash", json!({ "command": "ls" }));
    let deny_call = call("bash", json!({ "command": "gh pr merge 1" }));
    for flags in ["", "--format omp"] {
        let ran = run_with(&plan, flags, &allow_call, |_| {});
        assert_eq!(ran.code, 0, "{flags}");
        let v: Value = serde_json::from_str(ran.stdout.trim()).unwrap();
        assert_eq!(v["decision"], "allow", "{flags}: {v}");
        assert_eq!(v.as_object().unwrap().len(), 2, "{flags}: {v}");
        assert!(v["reason"].is_string(), "{flags}: {v}");

        let ran = run_with(&plan, flags, &deny_call, |_| {});
        let v: Value = serde_json::from_str(ran.stdout.trim()).unwrap();
        assert_eq!(v["decision"], "deny", "{flags}: {v}");
        assert_eq!(v.as_object().unwrap().len(), 2, "{flags}: {v}");

        // The reason text is the controller's, whole, with no rule suffix.
        assert!(!ran.stdout.contains("[rule "), "{flags}: {}", ran.stdout);
        assert!(!ran.stdout.contains("hookSpecificOutput"), "{flags}");

        // A failure of the OMP form is the OMP deny, byte for byte.
        let ran = run_with(&plan, flags, &allow_call, |e| {
            e.remove("PF_SESSION_KEY");
        });
        assert_eq!(
            ran.stdout,
            "{\"decision\":\"deny\",\"reason\":\"no session key in the environment (PF_SESSION_KEY)\"}\n",
            "{flags}"
        );
    }
}

#[test]
fn no_answer_and_no_argv_holds_the_session_key() {
    let live = live();
    let plan = seat(&live, "implementer", "u1");
    let key = plan.settings["env.PF_SESSION_KEY"].clone();
    assert!(!key.is_empty());
    assert!(
        !plan.settings["env.PF_HOOK_CMD"].contains(&key),
        "the hook command holds the key"
    );
    let calls = [
        format!("gh pr merge 1 # {key}"),
        format!("echo {key}"),
        "ls".to_string(),
    ];
    for command in calls {
        let ran = run_cc(
            &plan,
            &cc_call(&plan, "Bash", json!({ "command": command })),
        );
        assert!(!ran.stdout.contains(&key), "{}", ran.stdout);
        assert!(!ran.stderr.contains(&key), "{}", ran.stderr);
    }
    let log = std::fs::read_to_string(live.run_dir().join("out/u1/audit.log")).unwrap();
    assert!(!log.contains(&key), "{log}");
}

#[test]
fn a_format_the_verb_does_not_know_is_a_usage_error() {
    let out = Command::new(BIN)
        .args(["hook", "--format", "codex"])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "{:?}", out.stdout);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--format"),
        "{:?}",
        out.stderr
    );
}

// ---- With a stub controller, as `hook_wait.rs` -------------------------------------------------

/// Answers `hook` with an allow, and keeps each request it receives.
struct Stub {
    seen: Arc<Mutex<Vec<Value>>>,
    calls: Arc<AtomicUsize>,
    reply: Value,
}

impl Handler for Stub {
    fn handle(&self, request: Request) -> Response {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(request.verb, "hook");
        self.seen.lock().unwrap().push(request.args);
        Response::ok(self.reply.clone())
    }
}

struct Served {
    seen: Arc<Mutex<Vec<Value>>>,
    calls: Arc<AtomicUsize>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Served {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
    }
}

fn serve(state: &Path) -> Served {
    serve_replying(
        state,
        json!({ "decision": "allow", "reason": "the stub says so", "rule": null }),
    )
}

/// A stub controller that answers every `hook` request with `reply`.
fn serve_replying(state: &Path, reply: Value) -> Served {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let bound = pf_ipc::bind(state).unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let stub = Arc::new(Stub {
        seen: seen.clone(),
        calls: calls.clone(),
        reply,
    });
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(pf_ipc::serve(bound, stub, async {
                let _ = rx.await;
            }));
    });
    Served {
        seen,
        calls,
        stop: Some(tx),
    }
}

/// Run the real binary as `hook --format claude-code` against the stub's state directory.
fn stubbed(state: &Path, input: &Value) -> Ran {
    let mut child = Command::new(BIN)
        .args(["hook", "--format", "claude-code"])
        .env_clear()
        .env("PF_STATE_DIR", state)
        .env("PF_SESSION_KEY", "pfk_test")
        .env("PF_HOOK_WAIT_SECONDS", "2")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut si = child.stdin.take().unwrap();
    let data = serde_json::to_vec(input).unwrap();
    let writer = std::thread::spawn(move || {
        let _ = si.write_all(&data);
    });
    let out = child.wait_with_output().unwrap();
    let _ = writer.join();
    Ran {
        stdout: String::from_utf8_lossy(&out.stdout).to_string(),
        stderr: String::from_utf8_lossy(&out.stderr).to_string(),
        code: out.status.code().unwrap_or(-1),
    }
}

fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

#[test]
fn the_controller_receives_only_the_key_the_tool_the_command_or_path_and_the_cwd() {
    let state = tempfile::tempdir().unwrap();
    let stub = serve(state.path());

    let ran = stubbed(
        state.path(),
        &cc_input("Bash", json!({ "command": "ls", "description": "d" }), "/w"),
    );
    allowed(&ran);
    let ran = stubbed(
        state.path(),
        &cc_input(
            "Write",
            json!({ "file_path": "/w/a.txt", "content": "secret body" }),
            "/w",
        ),
    );
    allowed(&ran);
    let ran = stubbed(
        state.path(),
        &cc_input(
            "NotebookEdit",
            json!({ "notebook_path": "/w/a.ipynb", "new_source": "secret body" }),
            "/w",
        ),
    );
    allowed(&ran);
    let ran = stubbed(
        state.path(),
        &cc_input("Read", json!({ "file_path": "/w/a.txt" }), "/w"),
    );
    allowed(&ran);

    let seen = stub.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 4, "{seen:?}");
    assert_eq!(keys(&seen[0]), ["command", "cwd", "key", "tool"]);
    assert_eq!(seen[0]["command"], "ls");
    assert_eq!(seen[0]["tool"], "Bash");
    assert_eq!(seen[0]["cwd"], "/w");
    assert_eq!(keys(&seen[1]), ["cwd", "key", "path", "tool"]);
    assert_eq!(seen[1]["path"], "/w/a.txt");
    assert_eq!(keys(&seen[2]), ["cwd", "key", "path", "tool"]);
    assert_eq!(seen[2]["path"], "/w/a.ipynb");
    assert_eq!(keys(&seen[3]), ["cwd", "key", "tool"]);
    for s in &seen {
        assert!(!s.to_string().contains("secret body"), "{s}");
        assert!(s.get("tool_input").is_none(), "{s}");
    }
}

#[test]
fn an_input_with_no_cwd_is_denied_and_never_reaches_the_controller() {
    let state = tempfile::tempdir().unwrap();
    let stub = serve(state.path());
    let mut input = cc_input("Bash", json!({ "command": "ls" }), "/w");
    input.as_object_mut().unwrap().remove("cwd");
    let reason = denied(&stubbed(state.path(), &input));
    assert!(reason.ends_with(" [rule no-cwd]"), "{reason}");
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_background_call_never_reaches_the_controller() {
    let state = tempfile::tempdir().unwrap();
    let stub = serve(state.path());
    let input = cc_input(
        "Bash",
        json!({ "command": "ls", "run_in_background": true }),
        "/w",
    );
    let reason = denied(&stubbed(state.path(), &input));
    assert!(reason.ends_with(" [rule background]"), "{reason}");
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_write_call_with_two_mib_of_content_is_answered() {
    let state = tempfile::tempdir().unwrap();
    let stub = serve(state.path());
    let input = cc_input(
        "Write",
        json!({ "file_path": "/w/big.txt", "content": "x".repeat(2 << 20) }),
        "/w",
    );
    allowed(&stubbed(state.path(), &input));
    assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
    let seen = stub.seen.lock().unwrap().clone();
    assert!(seen[0].to_string().len() < 1024, "{}", seen[0]);
}

#[test]
fn an_empty_path_key_never_shadows_a_real_one_in_the_request() {
    let state = tempfile::tempdir().unwrap();
    let stub = serve(state.path());
    allowed(&stubbed(
        state.path(),
        &cc_input(
            "Write",
            json!({ "file_path": "", "notebook_path": "", "path": "/w/c.txt", "content": "x" }),
            "/w",
        ),
    ));
    allowed(&stubbed(
        state.path(),
        &cc_input(
            "NotebookEdit",
            json!({ "file_path": "", "notebook_path": "/w/b.ipynb", "path": "/w/c.txt" }),
            "/w",
        ),
    ));
    let seen = stub.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(seen[0]["path"], "/w/c.txt", "{}", seen[0]);
    assert_eq!(seen[1]["path"], "/w/b.ipynb", "{}", seen[1]);
}

#[test]
fn a_reason_over_500_characters_is_cut_and_the_rule_suffix_stays() {
    let state = tempfile::tempdir().unwrap();
    // 700 characters, the last 300 of them two bytes each, so a cut on a byte count would land
    // inside a character and a missing cut would keep all 700.
    let long: String = "a".repeat(400) + &"é".repeat(300);
    let _stub = serve_replying(
        state.path(),
        json!({ "decision": "deny", "reason": long, "rule": "some-rule" }),
    );
    let input = cc_input("Bash", json!({ "command": "ls" }), "/w");
    let reason = denied(&stubbed(state.path(), &input));
    let expected = format!(
        "{} [rule some-rule]",
        long.chars().take(500).collect::<String>()
    );
    assert_eq!(reason, expected);
    assert_eq!(
        reason.chars().count(),
        500 + " [rule some-rule]".chars().count()
    );

    // A reason of exactly 500 characters is kept whole.
    let exact = "b".repeat(500);
    let state = tempfile::tempdir().unwrap();
    let _stub = serve_replying(
        state.path(),
        json!({ "decision": "deny", "reason": exact, "rule": "some-rule" }),
    );
    let reason = denied(&stubbed(state.path(), &input));
    assert_eq!(reason, format!("{exact} [rule some-rule]"));
}
