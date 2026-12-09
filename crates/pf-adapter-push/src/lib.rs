//! `pf-adapter-push`: the push watch that every seat adapter shares (`r2.s4.w2`).
//!
//! Every seat adapter owes two duties about pushes (`docs/contracts/agent-adapter.md`): it reports
//! each push of the seat as a `Push` event, with `push_branch` last when the target was not
//! readable, and it reports a move of the remote's default branch that the seat caused. The code
//! for both lives here, behind one type, [`PushWatch`], so that each runtime has one audit path for
//! `git-effects`. The adapter feeds the watch each finished shell command with its exit code, and
//! takes the events back.
//!
//! The watch reads its answers from git, never from a seat's text ([`git`]).

pub mod git;

use std::collections::BTreeMap;
use std::path::PathBuf;

use pf_engine::admission::PushOutcome;
use pf_engine::port::agent::SessionEvent;
use pf_engine::status::one_line_reason;
use pf_rules::{Part, push_of};
use serde_json::{Map, Value, json};

/// The default branch of the remote, read at launch.
#[derive(Clone, Debug)]
struct Baseline {
    remote: String,
    branch: String,
    sha: String,
    dir: PathBuf,
}

/// What the adapter tells the watch about a seat's pushes. Each field comes from the launch
/// plan's settings.
#[derive(Clone, Debug)]
pub struct PushSettings {
    /// The repo that a push event names.
    pub repo: String,
    /// The seat's working directory: where a push that names no directory runs, when `push_dir`
    /// is not set.
    pub cwd: PathBuf,
    /// The directory whose remote-tracking refs the watch reads.
    pub push_dir: Option<PathBuf>,
    /// The branch the seat pushes. It is the last `Push` of a call whose target was not readable.
    pub push_branch: Option<String>,
    /// The remote that the push measurement reads. The caller builds it, `origin` by default.
    pub remote: String,
    /// The default branch to check, when the plan names it.
    pub default_branch: Option<String>,
}

/// The push state of one seat.
#[derive(Debug)]
pub struct PushWatch {
    /// The session reference: the first part of every push ID.
    id: String,
    repo: String,
    cwd: PathBuf,
    push_dir: Option<PathBuf>,
    push_branch: Option<String>,
    /// The remote that the push measurement reads.
    remote: String,
    /// The remote-tracking refs of `remote` at the last read, by branch name.
    refs: BTreeMap<String, String>,
    baseline: Option<Baseline>,
    push_seq: u64,
}

impl PushWatch {
    /// The watch of a seat that starts now. It reads the baseline and the refs.
    ///
    /// With a `default_branch` and a `push_dir`, a failed read of that branch is a refusal: a seat
    /// that pushes must have a baseline to be checked against. Without `default_branch`, the
    /// remote's own HEAD gives the branch, and a failed read leaves no baseline.
    ///
    /// A session reference may not exist yet when the launch is checked. Give `id` then as `""` and
    /// call [`PushWatch::with_id`] when it is known.
    pub fn at_launch(id: &str, s: PushSettings) -> Result<PushWatch, String> {
        let baseline = match (&s.push_dir, s.default_branch.as_deref()) {
            (Some(d), Some(branch)) => {
                let sha = git::remote_branch_sha(d, &s.remote, branch).ok_or_else(|| {
                    format!(
                        "cannot read {}/{branch} in {}, so the default branch has no baseline",
                        s.remote,
                        d.display()
                    )
                })?;
                Some(Baseline {
                    remote: s.remote.clone(),
                    branch: branch.to_string(),
                    sha,
                    dir: d.clone(),
                })
            }
            (Some(d), None) => git::remote_head(d, &s.remote).map(|(branch, sha)| Baseline {
                remote: s.remote.clone(),
                branch,
                sha,
                dir: d.clone(),
            }),
            (None, _) => None,
        };
        let refs = s
            .push_dir
            .as_ref()
            .and_then(|d| git::remote_refs(d, &s.remote))
            .unwrap_or_default();
        Ok(PushWatch {
            id: id.to_string(),
            repo: s.repo,
            cwd: s.cwd,
            push_dir: s.push_dir,
            push_branch: s.push_branch,
            remote: s.remote,
            refs,
            baseline,
            push_seq: 0,
        })
    }

    /// The watch of a seat that a restarted controller takes back: no refs and no baseline. The
    /// stored position gives them through [`PushWatch::restore_from`]. `default_branch` is not
    /// read.
    pub fn at_rebind(id: &str, s: PushSettings) -> PushWatch {
        PushWatch {
            id: id.to_string(),
            repo: s.repo,
            cwd: s.cwd,
            push_dir: s.push_dir,
            push_branch: s.push_branch,
            remote: s.remote,
            refs: BTreeMap::new(),
            baseline: None,
            push_seq: 0,
        }
    }

