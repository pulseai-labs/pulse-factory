//! `SeatPort`: the run facts and the rules (Approach 6).
//!
//! `SeatPort` implements `AgentPort` over the run's adapters. Its `launch` and `hand_off` add the
//! run's facts to the plan, make a fresh session key, and enter the seat in the key table. The
//! `hook` verb looks the key up and calls `pf_rules::decide`.
//!
//! The table is in memory and keyed by the SHA-256 of each session key, never the key text. A
//! seat's launch record holds that hash (`sha256:<hex>` in the record's `env.PF_SESSION_KEY`), so a
//! controller that starts again rebuilds the entry of each seat that survived: `rebind` reads the
//! launched record from the host service and builds the entry through the function `launch` uses
//! (G3, ADR-0011). An unknown key is still denied.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pf_engine::port::agent::*;
use pf_engine::port::host::SessionHosts;
use pf_rules::{Context, Decision, Outcome, OwnPaths, ToolCall, audit_line, decide, is_write_tool};
use pf_workflow::WorkflowFile;
use pf_workflow::commands::run_argv;
use pf_workflow::rules::RoleRules;
use serde_json::{Value, json};

/// A fixed text for the key in an audit line or a reason.
const KEY_MASK: &str = "[redacted]";

/// What a seat is, as the hook needs to judge its calls.
#[derive(Clone)]
struct SeatEntry {
    rules: RoleRules,
    context: Context,
    /// The seat's worktree, for the branch check. Empty for a lane.
    worktree: PathBuf,
    audit_log: PathBuf,
}

/// The keys of the live seats.
#[derive(Default)]
pub struct SeatTable {
    seats: Mutex<HashMap<String, SeatEntry>>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn deny(reason: &str) -> Value {
    json!({ "decision": "deny", "reason": reason })
}

/// The hash a key is held under: the lower-case hex of its SHA-256.
fn key_hash(key: &str) -> String {
    pf_host::sha256::sha256_hex(key.as_bytes())
}

impl SeatTable {
    fn insert(&self, key: &str, entry: SeatEntry) {
        self.insert_hashed(&key_hash(key), entry);
    }

    /// Enter a seat under the hash of its key, as a launch record holds it.
    fn insert_hashed(&self, hash: &str, entry: SeatEntry) {
        locked(&self.seats).insert(hash.to_string(), entry);
    }

    fn remove(&self, key: &str) {
        locked(&self.seats).remove(&key_hash(key));
    }

    /// The hashes the table holds. It holds no key text.
    pub fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = locked(&self.seats).keys().cloned().collect();
        keys.sort();
        keys
    }

