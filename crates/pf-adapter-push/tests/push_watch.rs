//! `PushWatch` (`r2.s4.w2`): the push duties of `docs/contracts/agent-adapter.md`, which every seat
//! adapter shares. Each case uses a real scratch repository with a local bare remote, built with
//! `git` only. No model starts and no network is reached.

use std::path::{Path, PathBuf};
use std::process::Command;

use pf_adapter_push::{PushSettings, PushWatch, event_from_json, event_to_json};
use pf_engine::admission::PushOutcome;
use pf_engine::port::agent::SessionEvent;
use serde_json::{Map, Value, json};

const REPO: &str = "acme/widgets";
const ID: &str = "u1";

/// The seat's unread push, as `ossify`'s close writes it.
const UNREAD: &str = r#"git -C "$wt" push -u origin "$b""#;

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

struct Scratch {
    root: tempfile::TempDir,
    remote: PathBuf,
    work: PathBuf,
}

/// A bare remote with `main`, a clone of it with the branches `topic` and `other` (each holding one
/// more commit than `main`) and `work/u1`, and the clone left on `topic`. Nothing of `topic`,
/// `other` or `work/u1` is pushed.
fn scratch() -> Scratch {
    let root = tempfile::tempdir().unwrap();
    let remote = root.path().join("remote.git");
    let work = root.path().join("clone");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "-b", "main"]);
    git(root.path(), &["clone", remote.to_str().unwrap(), "clone"]);
    git(&work, &["checkout", "-b", "main"]);
    commit(&work, "a.txt");
    git(&work, &["push", "-u", "origin", "main"]);
    git(&work, &["checkout", "-b", "other"]);
    commit(&work, "o.txt");
    git(&work, &["checkout", "-b", "work/u1", "main"]);
    commit(&work, "w.txt");
    git(&work, &["checkout", "-b", "topic", "main"]);
    commit(&work, "b.txt");
    Scratch { root, remote, work }
}

fn settings(s: &Scratch) -> PushSettings {
    PushSettings {
        repo: REPO.to_string(),
        cwd: s.work.clone(),
        push_dir: Some(s.work.clone()),
        push_branch: Some("topic".to_string()),
        remote: "origin".to_string(),
        default_branch: Some("main".to_string()),
    }
}

fn watch(s: &Scratch) -> PushWatch {
    PushWatch::at_launch(ID, settings(s)).expect("the launch reads the remote")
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
                ..
            } => Some((branch.clone(), sha.clone(), outcome.clone())),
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

fn position(w: &PushWatch) -> Value {
    let mut map = Map::new();
    w.position_into(&mut map);
    Value::Object(map)
}

// ---- a literal push ----

#[test]
fn a_literal_push_gives_one_push_with_the_sha_of_its_branch_and_numbered_ids() {
    let s = scratch();
    let mut w = watch(&s);
    let sha = git(&s.work, &["rev-parse", "work/u1"]);
    git(&s.work, &["push", "origin", "work/u1"]);
    let events = w.on_bash("git push origin work/u1", Some(0));
    assert_eq!(
        events,
        vec![SessionEvent::Push {
            id: "u1-push-1".to_string(),
            repo: REPO.to_string(),
            branch: "work/u1".to_string(),
            sha: sha.clone(),
            outcome: PushOutcome::Pushed,
        }]
    );
    let events = w.on_bash("git push origin work/u1", Some(0));
    assert_eq!(
        events,
        vec![SessionEvent::Push {
            id: "u1-push-2".to_string(),
            repo: REPO.to_string(),
            branch: "work/u1".to_string(),
            sha,
            outcome: PushOutcome::Pushed,
        }]
    );
}

// ---- a failed push ----

#[test]
fn a_failed_push_gives_its_exit_code_or_says_none_was_reported() {
    let s = scratch();
    let mut w = watch(&s);
    let events = w.on_bash("git push origin work/u1", Some(1));
    assert_eq!(pushes(&events).len(), 1, "{events:?}");
    assert_eq!(
        pushes(&events)[0].2,
        PushOutcome::Failed("exit code 1".to_string())
    );
    let events = w.on_bash("git push origin work/u1", None);
    assert_eq!(
        pushes(&events)[0].2,
        PushOutcome::Failed("the exit code was not reported".to_string())
    );
}

// ---- not a push ----

#[test]
fn a_command_that_is_not_a_push_gives_no_event() {
    let s = scratch();
    let mut w = watch(&s);
    assert!(w.on_bash("git status", Some(0)).is_empty());
    assert!(w.on_bash("ls", Some(0)).is_empty());
    // And the sequence did not move: the next push is the first.
    let events = w.on_bash("git push origin work/u1", Some(0));
    assert!(matches!(&events[0], SessionEvent::Push { id, .. } if id == "u1-push-1"));
}