    /// Set the session reference, for a watch that was built before the reference existed.
    #[must_use]
    pub fn with_id(mut self, id: &str) -> PushWatch {
        self.id = id.to_string();
        self
    }

    /// One finished shell command. A push that names its branch and directory in the command gives
    /// one `Push` for that branch. A push with an unread target is measured in git, and the default
    /// branch of the remote is read again after it. The events come in the order they happened.
    pub fn on_bash(&mut self, command: &str, exit_code: Option<i64>) -> Vec<SessionEvent> {
        let mut out = Vec::new();
        let intents = push_of(command);
        if intents.is_empty() {
            return out;
        }
        let outcome = match exit_code {
            Some(0) => PushOutcome::Pushed,
            Some(c) => PushOutcome::Failed(one_line_reason(&format!("exit code {c}"))),
            None => PushOutcome::Failed(one_line_reason("the exit code was not reported")),
        };
        let mut unread = false;
        for intent in intents {
            let dir_unread = !matches!(intent.dir, Part::Literal(_) | Part::Absent);
            let branch_unread = matches!(intent.branch, Part::Unresolved(_));
            if dir_unread || branch_unread {
                unread = true;
                continue;
            }
            // A named-branch push from a literal command: the branch is the command's own text,
            // and the SHA is the branch in the push directory.
            let dir: PathBuf = match &intent.dir {
                Part::Literal(d) => PathBuf::from(d),
                _ => self.push_dir.clone().unwrap_or_else(|| self.cwd.clone()),
            };
            let branch: Option<String> = match &intent.branch {
                Part::Literal(b) if b != "HEAD" => Some(b.clone()),
                _ => git::git(&dir, &["symbolic-ref", "--short", "HEAD"]).filter(|b| !b.is_empty()),
            };
            let sha = branch
                .as_deref()
                .and_then(|b| git::rev_parse(&dir, b))
                .unwrap_or_else(|| "unknown".to_string());
            self.push_event(
                &mut out,
                branch.unwrap_or_else(|| "unknown".to_string()),
                sha,
                outcome.clone(),
            );
        }
        if unread {
            self.measure_unread(&mut out, &outcome);
            self.check_default_branch(&mut out);
        }
        out
    }

    fn push_event(
        &mut self,
        out: &mut Vec<SessionEvent>,
        branch: String,
        sha: String,
        outcome: PushOutcome,
    ) {
        self.push_seq += 1;
        out.push(SessionEvent::Push {
            id: format!("{}-push-{}", self.id, self.push_seq),
            repo: self.repo.clone(),
            branch,
            sha,
            outcome,
        });
    }

    /// Measure the pushes of a call whose target the rules could not read. Read the
    /// remote-tracking refs in `push_dir`. Each ref that changed since the last read gives one
    /// `Push`, named by that ref, with its SHA. The last `Push` is always `push_branch`, with its
    /// SHA from `rev-parse`, whether or not its ref changed. A failed read counts as no ref
    /// changed, and a failed `rev-parse` gives the SHA `unknown`.
    fn measure_unread(&mut self, out: &mut Vec<SessionEvent>, outcome: &PushOutcome) {
        let Some(dir) = self.push_dir.clone() else {
            // A role with no push directory cannot push: the rules deny it.
            return;
        };
        let mut changed: Vec<(String, String)> = Vec::new();
        if let Some(now) = git::remote_refs(&dir, &self.remote) {
            for (name, sha) in &now {
                if self.refs.get(name) != Some(sha) {
                    changed.push((name.clone(), sha.clone()));
                }
            }
            self.refs = now;
        }
        let last = self.push_branch.clone();
        let seq_before = self.push_seq;
        for (name, sha) in changed {
            if last.as_deref() == Some(name.as_str()) {
                continue;
            }
            self.push_event(out, name, sha, outcome.clone());
        }
        match last {
            Some(branch) => {
                let sha = git::rev_parse(&dir, &branch).unwrap_or_else(|| "unknown".to_string());
                self.push_event(out, branch, sha, outcome.clone());
            }
            None => {
                // No `push_branch` and no ref moved: the push is still one line, with no name.
                if self.push_seq == seq_before {
                    self.push_event(
                        out,
                        "unknown".to_string(),
                        "unknown".to_string(),
                        outcome.clone(),
                    );
                }
            }
        }
    }

