//! `ClaudeSeat`: the agent port over the managed Claude Code CLI, headless on stream-json in a
//! session host (ADR-0011's amendment of 2026-11-16).
//!
//! The adapter starts no process: it asks the controller's host service for a pipes host, reads the
//! child's output through the host's cursor and writes the child's input through the host. Like the
//! OMP adapter it has no thread and no timer: each call of the port pumps the host's events first,
//! so the controller's ticks drive the reading.
//!
//! The position it saves before it hands events over holds the live state, as the OMP adapter's
//! does, with one difference: its cursor and its decoder checkpoint are those of the decoder's last
//! quiet point (no turn and no request open), because a decoder can be built again only there. A
//! rebind reads the lines from that cursor again, to rebuild the open turn. Up to the point the
//! position names as handed over, those lines give no event, no push measurement and no answer:
//! the saved state holds them already.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pf_adapter_push::{PushSettings, PushWatch, event_from_json, event_to_json};
use pf_engine::port::agent::{
    AgentError, AgentPort, Dialog, DialogAnswer, LaunchPlan, RebindOutcome, ResolvedPlugin,
    RuleSet, SessionEvent, SessionRef, SessionState, SessionStatus, Usage,
};
use pf_engine::port::chat::{ChatError, ChatEvent, InputKind};
use pf_engine::port::host::{
    HostEvent, HostExit, HostHandle, HostLaunch, HostTransport, Rebind, SessionHosts,
};
use pf_engine::status::{REASON_MAX_CHARS, REDACTED, redact};
use serde_json::{Value, json};

use super::build::{self, ArgvParts, SEAT_TOOLS, csv, setting};
use super::init::{Expect, check_init};
use super::plugins::{Delivered, build_plugins};
use crate::decode::{Decoder, Out, error_response};
use crate::pinned::{self, Pin};
use crate::runtime::Resolver;
use crate::sha256::hash_file;

/// The runtime id of the record's `runtime.id`.
const RUNTIME_ID: &str = "claude-code";
/// The characters of output a failure reason shows.
pub const OUTPUT_TAIL_CHARS: usize = 450;
const ENGINE_FAILED_PREFIX_CHARS: usize = "launch failed: ".len();
const TAIL_KEEP_BYTES: usize = 256 * 1024;
const POSITION_VERSION: u64 = 1;
const GROUP_GRACE: Duration = Duration::from_secs(5);
const GROUP_AFTER_KILL: Duration = Duration::from_secs(2);
const DENY_MESSAGE: &str = "a seat answers no permission or question request";

/// A source of the time, in milliseconds since the Unix epoch.
pub type ClockMs = Arc<dyn Fn() -> u64 + Send + Sync>;

fn system_clock_ms() -> ClockMs {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    })
}

/// What the controller gives the adapter once.
#[derive(Clone)]
pub struct SeatConfig {
    /// Pulse Factory's data directory, where the managed copy lives.
    pub share_dir: PathBuf,
    /// The pinned CLI version, SHA-256 and size.
    pub pin: Pin,
    /// `None` runs the managed copy. `Some` runs any other binary, unchecked (a test passes one).
    pub claude_bin_override: Option<PathBuf>,
    /// The directory that a brief path is relative to.
    pub brief_root: Option<PathBuf>,
    /// The environment the seat's own is built from.
    pub inherited_env: BTreeMap<String, String>,
    /// The repo a push event names. A plan can override it with the setting `repo`.
    pub repo: String,
    pub clock_ms: ClockMs,
    /// How long a launch waits for the first `init`. A plan's `first_turn_seconds` overrides it.
    pub first_turn_seconds: u64,
    /// The stall limit. A plan's `stall_minutes` overrides it.
    pub stall_minutes: u64,
}

impl SeatConfig {
    pub fn new(share_dir: impl Into<PathBuf>) -> SeatConfig {
        SeatConfig {
            share_dir: share_dir.into(),
            pin: Pin::release(),
            claude_bin_override: None,
            brief_root: None,
            inherited_env: std::env::vars().collect(),
            repo: String::new(),
            clock_ms: system_clock_ms(),
            first_turn_seconds: 120,
            stall_minutes: 20,
        }
    }
}

fn failed(why: impl Into<String>) -> AgentError {
    AgentError::Failed(why.into())
}

fn refused(why: impl Into<String>) -> AgentError {
    AgentError::Refused(why.into())
}

fn state_name(s: SessionState) -> &'static str {
    match s {
        SessionState::Working => "working",
        SessionState::Idle => "idle",
        SessionState::Ended => "ended",
    }
}

fn state_from(n: &str) -> Option<SessionState> {
    match n {
        "working" => Some(SessionState::Working),
        "idle" => Some(SessionState::Idle),
        "ended" => Some(SessionState::Ended),
        _ => None,
    }
}

// ------------------------------------------------------------------ process groups