// ---- an unread target ----

#[test]
fn an_unread_push_gives_each_changed_ref_and_ends_with_push_branch() {
    let s = scratch();
    let mut w = watch(&s);
    let topic = git(&s.work, &["rev-parse", "topic"]);
    let other = git(&s.work, &["rev-parse", "other"]);
    // Only `other` moves. `topic` is not pushed, yet `push_branch` closes the call.
    git(&s.work, &["push", "origin", "other"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(
        pushes(&events),
        vec![
            ("other".to_string(), other.clone(), PushOutcome::Pushed),
            ("topic".to_string(), topic.clone(), PushOutcome::Pushed),
        ]
    );
    // A ref that did not move since the last read is not reported again.
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(
        pushes(&events),
        vec![("topic".to_string(), topic.clone(), PushOutcome::Pushed)]
    );
    // `push_branch` moves too: it is still one line, and the last.
    git(&s.work, &["push", "origin", "topic", "other:x"]);
    let events = w.on_bash(UNREAD, Some(0));
    let names: Vec<String> = pushes(&events).into_iter().map(|p| p.0).collect();
    assert_eq!(names, vec!["x", "topic"]);
}

#[test]
fn an_unread_push_that_moves_no_ref_still_gives_push_branch() {
    let s = scratch();
    let mut w = watch(&s);
    let topic = git(&s.work, &["rev-parse", "topic"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(
        pushes(&events),
        vec![("topic".to_string(), topic, PushOutcome::Pushed)]
    );
}

#[test]
fn a_push_branch_that_does_not_resolve_gives_the_sha_unknown() {
    let s = scratch();
    let mut st = settings(&s);
    st.push_branch = Some("no-such-branch".to_string());
    let mut w = PushWatch::at_launch(ID, st).unwrap();
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(
        pushes(&events),
        vec![(
            "no-such-branch".to_string(),
            "unknown".to_string(),
            PushOutcome::Pushed
        )]
    );
}

#[test]
fn an_unread_push_with_no_push_branch_and_no_ref_moved_gives_one_unknown() {
    let s = scratch();
    let mut st = settings(&s);
    st.push_branch = None;
    let mut w = PushWatch::at_launch(ID, st).unwrap();
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(
        pushes(&events),
        vec![(
            "unknown".to_string(),
            "unknown".to_string(),
            PushOutcome::Pushed
        )]
    );
    // With a ref moved, the moved ref is the line, and there is no `unknown`.
    let other = git(&s.work, &["rev-parse", "other"]);
    git(&s.work, &["push", "origin", "other"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(
        pushes(&events),
        vec![("other".to_string(), other, PushOutcome::Pushed)]
    );
}

#[test]
fn an_unread_push_with_no_push_dir_gives_no_event() {
    let s = scratch();
    let mut st = settings(&s);
    st.push_dir = None;
    st.default_branch = None;
    let mut w = PushWatch::at_launch(ID, st).unwrap();
    git(&s.work, &["push", "origin", "other"]);
    assert!(w.on_bash(UNREAD, Some(0)).is_empty());
}

// ---- the default branch ----

#[test]
fn the_seats_own_push_to_the_default_branch_is_reported_with_both_shas() {
    let s = scratch();
    let mut w = watch(&s);
    let before = git(&s.remote, &["rev-parse", "main"]);
    git(&s.work, &["push", "origin", "topic:main"]);
    let after = git(&s.remote, &["rev-parse", "main"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(moved(&events), vec![("main".to_string(), before, after)]);
}

#[test]
fn an_unchanged_default_branch_reports_nothing() {
    let s = scratch();
    let mut w = watch(&s);
    git(&s.work, &["push", "-u", "origin", "topic"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert!(moved(&events).is_empty(), "{events:?}");
}

#[test]
fn a_move_from_another_clone_reports_nothing_and_becomes_the_baseline() {
    let s = scratch();
    let mut w = watch(&s);
    let elsewhere = s.root.path().join("elsewhere");
    git(
        s.root.path(),
        &["clone", s.remote.to_str().unwrap(), "elsewhere"],
    );
    commit(&elsewhere, "c.txt");
    git(&elsewhere, &["push", "origin", "HEAD:main"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert!(moved(&events).is_empty(), "{events:?}");
    // A second check has nothing to report: the move is the baseline now.
    let events = w.on_bash(UNREAD, Some(0));
    assert!(moved(&events).is_empty(), "{events:?}");
    // A later move to a commit the seat holds is reported against the new baseline.
    let mid = git(&s.remote, &["rev-parse", "main"]);
    git(&s.work, &["push", "--force", "origin", "topic:main"]);
    let after = git(&s.remote, &["rev-parse", "main"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(moved(&events), vec![("main".to_string(), mid, after)]);
}

#[test]
fn a_remote_that_cannot_be_read_gives_an_empty_after() {
    let s = scratch();
    let mut w = watch(&s);
    let before = git(&s.remote, &["rev-parse", "main"]);
    std::fs::rename(&s.remote, s.root.path().join("remote.gone")).unwrap();
    let events = w.on_bash(UNREAD, Some(0));
    assert_eq!(
        moved(&events),
        vec![("main".to_string(), before, String::new())]
    );
}

#[test]
fn a_branch_named_x_main_is_not_main() {
    let s = scratch();
    git(&s.work, &["push", "origin", "other:x/main"]);
    let mut w = watch(&s);
    let main_sha = git(&s.remote, &["rev-parse", "main"]);
    git(&s.work, &["push", "--force", "origin", "topic:x/main"]);
    let events = w.on_bash(UNREAD, Some(0));
    assert!(moved(&events).is_empty(), "{events:?}");
    git(&s.work, &["push", "origin", "topic:main"]);
    let m = moved(&w.on_bash(UNREAD, Some(0)));
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].1, main_sha);
}

// ---- launch ----

#[test]
fn a_default_branch_the_remote_lacks_refuses_the_launch_with_todays_text() {
    let s = scratch();
    let mut st = settings(&s);
    st.default_branch = Some("no-such-branch".to_string());
    let Err(why) = PushWatch::at_launch(ID, st) else {
        panic!("the launch should have been refused");
    };
    assert_eq!(
        why,
        format!(
            "cannot read origin/no-such-branch in {}, so the default branch has no baseline",
            s.work.display()
        )
    );
}

#[test]
fn a_remote_that_cannot_be_read_at_launch_refuses_it() {
    let s = scratch();
    std::fs::rename(&s.remote, s.root.path().join("remote.gone")).unwrap();
    assert!(PushWatch::at_launch(ID, settings(&s)).is_err());
}

#[test]
fn with_no_default_branch_the_remote_head_gives_the_baseline() {
    let s = scratch();
    let mut st = settings(&s);
    st.default_branch = None;
    let mut w = PushWatch::at_launch(ID, st).unwrap();
    let base = position(&w)["baseline"].clone();
    assert_eq!(base["branch"], "main");
    assert_eq!(base["remote"], "origin");
    assert_eq!(base["sha"], git(&s.remote, &["rev-parse", "main"]));
    // The baseline is live: a move of `main` is reported against it.
    git(&s.work, &["push", "origin", "topic:main"]);
    assert_eq!(moved(&w.on_bash(UNREAD, Some(0))).len(), 1);
}

#[test]
fn a_remote_with_no_head_gives_no_baseline_and_no_refusal() {
    let root = tempfile::tempdir().unwrap();
    let remote = root.path().join("empty.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "-b", "main"]);
    git(root.path(), &["clone", remote.to_str().unwrap(), "clone"]);
    let work = root.path().join("clone");
    let st = PushSettings {
        repo: REPO.to_string(),
        cwd: work.clone(),
        push_dir: Some(work),
        push_branch: None,
        remote: "origin".to_string(),
        default_branch: None,
    };
    let w = PushWatch::at_launch(ID, st).expect("no refusal without a default_branch setting");
    assert_eq!(position(&w)["baseline"], Value::Null);
}

#[test]
fn a_watch_takes_its_id_after_the_launch_read() {
    let s = scratch();
    let mut w = PushWatch::at_launch("", settings(&s))
        .unwrap()
        .with_id("u9");
    let events = w.on_bash("git push origin work/u1", Some(0));
    assert!(matches!(&events[0], SessionEvent::Push { id, .. } if id == "u9-push-1"));
}

// ---- the position ----

#[test]
fn a_position_comes_back_on_a_rebound_watch() {
    let s = scratch();
    let mut w = watch(&s);
    git(&s.work, &["push", "origin", "other"]);
    w.on_bash(UNREAD, Some(0));
    w.on_bash("git push origin work/u1", Some(0));
    let saved = position(&w);
    assert_eq!(saved["push_seq"], 3);
    assert_eq!(
        saved["refs"]["other"],
        git(&s.work, &["rev-parse", "other"])
    );
    assert_eq!(saved["baseline"]["branch"], "main");

    let mut st = settings(&s);
    st.default_branch = None;
    let mut again = PushWatch::at_rebind(ID, st);
    // A rebuilt watch holds no refs and no baseline until `restore_from`.
    assert_eq!(position(&again)["refs"], json!({}));
    assert_eq!(position(&again)["baseline"], Value::Null);
    again.restore_from(&saved);
    assert_eq!(position(&again), saved);

    // The next push is numbered after the restored sequence.
    let events = again.on_bash("git push origin work/u1", Some(0));
    assert!(matches!(&events[0], SessionEvent::Push { id, .. } if id == "u1-push-4"));
    // A ref that is in the restored refs is not reported again.
    let events = again.on_bash(UNREAD, Some(0));
    assert_eq!(
        pushes(&events).into_iter().map(|p| p.0).collect::<Vec<_>>(),
        vec!["topic"]
    );
    // The default-branch check compares against the restored baseline.
    let before = git(&s.remote, &["rev-parse", "main"]);
    git(&s.work, &["push", "origin", "topic:main"]);
    let after = git(&s.remote, &["rev-parse", "main"]);
    let events = again.on_bash(UNREAD, Some(0));
    assert_eq!(moved(&events), vec![("main".to_string(), before, after)]);
}

#[test]
fn an_absent_key_restores_its_default() {
    let s = scratch();
    let mut w = watch(&s);
    w.on_bash(UNREAD, Some(0));
    w.restore_from(&json!({ "v": 1 }));
    let p = position(&w);
    assert_eq!(p["push_seq"], 0);
    assert_eq!(p["refs"], json!({}));
    assert_eq!(p["baseline"], Value::Null);
    // A baseline that is not an object is none, and an odd ref value is dropped.
    w.restore_from(&json!({ "baseline": "x", "refs": { "a": "1", "b": 2 } }));
    let p = position(&w);
    assert_eq!(p["baseline"], Value::Null);
    assert_eq!(p["refs"], json!({ "a": "1" }));
}

#[test]
fn the_watch_writes_only_its_three_keys() {
    let s = scratch();
    let w = watch(&s);
    let mut map = Map::new();
    map.insert("v".to_string(), json!(1));
    map.insert("offset".to_string(), json!(7));
    w.position_into(&mut map);
    let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["baseline", "offset", "push_seq", "refs", "v"]);
    assert_eq!(map["v"], 1);
    assert_eq!(map["offset"], 7);
}

// ---- events as JSON ----

#[test]
fn a_persisted_event_comes_back_as_it_was() {
    let events = [
        SessionEvent::Push {
            id: "u-push-1".into(),
            repo: "acme/widgets".into(),
            branch: "topic".into(),
            sha: "abc".into(),
            outcome: PushOutcome::Pushed,
        },
        SessionEvent::Push {
            id: "u-push-2".into(),
            repo: "acme/widgets".into(),
            branch: "other".into(),
            sha: "def".into(),
            outcome: PushOutcome::Failed("exit code 1".into()),
        },
        SessionEvent::DefaultBranchMoved {
            remote: "origin".into(),
            branch: "main".into(),
            before: "a".into(),
            after: String::new(),
        },
    ];
    for e in events {
        let json = event_to_json(&e).expect("kept");
        assert_eq!(event_from_json(&json), Some(e));
    }
}

#[test]
fn activity_and_stalled_are_not_kept_and_a_push_with_no_outcome_is_not_read() {
    assert_eq!(event_to_json(&SessionEvent::Activity), None);
    assert_eq!(
        event_to_json(&SessionEvent::Stalled {
            screen_tail: String::new()
        }),
        None
    );
    let no_outcome = json!({
        "kind": "push", "id": "u-push-1", "repo": "r", "branch": "b", "sha": "s",
    });
    assert_eq!(event_from_json(&no_outcome), None);
}

#[test]
fn an_event_has_the_json_shape_the_position_stores() {
    let e = SessionEvent::Push {
        id: "u-push-1".into(),
        repo: "r".into(),
        branch: "b".into(),
        sha: "s".into(),
        outcome: PushOutcome::Failed("why".into()),
    };
    assert_eq!(
        event_to_json(&e),
        Some(json!({
            "kind": "push", "id": "u-push-1", "repo": "r", "branch": "b", "sha": "s",
            "outcome": { "failed": "why" },
        }))
    );
}

// ---- parity with the OMP adapter ----

/// The same commands and exit codes that `pf-adapter-omp`'s `tests/unread_push.rs` plays through the
/// adapter. Each row compares the whole event list the watch returns (ID, repo, branch, SHA, outcome,
/// and the default-branch event) with the list built from the row, so the case is as strong as
/// "the same event list".
#[test]
fn the_watch_gives_the_events_the_omp_adapter_tests_assert() {
    /// One expected `Push`: its branch, the local revision whose SHA it carries (`unknown` for a
    /// branch that does not resolve), and whether it succeeded.
    struct Want {
        branch: &'static str,
        rev: &'static str,
        pushed: bool,
    }
    struct Row {
        what: &'static str,
        /// Refs to push from the clone before the call.
        push: &'static [&'static str],
        push_branch: &'static str,
        /// The command; `{work}` stands for the clone's path.
        command: String,
        exit: i64,
        /// The `Push` events, in order.
        want: Vec<Want>,
        /// Whether the call ends with a `DefaultBranchMoved` for `main` (before: the remote's `main`
        /// at launch; after: the SHA of `topic`).
        moved_main: bool,
    }
    let want = |branch, rev, pushed| Want {
        branch,
        rev,
        pushed,
    };
    let table = [
        Row {
            what: "one variable push gives one push for that branch",
            push: &["-u", "origin", "topic"],
            push_branch: "topic",
            command: UNREAD.to_string(),
            exit: 0,
            want: vec![want("topic", "topic", true)],
            moved_main: false,
        },
        Row {
            what: "two variable branches end with push_branch",
            push: &["origin", "topic", "other"],
            push_branch: "topic",
            command: r#"git -C "$wt" push origin "$a" && git -C "$wt" push origin "$b""#
                .to_string(),
            exit: 0,
            want: vec![want("other", "other", true), want("topic", "topic", true)],
            moved_main: false,
        },
        Row {
            what: "a call that moves no ref gives push_branch",
            push: &[],
            push_branch: "topic",
            command: UNREAD.to_string(),
            exit: 0,
            want: vec![want("topic", "topic", true)],
            moved_main: false,
        },
        Row {
            what: "a failed call is the same one line",
            push: &[],
            push_branch: "topic",
            command: UNREAD.to_string(),
            exit: 1,
            want: vec![want("topic", "topic", false)],
            moved_main: false,
        },
        Row {
            what: "a call that moves another ref ends with push_branch",
            push: &["origin", "other"],
            push_branch: "topic",
            command: UNREAD.to_string(),
            exit: 0,
            want: vec![want("other", "other", true), want("topic", "topic", true)],
            moved_main: false,
        },
        Row {
            what: "a branch that does not resolve",
            push: &[],
            push_branch: "no-such-branch",
            command: UNREAD.to_string(),
            exit: 0,
            want: vec![want("no-such-branch", "unknown", true)],
            moved_main: false,
        },
        Row {
            what: "a checkout of a variable, then a push, runs the check",
            push: &["origin", "topic:main"],
            push_branch: "topic",
            command: r#"git checkout "$b" && git push"#.to_string(),
            exit: 0,
            want: vec![want("main", "topic", true), want("topic", "topic", true)],
            moved_main: true,
        },
        Row {
            what: "a literal push keeps the named-branch path",
            push: &["origin", "other"],
            push_branch: "topic",
            command: "git -C {work} push origin other".to_string(),
            exit: 0,
            want: vec![want("other", "other", true)],
            moved_main: false,
        },
    ];
    for row in table {
        let s = scratch();
        let mut st = settings(&s);
        st.push_branch = Some(row.push_branch.to_string());
        let mut w = PushWatch::at_launch(ID, st).unwrap();
        let main_at_launch = git(&s.remote, &["rev-parse", "main"]);
        if !row.push.is_empty() {
            git(&s.work, &{
                let mut a = vec!["push"];
                a.extend_from_slice(row.push);
                a
            });
        }
        let command = row.command.replace("{work}", &s.work.display().to_string());
        let events = w.on_bash(&command, Some(row.exit));
        let mut expected: Vec<SessionEvent> = row
            .want
            .iter()
            .enumerate()
            .map(|(n, p)| SessionEvent::Push {
                id: format!("{ID}-push-{}", n + 1),
                repo: REPO.to_string(),
                branch: p.branch.to_string(),
                sha: if p.rev == "unknown" {
                    "unknown".to_string()
                } else {
                    git(&s.work, &["rev-parse", p.rev])
                },
                outcome: if p.pushed {
                    PushOutcome::Pushed
                } else {
                    PushOutcome::Failed(format!("exit code {}", row.exit))
                },
            })
            .collect();
        if row.moved_main {
            expected.push(SessionEvent::DefaultBranchMoved {
                remote: "origin".to_string(),
                branch: "main".to_string(),
                before: main_at_launch,
                after: git(&s.work, &["rev-parse", "topic"]),
            });
        }
        assert_eq!(events, expected, "{}", row.what);
    }
}