    /// Read the default branch of the remote again after a push with an unread target.
    ///
    /// - unchanged: nothing;
    /// - moved, and the push directory holds the new commit: `DefaultBranchMoved`;
    /// - moved, and the push directory lacks it: someone else moved it, so the new value becomes
    ///   the baseline and nothing is reported;
    /// - a failed read: one retry, then `DefaultBranchMoved` with an empty `after`.
    fn check_default_branch(&mut self, out: &mut Vec<SessionEvent>) {
        let Some(base) = self.baseline.clone() else {
            return;
        };
        let read = || git::remote_branch_sha(&base.dir, &base.remote, &base.branch);
        let Some(now_sha) = read().or_else(read) else {
            out.push(SessionEvent::DefaultBranchMoved {
                remote: base.remote.clone(),
                branch: base.branch.clone(),
                before: base.sha.clone(),
                after: String::new(),
            });
            return;
        };
        if now_sha == base.sha {
            return;
        }
        if git::has_commit(&base.dir, &now_sha) {
            out.push(SessionEvent::DefaultBranchMoved {
                remote: base.remote.clone(),
                branch: base.branch.clone(),
                before: base.sha.clone(),
                after: now_sha.clone(),
            });
        }
        if let Some(b) = self.baseline.as_mut() {
            b.sha = now_sha;
        }
    }

    /// Write the watch's three keys into the adapter's position object: `push_seq`, `refs` and
    /// `baseline`. The position's version and every other key stay the adapter's own.
    pub fn position_into(&self, map: &mut Map<String, Value>) {
        map.insert("push_seq".to_string(), json!(self.push_seq));
        map.insert("refs".to_string(), json!(self.refs));
        map.insert(
            "baseline".to_string(),
            json!(self.baseline.as_ref().map(|b| json!({
                "remote": b.remote,
                "branch": b.branch,
                "sha": b.sha,
                "dir": b.dir.display().to_string(),
            }))),
        );
    }

    /// Take the three keys back from a stored position. A missing or odd key gives its default:
    /// sequence 0, no refs, no baseline.
    pub fn restore_from(&mut self, p: &Value) {
        let text = |v: &Value, key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        self.push_seq = p.get("push_seq").and_then(Value::as_u64).unwrap_or(0);
        self.refs = p
            .get("refs")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        self.baseline = p
            .get("baseline")
            .filter(|b| b.is_object())
            .map(|b| Baseline {
                remote: text(b, "remote"),
                branch: text(b, "branch"),
                sha: text(b, "sha"),
                dir: PathBuf::from(text(b, "dir")),
            });
    }
}

/// An event in the position's own JSON form, or `None` for one that is not kept. `Activity` and
/// `Stalled` carry no effect, and a stall is found again from `last_activity_ms`.
pub fn event_to_json(event: &SessionEvent) -> Option<Value> {
    match event {
        SessionEvent::Push {
            id,
            repo,
            branch,
            sha,
            outcome,
        } => {
            let outcome = match outcome {
                PushOutcome::Pushed => json!({ "pushed": true }),
                PushOutcome::Failed(why) => json!({ "failed": why }),
            };
            Some(json!({
                "kind": "push", "id": id, "repo": repo, "branch": branch, "sha": sha,
                "outcome": outcome,
            }))
        }
        SessionEvent::DefaultBranchMoved {
            remote,
            branch,
            before,
            after,
        } => Some(json!({
            "kind": "default_branch_moved", "remote": remote, "branch": branch,
            "before": before, "after": after,
        })),
        SessionEvent::Activity | SessionEvent::Stalled { .. } => None,
    }
}

/// The event that [`event_to_json`] stored, or `None` for a value that is not one.
pub fn event_from_json(v: &Value) -> Option<SessionEvent> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    match v.get("kind")?.as_str()? {
        "push" => {
            let outcome = v.get("outcome")?;
            let outcome = match outcome.get("failed").and_then(Value::as_str) {
                Some(why) => PushOutcome::Failed(why.to_string()),
                None if outcome.get("pushed").and_then(Value::as_bool) == Some(true) => {
                    PushOutcome::Pushed
                }
                None => return None,
            };
            Some(SessionEvent::Push {
                id: text("id")?,
                repo: text("repo")?,
                branch: text("branch")?,
                sha: text("sha")?,
                outcome,
            })
        }
        "default_branch_moved" => Some(SessionEvent::DefaultBranchMoved {
            remote: text("remote")?,
            branch: text("branch")?,
            before: text("before")?,
            after: text("after")?,
        }),
        _ => None,
    }
}
