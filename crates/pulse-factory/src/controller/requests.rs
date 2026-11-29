//! The verbs of requests and the claim: `requests`, `show`, `claim`, `answer`, `clear` and `ack`
//! (`docs/contracts/cli.md`, `docs/contracts/requests.md`; ADR-0005, ADR-0006, ADR-0009).
//!
//! `requests` and `show` read the store and need no claim. `claim`, `answer`, `clear` and `ack`
//! change who may act and what runs, so each one first checks who calls: a process that holds
//! `PF_SEAT_TOKEN`, or descends from a seat the controller launched and still tracks, is refused.
//! A `/proc` read that fails refuses too. The claim token reaches no log, ledger line, status,
//! request body or error text: the controller hands it out once, and keeps only its hash.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use pf_api::types::{ClaimRecord, Decision, RequestDetail, RequestList, RequestSummary};
use pf_engine::admission::RunView;
use pf_engine::claim::{AnswerAct, Line, check_claim_in, claim_of_hash, holder_device, sha256_hex};
use pf_engine::merge::blocked_by;
use pf_engine::port::agent::SessionRef;
use pf_engine::port::store::{ClaimRow, DeviceRow, RequestKind, RequestRow, RequestStatus, Store};
use pf_ipc::{Peer, Response};
use serde_json::{Value, json};

use super::seat::{hex, random_bytes};
use super::{Controller, RunHandle, lock};

pub const SCHEMA_VERSION: u32 = 1;

/// The most parents the caller check follows. A chain that is longer, or that does not reach the
/// first process, refuses.
pub(super) const MAX_ANCESTORS: usize = 64;

/// The number of random bytes in a claim token.
const TOKEN_BYTES: usize = 32;

/// The SHA-256 of a claim token as a client presents it: 64 hex digits that stand for
/// [`TOKEN_BYTES`] bytes. The hash is over those bytes.
pub fn token_hash(token: &str) -> Option<String> {
    let token = token.trim();
    if token.len() != TOKEN_BYTES * 2 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..token.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&token[i..i + 2], 16).ok())
        .collect();
    Some(sha256_hex(&bytes?))
}