    pub fn len(&self) -> usize {
        locked(&self.seats).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Answer one hook call: `{key, tool, command?, path?, cwd?}`. It never waits on a tick. Any
    /// trouble is a deny.
    pub fn answer(&self, args: &Value) -> Value {
        let key = args.get("key").and_then(Value::as_str).unwrap_or_default();
        if key.is_empty() {
            return deny("the call carries no session key");
        }
        let Some(entry) = locked(&self.seats).get(&key_hash(key)).cloned() else {
            return deny("the session key is unknown to this controller");
        };
        let tool = args.get("tool").and_then(Value::as_str).unwrap_or_default();
        if tool.is_empty() {
            return deny("the call names no tool");
        }
        let call = ToolCall {
            tool: tool.to_string(),
            command: args
                .get("command")
                .and_then(Value::as_str)
                .map(str::to_string),
            path: args.get("path").and_then(Value::as_str).map(str::to_string),
        };
        if call.command.is_none() && call.path.is_none() && is_write_tool(tool) {
            return deny("a write tool with no path is denied, because the rules cannot judge it");
        }
        // A hook form that reports the call's directory is held to the launch directory. The check
        // runs before the rules, which read a relative path and a push with no target from it.
        if let Some(cwd) = args.get("cwd") {
            let cwd = cwd.as_str().unwrap_or_default();
            if !same_directory(cwd, &entry.context.cwd) {
                let decision = Decision {
                    outcome: Outcome::Deny,
                    rule: CWD_RULE.to_string(),
                    reason: format!(
                        "the call runs in {cwd}, not in the seat's working directory {}",
                        entry.context.cwd.display()
                    ),
                };
                let line = audit_line(&entry.context, &call, &decision).replace(key, KEY_MASK);
                append_line(&entry.audit_log, &line);
                return json!({
                    "decision": decision.outcome.as_str(),
                    "reason": decision.reason.replace(key, KEY_MASK),
                    "rule": decision.rule,
                });
            }
        }
        let mut context = entry.context.clone();
        context.current_branch = current_branch(&entry.worktree);
        let decision = decide(&entry.rules, &context, &call);
        let line = audit_line(&context, &call, &decision).replace(key, KEY_MASK);
        append_line(&entry.audit_log, &line);
        json!({
            "decision": decision.outcome.as_str(),
            "reason": decision.reason.replace(key, KEY_MASK),
            "rule": decision.rule,
        })
    }
}

/// The rule of the deny for a call that runs outside the seat's launch directory.
const CWD_RULE: &str = "cwd-outside-launch";

/// Whether `reported` is the seat's launch directory `launch`, both made canonical. A directory
/// that cannot be made canonical (it does not exist, or the path is empty) is not the same.
fn same_directory(reported: &str, launch: &Path) -> bool {
    match (
        std::fs::canonicalize(reported),
        std::fs::canonicalize(launch),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn append_line(path: &Path, line: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line}");
    }
}

/// `git -C <worktree> symbolic-ref --short HEAD`, or empty for a seat with no worktree.
fn current_branch(worktree: &Path) -> String {
    if worktree.as_os_str().is_empty() {
        return String::new();
    }
    let argv: Vec<String> = [
        "git",
        "-C",
        &worktree.display().to_string(),
        "symbolic-ref",
        "--short",
        "HEAD",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    match run_argv(&argv, None, 10) {
        Ok(out) if out.exit_code == Some(0) => {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }
        _ => String::new(),
    }
}

/// Quote a path for `/bin/sh`.
pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The system's source of random bytes.
pub const RANDOM_DEVICE: &str = "/dev/urandom";

/// Read exactly `n` random bytes from `device`. It fails closed: a device that cannot be opened,
/// a short read, and a source that gives only zeros are each an error that names the cause.
/// Nothing falls back to a buffer of zeros, so no key and no token is ever made from one.
pub fn random_bytes(device: &Path, n: usize) -> Result<Vec<u8>, String> {
    let shown = device.display();
    let mut file = std::fs::File::open(device)
        .map_err(|e| format!("cannot open the random source {shown}: {e}"))?;
    let mut bytes = vec![0u8; n];
    let mut got = 0;
    while got < n {
        match file.read(&mut bytes[got..]) {
            Ok(0) => {
                return Err(format!(
                    "the random source {shown} gave {got} bytes, and {n} are needed"
                ));
            }
            Ok(k) => got += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("cannot read the random source {shown}: {e}")),
        }
    }
    if bytes.iter().all(|b| *b == 0) {
        return Err(format!("the random source {shown} gave only zeros"));
    }
    Ok(bytes)
}

/// Lower-case hex of bytes.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A fresh session key from the random source at `device`.
fn fresh_key(device: &Path) -> Result<String, String> {
    Ok(format!("pfk_{}", hex(&random_bytes(device, 24)?)))
}

/// What a run gives its seats.
#[derive(Clone)]
pub struct SeatFacts {
    pub repo: String,
    pub remote: String,
    pub default_branch: String,
    pub forge_api_hosts: String,
    pub run_dir: PathBuf,
    pub state_dir: PathBuf,
    pub target_dir: String,
    /// The pinned copies of the plugins, in order.
    pub plugins: Vec<PathBuf>,
    /// The rule file of each role, in the run's `package/`, and its parsed rules.
    pub rules: BTreeMap<String, (PathBuf, RoleRules)>,
    /// The seeds that declare `repeat`, for the run directories a repeat of them owns.
    pub repeat_seeds: Vec<RepeatSeed>,
    /// The binary's canonical path.
    pub binary: PathBuf,
    /// The source of random bytes for the session keys: `/dev/urandom`. A test points it
    /// elsewhere.
    pub random_device: PathBuf,
}

/// A seed that declares `repeat`, with the names of the stages of its track. A repeat of the seed
/// is `<id>.2`, `<id>.3` and so on, each a new unit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepeatSeed {
    pub id: String,
    pub stages: Vec<String>,
}