/// The live processes of a process group, from `/proc` (Linux).
fn live_in_group(pgid: u32) -> Vec<u32> {
    let mut live = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return live;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        let Some((_, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        let mut fields = rest.split_whitespace();
        let state = fields.next().unwrap_or("");
        let _ppid = fields.next();
        let pgrp: Option<u32> = fields.next().and_then(|f| f.parse().ok());
        if pgrp == Some(pgid) && state != "Z" && state != "X" {
            live.push(pid);
        }
    }
    live.sort_unstable();
    live
}

fn wait_group_gone(pgid: u32, within: Duration) -> Result<(), Vec<u32>> {
    let end = Instant::now() + within;
    loop {
        let live = live_in_group(pgid);
        if live.is_empty() {
            return Ok(());
        }
        if Instant::now() >= end {
            return Err(live);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn kill_group(pgid: u32) {
    let _ = std::process::Command::new("sh")
        .args(["-c", "kill -s KILL -- \"-$1\" 2>/dev/null; exit 0", "sh"])
        .arg(pgid.to_string())
        .status();
}

// ------------------------------------------------------------------ redaction

/// Redact a text for the log or a reason: `pf_engine::status::redact`, the session key, and any
/// run of 32 or more hex digits (after a rebind the key's value is not known, and the key is
/// `pfk_` and 48 hex digits).
fn redacted(text: &str, key: &str) -> String {
    let mut t = redact(text);
    if !key.is_empty() {
        t = t.replace(key, REDACTED);
    }
    let mut out = String::new();
    let mut run = String::new();
    for c in t.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_hexdigit() {
            run.push(c);
            continue;
        }
        if run.len() >= 32 {
            out.push_str(REDACTED);
        } else {
            out.push_str(&run);
        }
        run.clear();
        out.push(c);
    }
    // The last character is the space added above.
    out.pop();
    out
}

/// Collapse white space, redact (see [`redacted`]) and keep the last `max_chars` characters.
fn redacted_tail(text: &str, key: &str, max_chars: usize) -> String {
    let out = redacted(text, key);
    let flat: Vec<&str> = out.split_whitespace().collect();
    let flat = flat.join(" ");
    let n = flat.chars().count();
    flat.chars().skip(n.saturating_sub(max_chars)).collect()
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The number after `Exit code ` at the start of a result's text, else `1`.
fn exit_code_of(text: &str) -> i64 {
    text.strip_prefix("Exit code ")
        .map(|r| {
            r.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
}

// ------------------------------------------------------------------ the session

struct Session {
    id: String,
    launch_dir: PathBuf,
    log_path: PathBuf,
    handle: HostHandle,
    child_pid: u32,
    /// The session key: redacted from everything logged or reported. Empty after a rebind.
    key: String,
    exit: Option<HostExit>,
    exited: bool,
    exit_done: bool,
    stopped: bool,
    group_gone: bool,
    /// The last bytes of output, for a failure reason.
    tail: Vec<u8>,
    got_output: bool,
    // Reading.
    buf: Vec<u8>,
    buf_start: u64,
    skipping: bool,
    /// The cursor after the last whole line taken.
    read_to: u64,
    acked: u64,
    /// Lines that end at or below this were handed over before a restart: their events are dropped.
    handed: u64,
    decoder: Decoder,
    expect: Expect,
    /// The cursor of the decoder's last quiet point, and its checkpoint there.
    quiet_cursor: u64,
    quiet_decoder: String,
    state: SessionState,
    turn_ended: bool,
    first_turn_started: bool,
    usage: Usage,
    last_activity_ms: u64,
    stall_reported: bool,
    stall_limit_ms: u64,
    push: PushWatch,
    queue: Vec<SessionEvent>,
    /// The `Bash` calls whose result has not come: id to command.
    bash: HashMap<String, String>,
    violation: Option<String>,
    launching: bool,
    unsaved: bool,
    pending_saved: bool,
    at_end: bool,
    next_request: u64,
}

impl Session {
    fn log(&mut self, line: &str) {
        let text = redacted(line, &self.key);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
        {
            let _ = writeln!(f, "{text}");
        }
    }

    fn write_line(&mut self, value: &Value) -> Result<(), AgentError> {
        if self.exited || self.stopped {
            return Err(failed("the seat process takes no more input"));
        }
        let mut line = serde_json::to_string(value)
            .map_err(|e| failed(format!("cannot encode a message: {e}")))?;
        line.push('\n');
        self.handle
            .input(line.as_bytes())
            .map_err(|e| failed(format!("cannot write to the seat process: {e}")))
    }

    fn user_message(&mut self, text: &str) -> Result<(), AgentError> {
        let uuid = crate::launch::uuid_v4().map_err(|e| failed(e.to_string()))?;
        self.decoder.note_send(&uuid, InputKind::Operator);
        self.write_line(&json!({
            "type": "user",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null,
            "uuid": uuid,
        }))
    }

    fn ack_to(&mut self, to: u64) {
        if to > self.acked && self.handle.ack(to).is_ok() {
            self.acked = to;
        }
    }

    /// Take what the host streams and read the lines.
    fn pump(&mut self, now: u64) {
        if self.exit_done {
            return;
        }
        let events = match self.handle.events(Duration::ZERO) {
            Ok(e) => e,
            // The host is gone, or another controller took its place.
            Err(_) => {
                self.exited = true;
                self.exit_done = true;
                return;
            }
        };
        for event in events {
            match event {
                HostEvent::Out { at, data } => {
                    self.got_output = true;
                    self.tail.extend_from_slice(&data);
                    if self.tail.len() > TAIL_KEEP_BYTES {
                        let cut = self.tail.len() - TAIL_KEEP_BYTES;
                        self.tail.drain(..cut);
                    }
                    if !self.buf.is_empty() && at != self.buf_start + self.buf.len() as u64 {
                        self.buf.clear();
                        self.skipping = true;
                    }
                    if self.buf.is_empty() {
                        self.buf_start = at;
                    }
                    self.buf.extend_from_slice(&data);
                    if self.skipping {
                        match self.buf.iter().position(|b| *b == b'\n') {
                            Some(i) => {
                                self.buf.drain(..=i);
                                self.buf_start += i as u64 + 1;
                                self.skipping = false;
                            }
                            None => {
                                self.buf_start += self.buf.len() as u64;
                                self.buf.clear();
                                continue;
                            }
                        }
                    }
                    while let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = self.buf.drain(..=i).collect();
                        self.buf_start += line.len() as u64;
                        let end = self.buf_start;
                        self.take_line(&line[..line.len() - 1], end, now);
                    }
                }
                HostEvent::Gap { from, to } => {
                    // After a rebind the host replays from what it still holds: a gap before the
                    // first byte is expected.
                    if self.got_output {
                        self.log(&format!("the host lost output from {from} to {to}"));
                    }
                    self.buf.clear();
                    self.skipping = true;
                    self.buf_start = to;
                    self.read_to = self.read_to.max(to);
                    self.decoder.after_gap();
                }
                HostEvent::Exit(exit) => {
                    if !self.buf.is_empty() && !self.skipping {
                        let end = self.buf_start + self.buf.len() as u64;
                        let line = std::mem::take(&mut self.buf);
                        self.take_line(&line, end, now);
                    }
                    self.exited = true;
                    self.read_to = self.read_to.max(exit.at);
                    self.exit = Some(exit);
                }
            }
        }
        self.at_end = true;
    }

    /// Pump, act on a violation (stop the group, end the session) and set `Ended` at the exit.
    fn refresh(&mut self, now: u64) {
        self.pump(now);
        if !self.launching
            && let Some(why) = self.violation.take()
        {
            self.log(&format!("violation: {why}"));
            let _ = self.shutdown();
        }
        if self.exited {
            self.state = SessionState::Ended;
        }
    }

    fn take_line(&mut self, raw: &[u8], end: u64, now: u64) {
        let Ok(msg) = serde_json::from_slice::<Value>(raw) else {
            // Redact first, then cut: a key across the cut would leave a part of itself.
            let shown: String = redacted(&String::from_utf8_lossy(raw), &self.key)
                .chars()
                .take(120)
                .collect();
            self.log(&format!("skipped a line that is not JSON: {shown}"));
            return;
        };
        let reread = end <= self.handed;
        self.unsaved = true;
        self.read_to = end;
        if msg["type"] == "control_response" {
            return;
        }
        let is_init = msg["type"] == "system" && msg["subtype"] == "init";
        if is_init {
            match check_init(&msg, &self.expect) {
                Ok(()) => {
                    self.first_turn_started = true;
                    self.log(&format!(
                        "init passed; apiKeySource {}",
                        msg["apiKeySource"].as_str().unwrap_or("absent")
                    ));
                }
                Err(why) if !reread => {
                    if self.violation.is_none() {
                        self.violation = Some(format!("init check failed: {why}"));
                    }
                }
                Err(_) => {}
            }
        }
        if msg["type"] == "result" && msg["is_error"] == true {
            let text = msg["result"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| text_of(&msg["errors"]));
            self.log(&format!(
                "error result, subtype {}: {text}",
                msg["subtype"].as_str().unwrap_or("none")
            ));
        }
        self.decoder.set_reread(reread);
        let mut events: Vec<ChatEvent> = Vec::new();
        let mut writes: Vec<Value> = Vec::new();
        for out in self.decoder.feed(&msg) {
            match out {
                Out::Event(e) => events.push(e),
                Out::Respond { request_id, error } if !reread => {
                    self.log(&format!(
                        "answered control request {request_id} with an error"
                    ));
                    writes.push(error_response(&request_id, &error));
                }
                Out::Respond { .. } => {}
                Out::Violation(why) if !reread => {
                    if self.violation.is_none() {
                        self.violation = Some(why);
                    }
                }
                Out::Violation(_) => {}
                Out::Log(l) => self.log(&l),
            }
        }
        for event in events {
            match event {
                ChatEvent::TurnStarted { .. } => {
                    self.state = SessionState::Working;
                    self.turn_ended = false;
                }
                ChatEvent::TurnResult { usage, .. } => {
                    self.usage.input_tokens += usage.input_tokens;
                    self.usage.output_tokens += usage.output_tokens;
                    self.usage.cache_read_tokens += usage.cache_read_tokens;
                    self.usage.cache_write_tokens += usage.cache_write_tokens;
                    self.usage.cost_micros += usage.cost_micros;
                    self.state = SessionState::Idle;
                    self.turn_ended = true;
                }
                // W25: a permission or question request gets a deny, never an allow.
                ChatEvent::ApprovalRequest {
                    request_id, tool, ..
                } => self.deny_request(&request_id, &tool, reread, &mut writes),
                ChatEvent::Question { request_id, .. } => {
                    self.deny_request(&request_id, "AskUserQuestion", reread, &mut writes);
                }
                _ => {}
            }
        }
        self.take_tool_lines(&msg, reread, end);
        if !reread {
            self.last_activity_ms = self.last_activity_ms.max(now);
            self.stall_reported = false;
            if !self.queue.contains(&SessionEvent::Activity) {
                self.queue.push(SessionEvent::Activity);
            }
        }
        for w in writes {
            let _ = self.write_line(&w);
        }
        if self.decoder.is_quiet() {
            self.quiet_cursor = end;
            self.quiet_decoder = self.decoder.checkpoint();
        }
    }

    fn deny_request(
        &mut self,
        request_id: &str,
        tool: &str,
        reread: bool,
        writes: &mut Vec<Value>,
    ) {
        self.decoder.close_request(request_id);
        if reread {
            return;
        }
        self.log(&format!(
            "denied the inbound request {request_id} for {tool}"
        ));
        writes.push(json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": request_id,
            "response": {"behavior": "deny", "message": DENY_MESSAGE},
        }}));
    }

    /// The raw `Bash` calls and their results, for the push watch: the decoder's events are capped.
    fn take_tool_lines(&mut self, msg: &Value, reread: bool, _end: u64) {
        let blocks = msg["message"]["content"].as_array();
        match msg["type"].as_str() {
            Some("assistant") => {
                for b in blocks.into_iter().flatten() {
                    if b["type"] == "tool_use"
                        && b["name"] == "Bash"
                        && let (Some(id), Some(cmd)) =
                            (b["id"].as_str(), b["input"]["command"].as_str())
                    {
                        self.bash.insert(id.to_string(), cmd.to_string());
                    }
                }
            }
            Some("user") => {
                for b in blocks.into_iter().flatten() {
                    if b["type"] != "tool_result" {
                        continue;
                    }
                    let Some(id) = b["tool_use_id"].as_str() else {
                        continue;
                    };
                    let Some(command) = self.bash.remove(id) else {
                        continue;
                    };
                    // A hook-denied call never ran.
                    let never_ran = msg["tool_result_meta"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|m| m["id"] == id && m.get("non_execution_kind").is_some());
                    // The saved watch holds a call read again, and a second look at git would
                    // take a later move of a ref, in an event that is dropped.
                    if never_ran || reread {
                        continue;
                    }
                    let code = if msg["tool_use_result"]["interrupted"] == true {
                        None
                    } else if b["is_error"] == true {
                        Some(exit_code_of(&text_of(&b["content"])))
                    } else {
                        Some(0)
                    };
                    self.queue.extend(self.push.on_bash(&command, code));
                }
            }
            _ => {}
        }
    }

    /// The position without `pending` and `handed`: the live state, and the cursor and decoder
    /// checkpoint of the last quiet point.
    fn position_body(&self) -> Value {
        let mut p = json!({
            "v": POSITION_VERSION,
            "cursor": self.quiet_cursor,
            "usage": serde_json::to_value(self.usage).unwrap_or(Value::Null),
            "state": state_name(self.state),
            "turn_ended": self.turn_ended,
            "first_turn_started": self.first_turn_started,
            "last_activity_ms": self.last_activity_ms,
            "decoder": self.quiet_decoder,
            "launch_dir": self.launch_dir.display().to_string(),
            "expect": {
                "tools": self.expect.tools,
                "plugins": self.expect.plugins.iter().map(|(n, v)| json!([n, v])).collect::<Vec<_>>(),
                "skills": self.expect.skills,
                "version": self.expect.version,
            },
        });
        if let Some(map) = p.as_object_mut() {
            self.push.position_into(map);
        }
        p
    }

    /// Save the position (the live state, the pending events, how far events were handed over),
    /// then acknowledge the host's output below the quiet cursor.
    fn save(&mut self, hosts: &dyn SessionHosts) -> Result<(), AgentError> {
        let pending: Vec<Value> = self.queue.iter().filter_map(event_to_json).collect();
        let mut position = self.position_body();
        position["pending"] = json!(pending);
        position["handed"] = json!(self.read_to.max(self.handed));
        hosts
            .save_position(&self.id, position)
            .map_err(|e| failed(format!("cannot save the position of {}: {e}", self.id)))?;
        self.handed = self.read_to.max(self.handed);
        self.unsaved = false;
        self.pending_saved = !pending.is_empty();
        self.ack_to(self.quiet_cursor);
        Ok(())
    }

    fn restore(&mut self, p: &Value, version: &str) -> Result<(), String> {
        if p.get("v").and_then(Value::as_u64) != Some(POSITION_VERSION) {
            return Err("its version is not known".to_string());
        }
        let cursor = p["cursor"].as_u64().ok_or("it has no cursor")?;
        self.usage = p
            .get("usage")
            .and_then(|u| serde_json::from_value(u.clone()).ok())
            .ok_or("its usage is unreadable")?;
        self.state = p["state"]
            .as_str()
            .and_then(state_from)
            .ok_or("it has no state")?;
        self.turn_ended = p["turn_ended"].as_bool().unwrap_or(false);
        self.first_turn_started = p["first_turn_started"].as_bool().unwrap_or(false);
        self.last_activity_ms = p["last_activity_ms"].as_u64().unwrap_or(0);
        let checkpoint = p["decoder"].as_str().ok_or("it has no decoder")?;
        self.decoder =
            Decoder::restore(version, false, checkpoint).ok_or("its decoder is unreadable")?;
        self.push.restore_from(p);
        self.handed = p["handed"].as_u64().unwrap_or(cursor);
        self.read_to = cursor;
        self.quiet_cursor = cursor;
        self.quiet_decoder = checkpoint.to_string();
        let mut queue: Vec<SessionEvent> = p["pending"]
            .as_array()
            .map(|a| a.iter().filter_map(event_from_json).collect())
            .unwrap_or_default();
        self.pending_saved = !queue.is_empty();
        queue.append(&mut self.queue);
        self.queue = queue;
        Ok(())
    }

    fn exit_text(&self) -> String {
        match &self.exit {
            Some(HostExit { code: Some(c), .. }) => c.to_string(),
            Some(HostExit {
                signal: Some(s), ..
            }) => format!("signal {s}"),
            _ => "an unknown status".to_string(),
        }
    }

    fn output_tail(&self, max_chars: usize) -> String {
        redacted_tail(&String::from_utf8_lossy(&self.tail), &self.key, max_chars)
    }

    /// End the host and wait until its child's process group is gone.
    fn shutdown(&mut self) -> Result<(), AgentError> {
        if !self.group_gone {
            let _ = self.handle.stop();
            let mut gone = wait_group_gone(self.child_pid, GROUP_GRACE);
            if gone.is_err() {
                kill_group(self.child_pid);
                gone = wait_group_gone(self.child_pid, GROUP_AFTER_KILL);
            }
            if let Err(pids) = gone {
                let list: Vec<String> = pids.iter().map(u32::to_string).collect();
                return Err(failed(format!(
                    "the group of {} still has a live process: {}",
                    self.id,
                    list.join(", ")
                )));
            }
            self.group_gone = true;
        }
        self.exited = true;
        self.exit_done = true;
        self.stopped = true;
        self.state = SessionState::Ended;
        Ok(())
    }
}

// ------------------------------------------------------------------ the adapter

/// The Claude Code seat adapter.
pub struct ClaudeSeat {
    cfg: SeatConfig,
    hosts: Arc<dyn SessionHosts>,
    resolver: Resolver,
    sessions: Mutex<HashMap<String, Arc<Mutex<Session>>>>,
}

fn record_text<'a>(record: &'a Value, path: &[&str]) -> &'a str {
    let mut v = record;
    for key in path {
        v = &v[*key];
    }
    v.as_str().unwrap_or_default()
}