fn err(why: impl Into<String>) -> Response {
    Response::err(why)
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

/// The parent of a process, from `<proc>/<pid>/stat`. The name field can hold spaces and
/// parentheses, so the line is cut after its last `)`.
pub(super) fn parent_of(proc_root: &Path, pid: u32) -> Result<u32, String> {
    let path = proc_root.join(pid.to_string()).join("stat");
    let line = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let after = line
        .rfind(')')
        .map(|i| &line[i + 1..])
        .ok_or_else(|| format!("{} is not a process stat line", path.display()))?;
    after
        .split_whitespace()
        .nth(1)
        .and_then(|ppid| ppid.parse().ok())
        .ok_or_else(|| format!("{} holds no parent process", path.display()))
}

/// Does the environment text of a process (`NAME=value` entries split by NUL) hold the seat token?
pub(super) fn environment_has_seat_token(environ: &[u8]) -> bool {
    environ
        .split(|b| *b == 0)
        .any(|entry| entry.starts_with(b"PF_SEAT_TOKEN="))
}

/// The name of the variable the controller puts in the environment of every chat it opens. Its value
/// is the session ID. A child that a chat detaches from its process tree keeps the chat's
/// environment, so the variable marks it where the ancestry walk cannot. It is a speed bump against
/// a cooperating or accidental chat, not a boundary (`docs/contracts/requests.md`, "The caller
/// check").
pub const CHAT_MARKER: &str = "PULSE_FACTORY_CHAT";

/// The session a process runs under, when its environment text holds the chat marker.
pub(super) fn environment_chat_marker(environ: &[u8]) -> Option<String> {
    let prefix = format!("{CHAT_MARKER}=");
    environ.split(|b| *b == 0).find_map(|entry| {
        entry
            .strip_prefix(prefix.as_bytes())
            .map(|v| String::from_utf8_lossy(v).into_owned())
    })
}

/// A marker value that names a session: `S-` and digits, at most 20 characters in all.
pub(super) fn marker_session(value: &str) -> Option<&str> {
    let digits = value.strip_prefix("S-")?;
    (value.len() <= 20 && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then_some(value)
}

/// The key that names a caller by its chat marker: `chat:<S-n>`, or `chat:invalid` for any other
/// value. Neither the ledger nor a refusal text ever holds the raw value, which the caller chose.
pub(super) fn chat_marker_key(value: &str) -> String {
    match marker_session(value) {
        Some(session) => format!("chat:{session}"),
        None => "chat:invalid".to_string(),
    }
}

impl Controller {
    /// The processes of the seats the controller launched and still tracks: the sessions with an
    /// open row, whose adapter says which process they run.
    pub(super) fn tracked_seat_pids(&self) -> HashSet<u32> {
        let mut pids = HashSet::new();
        for handle in self.handles() {
            let Ok(sessions) = self.store.sessions(&handle.info.run_id) else {
                continue;
            };
            for session in sessions.iter().filter(|s| !s.ended) {
                if let Some(pid) = session
                    .process_ref
                    .as_ref()
                    .and_then(|r| handle.agent.process_id(&SessionRef(r.clone())))
                {
                    pids.insert(pid);
                }
            }
        }
        pids
    }

    /// Refuse a caller that is, or descends from, a seat (ADR-0005), or that is, or descends from,
    /// one of the live chat processes (Q2 rule 2): a chat cannot drive its own chat or another one,
    /// and it cannot claim, answer, clear, ack, arm, pair or revoke. Every failed read refuses. So is
    /// a caller whose environment holds the chat marker, which a child detached from the chat
    /// keeps (`r1.s4.w1`, R10).
    pub(super) fn check_chat_caller(&self, verb: &str, peer: Peer) -> Result<(), String> {
        let chats: HashSet<u32> = self
            .live_chats()
            .iter()
            .filter_map(|l| l.port.process_id(&l.chat))
            .collect();
        self.check_caller_among(verb, peer, &chats)
    }

    fn check_caller_among(
        &self,
        verb: &str,
        peer: Peer,
        chat_pids: &HashSet<u32>,
    ) -> Result<(), String> {
        let refuse = |why: String| format!("{verb} refused: {why}");
        let pid = peer.pid.ok_or_else(|| {
            refuse("the controller cannot tell which process called, so it refuses".to_string())
        })?;
        let proc_root = &self.cfg.proc_root;
        let environ_path = proc_root.join(pid.to_string()).join("environ");
        let environ = std::fs::read(&environ_path).map_err(|e| {
            refuse(format!(
                "cannot read {} ({e}), so the controller cannot tell the caller is not a seat",
                environ_path.display()
            ))
        })?;
        if environment_has_seat_token(&environ) {
            return Err(refuse(
                "PF_SEAT_TOKEN is in the caller's environment, so it is a seat".to_string(),
            ));
        }
        if let Some(value) = environment_chat_marker(&environ) {
            return Err(refuse(match marker_session(&value) {
                Some(session) => format!(
                    "{CHAT_MARKER} is in the caller's environment, so it runs under chat session {session}"
                ),
                None => format!(
                    "{CHAT_MARKER} is in the caller's environment with a value that names no session (chat:invalid), so it runs under a chat"
                ),
            }));
        }
        let seats = self.tracked_seat_pids();
        let mut current = pid;
        for _ in 0..MAX_ANCESTORS {
            if seats.contains(&current) {
                return Err(refuse(format!(
                    "the caller is, or descends from, seat process {current}"
                )));
            }
            if chat_pids.contains(&current) {
                return Err(refuse(format!(
                    "the caller is, or descends from, chat process {current}"
                )));
            }
            let parent = parent_of(proc_root, current).map_err(refuse)?;
            if parent <= 1 {
                return Ok(());
            }
            current = parent;
        }
        Err(refuse(format!(
            "the caller's parent chain is longer than {MAX_ANCESTORS} processes, so the controller cannot clear it"
        )))
    }

    /// Which chat session a `propose` caller runs under (`r1.s4.w2`, W16). The refusal is the cause
    /// alone: `propose` puts `propose refused:` before it. The walk of the caller's
    /// ancestors finds a live chat process, and that is the only way a caller names a session:
    /// `PULSE_FACTORY_CHAT` never identifies a caller, it only refuses. In this order:
    /// 1. a seat, by token or by a tracked seat on the chain, is refused, and so is a failed read;
    /// 2. a live chat process on the chain names the session, unless the marker names another one;
    /// 3. no chat on the chain but the marker held (a child the chat detached) is refused;
    /// 4. neither is refused.
    pub(super) fn identify_chat_caller(&self, peer: Peer) -> Result<String, String> {
        let refuse = |why: String| why;
        let pid = peer.pid.ok_or_else(|| {
            refuse("the controller cannot tell which process called, so it refuses".to_string())
        })?;
        let proc_root = &self.cfg.proc_root;
        let environ_path = proc_root.join(pid.to_string()).join("environ");
        let environ = std::fs::read(&environ_path).map_err(|e| {
            refuse(format!(
                "cannot read {} ({e}), so the controller cannot tell the caller is not a seat",
                environ_path.display()
            ))
        })?;
        if environment_has_seat_token(&environ) {
            return Err(refuse(
                "PF_SEAT_TOKEN is in the caller's environment, so it is a seat".to_string(),
            ));
        }
        let marker = environment_chat_marker(&environ);
        let seats = self.tracked_seat_pids();
        let chats: Vec<(u32, String)> = self
            .live_chats()
            .iter()
            .filter_map(|l| l.port.process_id(&l.chat).map(|p| (p, l.session.clone())))
            .collect();
        let mut found: Option<(u32, String)> = None;
        let mut current = pid;
        let mut reached_top = false;
        for _ in 0..MAX_ANCESTORS {
            if seats.contains(&current) {
                return Err(refuse(format!(
                    "the caller is, or descends from, seat process {current}, so it is a seat"
                )));
            }
            if let Some((p, session)) = chats.iter().find(|(p, _)| *p == current) {
                found = Some((*p, session.clone()));
                break;
            }
            let parent = parent_of(proc_root, current).map_err(refuse)?;
            if parent <= 1 {
                reached_top = true;
                break;
            }
            current = parent;
        }
        match (found, marker) {
            (Some((chat_pid, session)), Some(value)) => {
                if marker_session(&value) == Some(session.as_str()) {
                    Ok(session)
                } else {
                    Err(refuse(format!(
                        "the chat marker names {}, but the caller runs under chat process {chat_pid} of {session}",
                        marker_session(&value).unwrap_or("chat:invalid")
                    )))
                }
            }
            (Some((_, session)), None) => Ok(session),
            (None, _) if !reached_top => Err(refuse(format!(
                "the caller's parent chain is longer than {MAX_ANCESTORS} processes, so the controller cannot clear it"
            ))),
            (None, Some(_)) => Err(refuse(format!(
                "the caller holds {CHAT_MARKER} but runs under no live chat process; the marker never names the caller"
            ))),
            (None, None) => Err(refuse(
                "the caller runs under no chat session; propose posts a start card into the calling chat, and an operator on this host starts a run with pulse-factory arm".to_string(),
            )),
        }
    }

    /// The generation of the claim that owns the token the request carries. A fenced or unknown
    /// token is refused, and the refusal never repeats the token.
    fn claim_generation(&self, args: &Value) -> Result<u64, String> {
        let token = text(args, "token").ok_or("the request carries no claim token")?;
        let hash = token_hash(token).ok_or("the claim token is not 64 hex digits")?;
        let claims = self.store.claims().map_err(|e| e.to_string())?;
        let owner = claim_of_hash(&claims, &hash)
            .ok_or("the claim token matches no claim: claim again with `pulse-factory claim`")?;
        check_claim_in(&claims, owner.generation).map_err(|why| {
            // A paired device took the claim: say so, so the operator knows where it went.
            let current = claims.iter().find(|c| c.fenced_at.is_none());
            match current {
                Some(c) if holder_device(&c.holder).is_some() => format!(
                    "{why}: the claim moved to {} at {}; claim again with pulse-factory claim",
                    c.holder, c.claimed_at
                ),
                _ => why,
            }
        })?;
        Ok(owner.generation)
    }

    /// The run a claim is taken in: the one named, else the latest that is not at an end state.
    fn claim_run(&self, run: Option<&str>) -> Result<Arc<RunHandle>, String> {
        if run.is_some() {
            return self.find(run);
        }
        self.handles()
            .into_iter()
            .rev()
            .find(|h| {
                self.store
                    .run(&h.info.run_id)
                    .ok()
                    .flatten()
                    .is_some_and(|r| r.state == pf_engine::port::store::RunState::Active)
            })
            .ok_or_else(|| "there is no run that takes a claim: every run has ended".to_string())
    }

    // ------------------------------------------------------------------ claim

    pub(super) fn verb_claim(&self, args: &Value, peer: Peer) -> Response {
        if let Err(why) = self.check_chat_caller("claim", peer) {
            return err(why);
        }
        let holder = text(args, "holder").unwrap_or_default();
        if holder.trim().is_empty() {
            return err("claim refused: the claim needs a holder label");
        }
        // A label that reads as a paired device is the controller's to make (`r1.s4.w1`, R9).
        // Check the form the engine stores: `Engine::claim` flattens the label with
        // `one_line_reason`, which drops control characters, so a raw check can be bypassed.
        if pf_engine::status::one_line_reason(holder).starts_with("device ") {
            return err("claim refused: the holder label \"device …\" is kept for paired devices");
        }
        let handle = match self.claim_run(text(args, "run")) {
            Ok(h) => h,
            Err(why) => return err(format!("claim refused: {why}")),
        };
        // Fail closed: with no random bytes there is no token, and so no claim.
        let token = match random_bytes(&self.cfg.random_device, TOKEN_BYTES) {
            Ok(bytes) => hex(&bytes),
            Err(why) => return err(format!("claim refused: no token can be made: {why}")),
        };
        let Some(hash) = token_hash(&token) else {
            return err("claim refused: the token has the wrong shape");
        };
        let _one_at_a_time = lock(&self.claim_lock);
        match handle.engine.claim(holder, &hash) {
            Ok(granted) => Response::ok(json!({
                "schema_version": SCHEMA_VERSION,
                "generation": granted.generation,
                "holder": holder.trim(),
                "run": handle.info.run_id,
                // The only time the token leaves the controller.
                "token": token,
            })),
            Err(e) => err(format!("claim refused: {e}")),
        }
    }

    // ------------------------------------------------------------------ answer and clear

    pub(super) fn verb_answer(&self, args: &Value, peer: Peer) -> Response {
        if let Err(why) = self.check_chat_caller("answer", peer) {
            return err(why);
        }
        let (Some(id), Some(rev)) = (
            text(args, "request"),
            args.get("rev").and_then(Value::as_u64),
        ) else {
            return err("answer refused: it needs a request ID, --rev and --text or --option");
        };
        let Ok(rev) = u32::try_from(rev) else {
            return err("answer refused: --rev is too large");
        };
        // An option stands in place of the text and the stage: it carries no parameters of its own.
        let option = text(args, "option");
        let act = match (text(args, "text"), option) {
            (Some(_), Some(_)) => return err(format!("answer refused: {OPTION_WITH_PARAMETERS}")),
            (None, Some(_)) if text(args, "to").is_some() => {
                return err(format!("answer refused: {OPTION_WITH_PARAMETERS}"));
            }
            (Some(body), None) => AnswerAct::Text {
                text: body,
                to_stage: text(args, "to"),
            },
            (None, Some(option)) => AnswerAct::Option(option),
            (None, None) => {
                return err("answer refused: it needs a request ID, --rev and --text or --option");
            }
        };
        let request = match self.store.request(id) {
            Ok(Some(r)) => r,
            Ok(None) => return err(format!("answer refused: request {id} is unknown")),
            Err(e) => return err(e.to_string()),
        };
        let handle = match self.find(Some(&request.run_id)) {
            Ok(h) => h,
            Err(why) => return err(format!("answer refused: {why}")),
        };
        let _one_at_a_time = lock(&self.claim_lock);
        let generation = match self.claim_generation(args) {
            Ok(g) => g,
            Err(why) => return err(format!("answer refused: {why}")),
        };
        match handle.driver.answer_act(id, rev, generation, &act) {
            Ok(answered) => Response::ok(json!({
                "schema_version": SCHEMA_VERSION,
                "request": id,
                "revision": rev,
                "run": request.run_id,
                "unit": request.unit_id,
                "generation": generation,
                // The option the answer took, or null for a typed text.
                "option": option,
                "to_stage": self.stored_to_stage(id),
                // A failed answer hook parks the unit again: the answer is recorded and the
                // unit does not resume.
                "resumed": request.unit_id.is_some() && answered.hook_failed.is_none(),
                "hook": match (answered.hook_ran, &answered.hook_failed) {
                    (false, _) => "none",
                    (true, None) => "passed",
                    (true, Some(_)) => "failed",
                },
                "hook_failure": answered.hook_failed,
            })),
            Err(why) => err(format!("answer refused: {why}")),
        }
    }

    pub(super) fn verb_clear(&self, args: &Value, peer: Peer) -> Response {
        if let Err(why) = self.check_chat_caller("clear", peer) {
            return err(why);
        }
        let (Some(run), Some(unit)) = (text(args, "run"), text(args, "unit")) else {
            return err("clear refused: it needs a run and an item");
        };
        let handle = match self.find(Some(run)) {
            Ok(h) => h,
            Err(why) => return err(format!("clear refused: {why}")),
        };
        let _one_at_a_time = lock(&self.claim_lock);
        let generation = match self.claim_generation(args) {
            Ok(g) => g,
            Err(why) => return err(format!("clear refused: {why}")),
        };
        let view = match handle.engine.view() {
            Ok(v) => v,
            Err(e) => return err(format!("clear refused: {e}")),
        };
        let Some(request) = view.open_request_of(unit) else {
            return err(format!(
                "clear refused: unit {unit} of run {run} has no open request"
            ));
        };
        let to_stage = text(args, "to");
        let option = text(args, "option");
        let cleared = match option {
            Some(option) => {
                if to_stage.is_some() {
                    return err(format!("clear refused: {OPTION_WITH_PARAMETERS}"));
                }
                // An option belongs to one revision of the request: `clear` named none until now.
                let Some(rev) = args.get("rev").and_then(Value::as_u64) else {
                    return err(
                        "clear refused: --option needs --rev, the revision you read with `show`",
                    );
                };
                let Ok(rev) = u32::try_from(rev) else {
                    return err("clear refused: --rev is too large");
                };
                handle
                    .driver
                    .clear_option(unit, option, rev, generation, &request.id)
            }
            None => handle
                .driver
                .clear_unit(unit, to_stage, generation, &request.id),
        };
        match cleared {
            Ok(_) => {
                let resumed_at = self
                    .store
                    .request(&request.id)
                    .ok()
                    .flatten()
                    .and_then(|r| r.answer)
                    .and_then(|a| serde_json::from_str::<Value>(&a).ok())
                    .and_then(|a| a.get("to_stage").cloned())
                    .unwrap_or(Value::Null);
                Response::ok(json!({
                    "schema_version": SCHEMA_VERSION,
                    "run": run,
                    "unit": unit,
                    "request": request.id,
                    "revision": request.revision,
                    "generation": generation,
                    "option": option,
                    "to_stage": resumed_at,
                }))
            }
            Err(why) => err(format!("clear refused: {why}")),
        }
    }

    /// `ack`: the claim holder acks a `merge_ack` request, and the spine PR merges with the acked
    /// head SHA pinned (ADR-0005). It takes the claim as `answer` does: the same token, the same
    /// caller check and the same refusals. The engine reads the PR again before it merges.
    pub(super) fn verb_ack(&self, args: &Value, peer: Peer) -> Response {
        if let Err(why) = self.check_chat_caller("ack", peer) {
            return err(why);
        }
        let (Some(id), Some(rev)) = (
            text(args, "request"),
            args.get("rev").and_then(Value::as_u64),
        ) else {
            return err("ack refused: it needs a request ID and --rev");
        };
        let Ok(rev) = u32::try_from(rev) else {
            return err("ack refused: --rev is too large");
        };
        let request = match self.store.request(id) {
            Ok(Some(r)) => r,
            Ok(None) => return err(format!("ack refused: request {id} is unknown")),
            Err(e) => return err(e.to_string()),
        };
        let handle = match self.find(Some(&request.run_id)) {
            Ok(h) => h,
            Err(why) => return err(format!("ack refused: {why}")),
        };
        let _one_at_a_time = lock(&self.claim_lock);
        let generation = match self.claim_generation(args) {
            Ok(g) => g,
            Err(why) => return err(format!("ack refused: {why}")),
        };
        let option = text(args, "option");
        match handle.driver.ack_option(id, rev, generation, option) {
            Ok(acked) => {
                let (pr, base) = match self.store.request(id) {
                    Ok(Some(r)) => {
                        let body = serde_json::from_str::<Value>(&r.body).unwrap_or(Value::Null);
                        (body["pr"].clone(), body["base"].clone())
                    }
                    _ => (Value::Null, Value::Null),
                };
                Response::ok(json!({
                    "schema_version": SCHEMA_VERSION,
                    "request": id,
                    "revision": rev,
                    "run": request.run_id,
                    "unit": acked.unit,
                    "generation": generation,
                    "verb": "ack",
                    "option": option,
                    "pr": pr,
                    "base": base,
                    "head_sha": acked.head_sha,
                    "merged": acked.landed,
                    "outcome": acked.outcome,
                    "after_merge_failure": acked.after_merge_failure,
                }))
            }
            Err(why) => err(format!("ack refused: {why}")),
        }
    }

    /// The stage an answered request's stored answer names, or null.
    fn stored_to_stage(&self, id: &str) -> Value {
        self.store
            .request(id)
            .ok()
            .flatten()
            .and_then(|r| r.answer)
            .and_then(|a| serde_json::from_str::<Value>(&a).ok())
            .and_then(|a| a.get("to_stage").cloned())
            .unwrap_or(Value::Null)
    }

    // ------------------------------------------------------------------ requests and show

    /// What a request holds back: the unit, and each later unit the merge order holds back. `view`
    /// is the run's view, or `None` when it could not be read.
    fn blocks(
        &self,
        handle: &RunHandle,
        view: Option<&RunView>,
        request: &RequestRow,
    ) -> Vec<String> {
        let Some(unit) = &request.unit_id else {
            return Vec::new();
        };
        if request.status != RequestStatus::Open {
            return Vec::new();
        }
        match view {
            Some(view) => blocked_by(view, handle.engine.workflow(), unit),
            None => vec![unit.clone()],
        }
    }

    /// The request's line class, `below` or `above`, as the run's engine computes it now (ADR-0006,
    /// amended). The engine reads the track's merge from the run's own pinned copy of the workflow,
    /// and the controller gives it the run's forge repo and default branch. A run whose view could
    /// not be read gives `above`: the class fails closed.
    fn line_of_request(
        &self,
        handle: &RunHandle,
        view: Option<&RunView>,
        request: &RequestRow,
    ) -> &'static str {
        let Some(view) = view else {
            return Line::Above.as_str();
        };
        let forge = (&handle.info.forge_repo[..], &handle.info.default_branch[..]);
        handle
            .engine
            .request_line(view, request, Some(forge))
            .as_str()
    }

    /// The row of `requests` and of the stream: the fields of the CLI's JSON, the verbs that answer the
    /// request, and for a `merge_ack` its PR, base and head SHA.
    pub(super) fn request_summary_of(&self, handle: &RunHandle, r: &RequestRow) -> RequestSummary {
        let view = handle.engine.view().ok();
        self.summary_in(handle, view.as_ref(), r)
    }

    /// [`Controller::request_summary_of`] over a view that the caller already read.
    fn summary_in(
        &self,
        handle: &RunHandle,
        view: Option<&RunView>,
        r: &RequestRow,
    ) -> RequestSummary {
        let body = |key: &str| -> Option<String> {
            (r.kind == RequestKind::MergeAck)
                .then(|| serde_json::from_str::<Value>(&r.body).ok())
                .flatten()
                .and_then(|b| b.get(key).and_then(Value::as_str).map(str::to_string))
        };
        let decision = decision_of(&r.body);
        // A settled request reads the class that its settle recorded, and says who settled it. Every
        // other request reads the class as the engine computes it now.
        let stored = r
            .answer
            .as_deref()
            .filter(|_| r.status == RequestStatus::Answered);
        let mut settled = stored.and_then(super::settle::settled_of);
        // What the act's effect did, from the stored `settle-result`: left out for an act with no
        // effect and while the effect has no result (`r2.s3.w5`, call 8).
        if let (Some(s), Some(view)) = (settled.as_mut(), view) {
            s.result = pf_engine::claim::stored_result(view, &r.id, r.revision)
                .map(|o| o.as_str().to_string());
        }
        let line = stored
            .and_then(super::settle::recorded_line)
            .unwrap_or_else(|| self.line_of_request(handle, view, r).to_string());
        // The time the Orchestrator's woken turn ended for this request (`r2.s3.w4`): one point
        // lookup, and only for an open request below the line. A failed read leaves it out.
        let woken_at = (r.status == RequestStatus::Open && line == "below")
            .then(|| self.woken_at(&r.id).ok().flatten())
            .flatten();
        RequestSummary {
            id: r.id.clone(),
            revision: r.revision,
            kind: r.kind.as_str().to_string(),
            status: r.status.as_str().to_string(),
            run: r.run_id.clone(),
            unit: r.unit_id.clone(),
            stage: r.stage.clone(),
            blocks: self.blocks(handle, view, r),
            opened_at: r.opened_at.clone(),
            answered_at: r.answered_at.clone(),
            reason: r.reason.clone(),
            verbs: verbs_of(r).into_iter().map(str::to_string).collect(),
            pr: body("pr"),
            base: body("base"),
            head_sha: body("head_sha"),
            cause: decision.as_ref().map(|d| d.cause.clone()),
            summary: decision.map(|d| d.summary),
            line: Some(line),
            settled,
            woken_at,
        }
    }

    /// The claim as a device sees it: no token, the device it belongs to, and whether that device is gone.
    pub(super) fn claim_record(&self, claim: &ClaimRow, devices: &[DeviceRow]) -> ClaimRecord {
        let device = holder_device(&claim.holder).map(str::to_string);
        let revoked = device
            .as_deref()
            .is_some_and(|id| devices.iter().any(|d| d.id == id && d.revoked_at.is_some()));
        ClaimRecord {
            generation: claim.generation,
            holder: claim.holder.clone(),
            device,
            revoked,
            claimed_at: claim.claimed_at.clone(),
        }
    }

    /// The current claim, or `None` when no claim was ever made.
    pub(super) fn current_claim_record(&self) -> Result<Option<ClaimRecord>, String> {
        let claims = self.store.claims().map_err(|e| e.to_string())?;
        let devices = self.store.devices().map_err(|e| e.to_string())?;
        Ok(claims
            .iter()
            .filter(|c| c.fenced_at.is_none())
            .max_by_key(|c| c.generation)
            .map(|c| self.claim_record(c, &devices)))
    }

    /// Every request of every run (or of the one named), as summaries, newest last.
    pub(super) fn request_summaries(
        &self,
        run: Option<&str>,
        all: bool,
    ) -> Result<Vec<RequestSummary>, String> {
        let handles = match run {
            Some(id) => vec![self.find(Some(id))?],
            None => self.handles(),
        };
        let mut found: Vec<(u64, RequestSummary)> = Vec::new();
        for handle in &handles {
            let rows = self
                .store
                .requests(&handle.info.run_id)
                .map_err(|e| e.to_string())?;
            // One read of the run's view serves every request of the run.
            let view = handle.engine.view().ok();
            for r in rows
                .iter()
                .filter(|r| all || r.status == RequestStatus::Open)
            {
                found.push((
                    request_number(&r.id),
                    self.summary_in(handle, view.as_ref(), r),
                ));
            }
        }
        // Newest last.
        found.sort_by_key(|(n, _)| *n);
        Ok(found.into_iter().map(|(_, v)| v).collect())
    }

    pub(super) fn verb_requests(&self, args: &Value) -> Response {
        let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
        let requests = match self.request_summaries(text(args, "run"), all) {
            Ok(r) => r,
            Err(why) => return err(why),
        };
        let claim = match self.current_claim_record() {
            Ok(c) => c,
            Err(why) => return err(why),
        };
        // The live clear grants, so a reader knows which projects the Orchestrator may settle for.
        let grants = match self.live_grant_records() {
            Ok(g) => g,
            Err(why) => return err(why),
        };
        let list = RequestList {
            schema_version: SCHEMA_VERSION,
            open: requests.iter().filter(|r| r.status == "open").count() as u64,
            requests,
            claim,
            grants,
        };
        Response::ok(serde_json::to_value(list).unwrap_or(Value::Null))
    }

    pub(super) fn verb_show(&self, args: &Value) -> Response {
        let Some(id) = text(args, "id") else {
            return err("show needs a request ID");
        };
        let request = match self.store.request(id) {
            Ok(Some(r)) => r,
            Ok(None) => return err(format!("request {id} is unknown")),
            Err(e) => return err(e.to_string()),
        };
        let handle = match self.find(Some(&request.run_id)) {
            Ok(h) => h,
            Err(why) => return err(why),
        };
        let parse = |t: &str| serde_json::from_str::<Value>(t).unwrap_or(Value::Null);
        let detail = RequestDetail {
            schema_version: SCHEMA_VERSION,
            summary: self.request_summary_of(&handle, &request),
            body: parse(&request.body),
            answer: request.answer.as_deref().map_or(Value::Null, parse),
            answer_generation: request.answer_generation,
            decision: decision_of(&request.body),
        };
        Response::ok(serde_json::to_value(detail).unwrap_or(Value::Null))
    }
}

/// The decision block of a request's body. `None` when the body holds none (a park stored before
/// the cause existed), when the block is of a version this binary does not read, and when it does
/// not decode: a reader then sees the request as it saw one with no block, and no error.
pub(super) fn decision_of(body: &str) -> Option<Decision> {
    let value: Value = serde_json::from_str(body).ok()?;
    let block = value.get(pf_engine::claim::KEY_DECISION)?;
    if block.get("v").and_then(Value::as_u64) != Some(pf_engine::claim::DECISION_VERSION) {
        return None;
    }
    serde_json::from_value(block.clone()).ok()
}

/// The verbs that answer a request: a unit's request takes `answer` and `clear`; a `merge_ack`
/// request takes `ack` and no other verb; a run-level request takes `answer`; a closed one takes none.
pub(super) fn verbs_of(request: &RequestRow) -> Vec<&'static str> {
    match (request.status, &request.unit_id) {
        (RequestStatus::Open, _) if request.kind == RequestKind::MergeAck => vec!["ack"],
        (RequestStatus::Open, Some(_)) => vec!["answer", "clear"],
        (RequestStatus::Open, None) => vec!["answer"],
        _ => Vec::new(),
    }
}

/// The refusal of an act that names an option and carries parameters of its own. The engine's
/// words, so the CLI, the socket and the engine say one thing.
const OPTION_WITH_PARAMETERS: &str = "an act with an option carries no parameters of its own";

/// The number in `R-<n>`, for sorting. An ID that does not read sorts first.
fn request_number(id: &str) -> u64 {
    id.strip_prefix("R-")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}