/// The seeds of a workflow file that declare `repeat`, with the stages of their tracks.
pub fn repeat_seeds(file: &WorkflowFile) -> Vec<RepeatSeed> {
    file.seeds
        .iter()
        .filter(|seed| seed.repeat.is_some())
        .map(|seed| RepeatSeed {
            id: seed.id.clone(),
            stages: file
                .tracks
                .iter()
                .filter(|track| track.name == seed.track)
                .flat_map(|track| track.stages.iter().map(|stage| stage.name.clone()))
                .collect(),
        })
        .collect()
}

/// Whether `n` is the count of a repeat: decimal digits only, no leading zero, and 2 or more. The
/// seed's first unit has the bare ID, and the engine counts its repeats from 2.
fn is_repeat_count(n: &str) -> bool {
    n.bytes().all(|b| b.is_ascii_digit())
        && !n.starts_with('0')
        && (n.len() > 1 || n.as_bytes().first().is_some_and(|b| *b >= b'2'))
}

/// The directories of the run that a seat of `unit_id` on `stage` may write: `out/<unit_id>`, and
/// also `out/<seed>` when the unit is a repeat `<seed>.<n>` of a seed that declares `repeat` and
/// the stage is one of that seed's track. The rule names no method word. A unit ID that cannot
/// name a directory of its own (`""`, `.` and `..`) owns none.
pub fn own_run_dirs(
    run_dir: &Path,
    unit_id: &str,
    stage: &str,
    repeat_seeds: &[RepeatSeed],
) -> Vec<PathBuf> {
    if matches!(unit_id, "" | "." | "..") {
        return Vec::new();
    }
    let out = run_dir.join("out");
    let mut dirs = vec![out.join(unit_id)];
    for seed in repeat_seeds {
        let is_repeat = unit_id
            .strip_prefix(seed.id.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
            .is_some_and(is_repeat_count);
        if is_repeat && seed.stages.iter().any(|s| s == stage) {
            dirs.push(out.join(&seed.id));
        }
    }
    dirs
}

pub struct SeatPort {
    inner: Arc<dyn AgentPort>,
    facts: SeatFacts,
    table: Arc<SeatTable>,
    /// The host service, for the launch record of a seat that survived a restart. A port with none
    /// cannot rebuild a seat's entry.
    hosts: Option<Arc<dyn SessionHosts>>,
}

fn refused(why: impl Into<String>) -> AgentError {
    AgentError::Refused(why.into())
}

impl SeatPort {
    pub fn new(inner: Arc<dyn AgentPort>, facts: SeatFacts, table: Arc<SeatTable>) -> SeatPort {
        SeatPort {
            inner,
            facts,
            table,
            hosts: None,
        }
    }

    /// The same port with the host service that holds the launch records.
    #[must_use]
    pub fn with_hosts(mut self, hosts: Arc<dyn SessionHosts>) -> SeatPort {
        self.hosts = Some(hosts);
        self
    }

    /// Add the run's facts to a plan. Nothing starts if a fact is missing.
    fn prepare(&self, plan: &LaunchPlan) -> Result<(LaunchPlan, String, SeatEntry), AgentError> {
        let f = &self.facts;
        let mut plan = plan.clone();
        let get = |p: &LaunchPlan, k: &str| p.settings.get(k).cloned().unwrap_or_default();
        let (rules_file, rules) =
            f.rules.get(&plan.role).cloned().ok_or_else(|| {
                refused(format!("role {} has no rule file in the run", plan.role))
            })?;
        let unit_dir = f.run_dir.join("out").join(&plan.unit_id);
        let scratch = unit_dir.join("scratch");
        let report_dir = get(&plan, "report_dir");
        let facts: [(&str, String); 8] = [
            ("repo", f.repo.clone()),
            ("remote", f.remote.clone()),
            ("default_branch", f.default_branch.clone()),
            ("forge_api_hosts", f.forge_api_hosts.clone()),
            ("rules_file", rules_file.display().to_string()),
            ("scratch_dir", scratch.display().to_string()),
            ("run_dir", f.run_dir.display().to_string()),
            ("report_dir", report_dir.clone()),
        ];
        for (name, value) in &facts {
            if value.trim().is_empty() {
                return Err(refused(format!(
                    "the launch setting {name} is empty, so no seat starts"
                )));
            }
        }
        let push_own = rules
            .allow
            .contains(&pf_workflow::rules::Allow::PushOwnBranch);
        if push_own && (get(&plan, "push_dir").is_empty() || get(&plan, "push_branch").is_empty()) {
            return Err(refused(format!(
                "role {} may push its own branch, and the stage sets no push_dir or push_branch",
                plan.role
            )));
        }
        std::fs::create_dir_all(&scratch)
            .map_err(|e| AgentError::Failed(format!("cannot make {}: {e}", scratch.display())))?;
        for (name, value) in facts {
            plan.settings.insert(name.to_string(), value);
        }
        plan.settings.insert(
            "plugins".to_string(),
            f.plugins
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(","),
        );
        plan.settings
            .insert("target_dir".to_string(), f.target_dir.clone());
        // These may be empty: a lane has no worktree, and no unit has a tag in this spine.
        for name in ["worktree", "own_branch", "own_tag"] {
            let v = get(&plan, name);
            plan.settings.insert(name.to_string(), v);
        }
        let key = fresh_key(&f.random_device)
            .map_err(|why| refused(format!("no session key can be made: {why}")))?;
        let hook = format!("{} hook", shell_quote(&f.binary.display().to_string()));
        plan.settings.insert("env.PF_HOOK_CMD".to_string(), hook);
        plan.settings
            .insert("env.PF_SESSION_KEY".to_string(), key.clone());
        plan.settings.insert(
            "env.PF_STATE_DIR".to_string(),
            f.state_dir.display().to_string(),
        );

        let entry = self.entry_of(&plan)?;
        Ok((plan, key, entry))
    }

    /// What the hook needs to judge a seat's calls, from its plan: the rules of its role and its
    /// context. `prepare` and `rebind` both build the entry here, so a seat that survived a restart
    /// is judged as it was at launch.
    fn entry_of(&self, plan: &LaunchPlan) -> Result<SeatEntry, AgentError> {
        let f = &self.facts;
        let get = |k: &str| plan.settings.get(k).cloned().unwrap_or_default();
        let (_, rules) =
            f.rules.get(&plan.role).cloned().ok_or_else(|| {
                refused(format!("role {} has no rule file in the run", plan.role))
            })?;
        let unit_dir = f.run_dir.join("out").join(&plan.unit_id);
        let scratch = unit_dir.join("scratch");
        let report_dir = get("report_dir");
        let worktree = PathBuf::from(get("worktree"));
        let own_tag = Some(get("own_tag")).filter(|t| !t.is_empty());
        let context = Context {
            seat: format!("{}/{}", plan.role, plan.unit_id),
            current_branch: String::new(),
            own_branch: get("own_branch"),
            own_tag,
            default_branch: f.default_branch.clone(),
            api_hosts: f
                .forge_api_hosts
                .split(',')
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty())
                .collect(),
            cwd: PathBuf::from(get("cwd")),
            push_dir: PathBuf::from(get("push_dir")),
            paths: OwnPaths {
                scratch,
                build_target: PathBuf::from(&f.target_dir),
                worktree: worktree.clone(),
                report_and_run: std::iter::once(PathBuf::from(&report_dir))
                    .chain(own_run_dirs(
                        &f.run_dir,
                        &plan.unit_id,
                        &plan.stage,
                        &f.repeat_seeds,
                    ))
                    .collect(),
            },
        };
        Ok(SeatEntry {
            rules,
            context,
            worktree,
            audit_log: unit_dir.join("audit.log"),
        })
    }

    /// Enter again the seat of a host that survived a restart. The launched record names the hash
    /// of the seat's key and the plan the seat was launched from.
    fn rebuild(&self, hosts: &dyn SessionHosts, session: &SessionRef) -> Result<(), String> {
        // The router tags a reference as `<runtime>:<unit>`.
        let unit = session
            .0
            .split_once(':')
            .map_or(session.0.as_str(), |(_, inner)| inner);
        let record = hosts
            .launched_record(unit)
            .map_err(|e| format!("cannot read the launch record of {unit}: {e}"))?
            .ok_or_else(|| format!("the registry holds no launch record for {unit}"))?;
        let hash = record["env"]["PF_SESSION_KEY"]
            .as_str()
            .and_then(|v| v.strip_prefix("sha256:"))
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| format!("the launch record of {unit} holds no hash of the seat's key"))?
            .to_ascii_lowercase();
        let binding = &record["run_binding"];
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let plan = LaunchPlan {
            run_id: text(&binding["run_id"]),
            unit_id: text(&binding["unit_id"]),
            stage: text(&binding["stage"]),
            role: text(&binding["role"]),
            model: text(&binding["model"]),
            runtime: text(&record["runtime"]["id"]),
            attempt: binding["attempt"]
                .as_u64()
                .and_then(|a| u32::try_from(a).ok())
                .unwrap_or(1),
            // The record's settings also hold the session keys, each with its value and scope:
            // only the launch settings, which are text, make the plan.
            settings: record["settings"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
        };
        let entry = self.entry_of(&plan).map_err(|e| e.to_string())?;
        self.table.insert_hashed(&hash, entry);
        Ok(())
    }
}