impl ClaudeSeat {
    pub fn new(cfg: SeatConfig, hosts: Arc<dyn SessionHosts>) -> ClaudeSeat {
        ClaudeSeat {
            cfg,
            hosts,
            resolver: Resolver::default(),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// The adapter's log of a session.
    pub fn log_file(&self, session: &SessionRef) -> Option<PathBuf> {
        self.find(session)
            .ok()
            .map(|s| s.lock().unwrap_or_else(|e| e.into_inner()).log_path.clone())
    }

    fn find(&self, session: &SessionRef) -> Result<Arc<Mutex<Session>>, AgentError> {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session.0)
            .cloned()
            .ok_or_else(|| failed(format!("session {} is unknown", session.0)))
    }

    fn binary(&self) -> Result<(PathBuf, String, String), AgentError> {
        let rt = self
            .resolver
            .resolve(
                &self.cfg.share_dir,
                &self.cfg.pin,
                self.cfg.claude_bin_override.as_deref(),
            )
            .map_err(|e| match e {
                ChatError::Failed(t) => failed(t),
                other => refused(other.to_string()),
            })?;
        let sha = if rt.qualified {
            pinned::host_platform()
                .and_then(|k| self.cfg.pin.platforms.get(k))
                .map(|(sha, _)| sha.clone())
                .unwrap_or_default()
        } else {
            hash_file(&rt.bin)
                .map_err(|e| failed(format!("cannot hash {}: {e}", rt.bin.display())))?
        };
        Ok((rt.bin, rt.version, sha))
    }

    fn push_settings(&self, plan: &LaunchPlan, cwd: &Path) -> PushSettings {
        PushSettings {
            repo: setting(plan, "repo").map_or_else(|| self.cfg.repo.clone(), str::to_string),
            cwd: cwd.to_path_buf(),
            push_dir: setting(plan, "push_dir").map(PathBuf::from),
            push_branch: setting(plan, "push_branch").map(str::to_string),
            remote: setting(plan, "remote").unwrap_or("origin").to_string(),
            default_branch: setting(plan, "default_branch").map(str::to_string),
        }
    }

    fn launch_inner(&self, plan: &LaunchPlan) -> Result<SessionRef, AgentError> {
        let parse_num = |key: &str, default: u64| -> Result<u64, AgentError> {
            match setting(plan, key) {
                None => Ok(default),
                Some(t) => t.parse::<u64>().ok().filter(|n| *n >= 1).ok_or_else(|| {
                    refused(format!(
                        "the setting {key} must be a whole number of 1 or more"
                    ))
                }),
            }
        };
        let prepared = build::prepare(
            plan,
            &self.cfg.inherited_env,
            self.cfg.brief_root.as_deref(),
        )?;
        let first_turn = parse_num("first_turn_seconds", self.cfg.first_turn_seconds)?;
        let stall_minutes = parse_num("stall_minutes", self.cfg.stall_minutes)?;
        let (bin, version, sha) = self.binary()?;

        let session_id = build::new_session_id()?;
        let launch_dir = build::launch_dir(&prepared.run_dir, &plan.unit_id, &session_id);
        std::fs::create_dir_all(&launch_dir)
            .map_err(|e| refused(format!("cannot make {}: {e}", launch_dir.display())))?;
        let write = |name: &str, v: &Value| -> Result<(), AgentError> {
            std::fs::write(
                launch_dir.join(name),
                serde_json::to_string_pretty(v).unwrap_or_default() + "\n",
            )
            .map_err(|e| refused(format!("cannot write {name} of the launch: {e}")))
        };
        write("settings.json", &build::settings_json(&prepared.hook_cmd))?;
        write("mcp.json", &build::mcp_json())?;
        let sources: Vec<PathBuf> = csv(setting(plan, "plugins").unwrap_or_default())
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let declared = csv(setting(plan, "skills").unwrap_or_default());
        let delivered: Delivered =
            build_plugins(&sources, &declared, &launch_dir).map_err(refused)?;
        let names: Vec<String> = delivered.plugins.iter().map(|p| p.name.clone()).collect();
        let mut argv = vec![bin.display().to_string()];
        argv.extend(build::argv(&ArgvParts {
            model: &prepared.model,
            effort: prepared.effort.as_deref(),
            budget: &prepared.budget,
            launch_dir: &launch_dir,
            plugin_names: &names,
            briefs: &prepared.briefs,
            session_id: &session_id,
        }));
        // The watch is built before the host starts, so a refusal leaves no host to shut down.
        let push =
            PushWatch::at_launch("", self.push_settings(plan, &prepared.cwd)).map_err(refused)?;
        let key = prepared
            .secrets
            .get(build::SECRET_ENV)
            .cloned()
            .unwrap_or_default();
        let launch = HostLaunch {
            session_kind: "seat".to_string(),
            session_key: format!("{}/{}", plan.run_id, plan.unit_id),
            argv,
            cwd: prepared.cwd.display().to_string(),
            env: prepared.env.clone(),
            files: Vec::new(),
            secrets: prepared.secrets.clone(),
            transport: HostTransport::Pipes,
            runtime: json!({
                "id": RUNTIME_ID,
                "version": version,
                "binary_path": bin.display().to_string(),
                "sha256": sha,
                "delivered": delivered.to_json(),
            }),
            settings: serde_json::to_value(&plan.settings).unwrap_or(Value::Null),
            run_binding: json!({
                "run_id": plan.run_id,
                "unit_id": plan.unit_id,
                "stage": plan.stage,
                "role": plan.role,
                "model": plan.model,
                "attempt": plan.attempt,
            }),
            resume: json!({"kind": "none"}),
        };
        let handle = self
            .hosts
            .launch(launch)
            .map_err(|e| failed(format!("cannot start the seat in a host: {e}")))?;
        let unit = handle.unit.clone();
        let now = (self.cfg.clock_ms)();
        let expect = Expect {
            tools: SEAT_TOOLS.split(',').map(str::to_string).collect(),
            plugins: delivered
                .plugins
                .iter()
                .map(|p| (p.name.clone(), p.version.clone()))
                .collect(),
            skills: delivered.skills.clone(),
            version: version.clone(),
        };
        let decoder = Decoder::new(&version, &session_id, false);
        let mut session = Session {
            id: unit.clone(),
            log_path: launch_dir.join("adapter.log"),
            launch_dir,
            child_pid: handle.child_pid,
            exit: handle.exit.clone(),
            exited: handle.exit.is_some(),
            exit_done: false,
            stopped: false,
            group_gone: false,
            key,
            tail: Vec::new(),
            got_output: false,
            buf: Vec::new(),
            buf_start: 0,
            skipping: false,
            read_to: 0,
            acked: 0,
            handed: 0,
            // The quiet point before any output: a restart before the next one reads the
            // `init` again.
            quiet_cursor: 0,
            quiet_decoder: decoder.checkpoint(),
            decoder,
            expect,
            state: SessionState::Working,
            turn_ended: false,
            first_turn_started: false,
            usage: Usage::default(),
            last_activity_ms: now,
            stall_reported: false,
            stall_limit_ms: stall_minutes * 60_000,
            push: push.with_id(&unit),
            queue: Vec::new(),
            bash: HashMap::new(),
            violation: None,
            launching: true,
            unsaved: false,
            pending_saved: false,
            at_end: false,
            next_request: 0,
            handle,
        };
        if let Err(e) = session.handle.read(0) {
            let _ = session.shutdown();
            return Err(failed(format!("cannot read the output of {unit}: {e}")));
        }
        // A CLI that exits at once closes its input: the write fails, and the exit tail below
        // is the better reason. A write that fails while the CLI lives is the error.
        let mut write_error = session.user_message(&prepared.message).err();
        if write_error.is_some() {
            let end = Instant::now() + Duration::from_secs(2);
            while !session.exited && Instant::now() < end {
                session.pump((self.cfg.clock_ms)());
                std::thread::sleep(Duration::from_millis(20));
            }
            if !session.exited {
                let _ = session.shutdown();
                return Err(write_error.take().unwrap_or_else(|| failed("write failed")));
            }
        }
        // The first turn: a passing `init` in time, or the launch fails and the host ends first.
        let end = Instant::now() + Duration::from_secs(first_turn);
        loop {
            session.refresh((self.cfg.clock_ms)());
            if let Some(why) = session.violation.take() {
                let _ = session.shutdown();
                return Err(refused(why));
            }
            if session.first_turn_started {
                break;
            }
            let timed_out = Instant::now() >= end;
            if session.exited || timed_out {
                let head = if session.exited {
                    format!(
                        "the CLI exited with {} before a first turn; output: ",
                        session.exit_text()
                    )
                } else {
                    format!("no first turn in {first_turn} s; output: ")
                };
                let room = REASON_MAX_CHARS
                    .saturating_sub(ENGINE_FAILED_PREFIX_CHARS + head.chars().count());
                let tail = session.output_tail(OUTPUT_TAIL_CHARS.min(room));
                let _ = session.shutdown();
                return Err(failed(format!("{head}{tail}")));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        session.launching = false;
        if let Err(e) = session.save(self.hosts.as_ref()) {
            let _ = session.shutdown();
            return Err(e);
        }
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(unit.clone(), Arc::new(Mutex::new(session)));
        Ok(SessionRef(unit))
    }

    fn rebind_session(&self, handle: HostHandle) -> Result<RebindOutcome, AgentError> {
        let unit = handle.unit.clone();
        let unreachable = |why: String| Ok(RebindOutcome::Unreachable { why });
        let position = match self.hosts.position(&unit) {
            Ok(Some(p)) => p,
            Ok(None) => return unreachable(format!("no stored position for {unit}")),
            Err(e) => return unreachable(format!("cannot read the position of {unit}: {e}")),
        };
        let record = handle.record.clone();
        let version = record_text(&record, &["runtime", "version"]).to_string();
        let launch_dir = PathBuf::from(position["launch_dir"].as_str().unwrap_or_default());
        if version.is_empty() || launch_dir.as_os_str().is_empty() {
            return unreachable(format!(
                "the launch record or position of {unit} names no CLI version or launch directory"
            ));
        }
        let e = &position["expect"];
        let strings = |v: &Value| -> Vec<String> {
            v.as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        };
        let expect = Expect {
            tools: strings(&e["tools"]),
            plugins: e["plugins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string())))
                .collect(),
            skills: strings(&e["skills"]),
            version: e["version"].as_str().unwrap_or(&version).to_string(),
        };
        let text = |key: &str| record_text(&record, &["settings", key]);
        let stall_minutes = text("stall_minutes")
            .parse::<u64>()
            .ok()
            .filter(|n| *n >= 1)
            .unwrap_or(self.cfg.stall_minutes);
        let nonempty = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let push = PushWatch::at_rebind(
            &unit,
            PushSettings {
                repo: nonempty(text("repo")).unwrap_or_else(|| self.cfg.repo.clone()),
                cwd: PathBuf::from(record_text(&record, &["cwd"])),
                push_dir: nonempty(text("push_dir")).map(PathBuf::from),
                push_branch: nonempty(text("push_branch")),
                remote: nonempty(text("remote")).unwrap_or_else(|| "origin".to_string()),
                default_branch: None,
            },
        );
        let mut session = Session {
            id: unit.clone(),
            log_path: launch_dir.join("adapter.log"),
            launch_dir,
            child_pid: handle.child_pid,
            exit: handle.exit.clone(),
            exited: handle.exit.is_some(),
            exit_done: false,
            stopped: false,
            group_gone: false,
            key: String::new(),
            tail: Vec::new(),
            got_output: false,
            buf: Vec::new(),
            buf_start: 0,
            skipping: false,
            read_to: 0,
            acked: 0,
            handed: 0,
            // `restore` sets the decoder and its quiet point.
            decoder: Decoder::new(&version, "", false),
            quiet_cursor: 0,
            quiet_decoder: String::new(),
            expect,
            state: SessionState::Working,
            turn_ended: false,
            first_turn_started: false,
            usage: Usage::default(),
            last_activity_ms: (self.cfg.clock_ms)(),
            stall_reported: false,
            stall_limit_ms: stall_minutes * 60_000,
            push,
            queue: Vec::new(),
            bash: HashMap::new(),
            violation: None,
            launching: false,
            unsaved: false,
            pending_saved: false,
            at_end: false,
            next_request: 0,
            handle,
        };
        if let Err(why) = session.restore(&position, &version) {
            return unreachable(format!(
                "the stored position of {unit} is unreadable: {why}"
            ));
        }
        // Read on from the acknowledged cursor: the position's quiet point.
        let from = session.read_to;
        session.acked = from;
        session.buf_start = from;
        if let Err(e) = session.handle.read(from) {
            return unreachable(format!("cannot read the output of {unit}: {e}"));
        }
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(unit, Arc::new(Mutex::new(session)));
        Ok(RebindOutcome::Survived)
    }
}

impl AgentPort for ClaudeSeat {
    fn launch(&self, plan: &LaunchPlan) -> Result<SessionRef, AgentError> {
        self.launch_inner(plan)
    }

    fn status(&self, session: &SessionRef) -> Result<SessionStatus, AgentError> {
        let s = self.find(session)?;
        let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
        s.refresh((self.cfg.clock_ms)());
        Ok(SessionStatus {
            state: s.state,
            turn_ended: s.turn_ended,
            first_turn_started: s.first_turn_started,
        })
    }

    fn deliver(&self, session: &SessionRef, message: &str) -> Result<(), AgentError> {
        let s = self.find(session)?;
        let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
        s.refresh((self.cfg.clock_ms)());
        if s.state != SessionState::Idle {
            return Err(failed(
                "the session is not idle; a message reaches an idle session only",
            ));
        }
        s.user_message(message)?;
        s.state = SessionState::Working;
        s.turn_ended = false;
        s.unsaved = true;
        Ok(())
    }

    fn interrupt(&self, session: &SessionRef) -> Result<(), AgentError> {
        let s = self.find(session)?;
        let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
        s.refresh((self.cfg.clock_ms)());
        if s.state != SessionState::Working {
            return Ok(());
        }
        s.next_request += 1;
        let id = format!("pf-seat-{}", s.next_request);
        s.write_line(&json!({
            "type": "control_request",
            "request_id": id,
            "request": {"subtype": "interrupt"},
        }))
    }

    fn usage(&self, session: &SessionRef) -> Result<Usage, AgentError> {
        let s = self.find(session)?;
        let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
        s.refresh((self.cfg.clock_ms)());
        Ok(s.usage)
    }

    fn answer_dialog(
        &self,
        _session: &SessionRef,
        _dialog: &Dialog,
    ) -> Result<DialogAnswer, AgentError> {
        Ok(DialogAnswer::Unknown)
    }

    fn apply_rules(&self, plan: &mut LaunchPlan, rules: &RuleSet) -> Result<(), AgentError> {
        if !rules.prompts_off {
            return Err(refused(
                "a seat runs with permission prompts off, and the rule set says they are on",
            ));
        }
        plan.settings
            .insert("rule_set".to_string(), rules.name.clone());
        plan.settings
            .insert("rule_deny".to_string(), rules.deny.join(","));
        Ok(())
    }

    fn remove_ask_tool(&self, plan: &mut LaunchPlan) -> Result<(), AgentError> {
        // `--tools` holds no ask tool. The setting records the duty.
        plan.settings
            .insert("ask_tool".to_string(), "off".to_string());
        Ok(())
    }

    fn hand_off(
        &self,
        session: &SessionRef,
        successor: &LaunchPlan,
    ) -> Result<SessionRef, AgentError> {
        self.stop(session)?;
        self.launch(successor)
    }

    fn is_alive(&self, session: &SessionRef) -> Result<bool, AgentError> {
        let Ok(s) = self.find(session) else {
            return Ok(false);
        };
        let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
        s.pump((self.cfg.clock_ms)());
        Ok(!s.exited && !s.stopped)
    }

    fn process_id(&self, session: &SessionRef) -> Option<u32> {
        let s = self.find(session).ok()?;
        let s = s.lock().unwrap_or_else(|e| e.into_inner());
        (!s.exited && !s.stopped).then_some(s.child_pid)
    }

    fn rebind(&self, session: &SessionRef) -> Result<RebindOutcome, AgentError> {
        match self.hosts.rebind(&session.0) {
            Rebind::Lost { exit } => {
                self.sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&session.0);
                let cause = exit
                    .as_str()
                    .map_or_else(|| exit.to_string(), str::to_string);
                Ok(RebindOutcome::Lost { cause })
            }
            Rebind::Unreachable { why } => Ok(RebindOutcome::Unreachable { why }),
            Rebind::Survived(handle) => self.rebind_session(handle),
        }
    }

    fn stop(&self, session: &SessionRef) -> Result<(), AgentError> {
        let Ok(s) = self.find(session) else {
            return Ok(());
        };
        let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
        s.shutdown()
    }

    fn resolve_plugin(
        &self,
        _name: &str,
        _min_version: &str,
    ) -> Result<ResolvedPlugin, AgentError> {
        Err(refused(
            "a Claude Code seat resolves no plugin; it builds its plugins from the controller's pinned copies",
        ))
    }

    fn drain_events(&self, session: &SessionRef) -> Result<Vec<SessionEvent>, AgentError> {
        let s = self.find(session)?;
        let mut s = s.lock().unwrap_or_else(|e| e.into_inner());
        let now = (self.cfg.clock_ms)();
        s.refresh(now);
        if s.state == SessionState::Working
            && !s.stall_reported
            && now.saturating_sub(s.last_activity_ms) > s.stall_limit_ms
        {
            s.stall_reported = true;
            let tail = s.output_tail(OUTPUT_TAIL_CHARS);
            s.queue.push(SessionEvent::Stalled { screen_tail: tail });
        }
        let persisted = s.queue.iter().any(|e| event_to_json(e).is_some());
        if s.unsaved || persisted || s.pending_saved {
            s.save(self.hosts.as_ref())?;
        }
        if s.exited && !s.exit_done && s.at_end && !persisted {
            let _ = s.handle.exit_ack();
            s.exit_done = true;
        }
        Ok(std::mem::take(&mut s.queue))
    }
}