impl AgentPort for SeatPort {
    fn launch(&self, plan: &LaunchPlan) -> Result<SessionRef, AgentError> {
        let (plan, key, entry) = self.prepare(plan)?;
        // The seat may call the hook as soon as it starts, so the key is in the table first.
        self.table.insert(&key, entry);
        match self.inner.launch(&plan) {
            Ok(s) => Ok(s),
            Err(e) => {
                self.table.remove(&key);
                Err(e)
            }
        }
    }

    fn hand_off(
        &self,
        session: &SessionRef,
        successor: &LaunchPlan,
    ) -> Result<SessionRef, AgentError> {
        let (plan, key, entry) = self.prepare(successor)?;
        self.table.insert(&key, entry);
        match self.inner.hand_off(session, &plan) {
            Ok(s) => Ok(s),
            Err(e) => {
                self.table.remove(&key);
                Err(e)
            }
        }
    }

    fn status(&self, s: &SessionRef) -> Result<SessionStatus, AgentError> {
        self.inner.status(s)
    }
    fn deliver(&self, s: &SessionRef, m: &str) -> Result<(), AgentError> {
        self.inner.deliver(s, m)
    }
    fn interrupt(&self, s: &SessionRef) -> Result<(), AgentError> {
        self.inner.interrupt(s)
    }
    fn usage(&self, s: &SessionRef) -> Result<Usage, AgentError> {
        self.inner.usage(s)
    }
    fn answer_dialog(&self, s: &SessionRef, d: &Dialog) -> Result<DialogAnswer, AgentError> {
        self.inner.answer_dialog(s, d)
    }
    fn apply_rules(&self, p: &mut LaunchPlan, r: &RuleSet) -> Result<(), AgentError> {
        self.inner.apply_rules(p, r)
    }
    fn remove_ask_tool(&self, p: &mut LaunchPlan) -> Result<(), AgentError> {
        self.inner.remove_ask_tool(p)
    }
    fn is_alive(&self, s: &SessionRef) -> Result<bool, AgentError> {
        self.inner.is_alive(s)
    }
    /// A seat that survived is entered in the key table again, so its next hook call is judged by
    /// its rules. A seat whose entry cannot be rebuilt would be denied every call, so it is not
    /// survived: the engine parks it as unreachable.
    fn rebind(&self, s: &SessionRef) -> Result<RebindOutcome, AgentError> {
        let outcome = self.inner.rebind(s)?;
        if outcome != RebindOutcome::Survived {
            return Ok(outcome);
        }
        let Some(hosts) = &self.hosts else {
            return Ok(outcome);
        };
        Ok(match self.rebuild(hosts.as_ref(), s) {
            Ok(()) => outcome,
            Err(why) => RebindOutcome::Unreachable {
                why: format!("the seat's key entry cannot be rebuilt: {why}"),
            },
        })
    }
    fn process_id(&self, s: &SessionRef) -> Option<u32> {
        self.inner.process_id(s)
    }
    fn stop(&self, s: &SessionRef) -> Result<(), AgentError> {
        self.inner.stop(s)
    }
    fn resolve_plugin(&self, n: &str, v: &str) -> Result<ResolvedPlugin, AgentError> {
        self.inner.resolve_plugin(n, v)
    }
    fn drain_events(&self, s: &SessionRef) -> Result<Vec<SessionEvent>, AgentError> {
        self.inner.drain_events(s)
    }
}
