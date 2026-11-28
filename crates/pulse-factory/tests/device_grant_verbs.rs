//! AC-1 of `r2.s3.w5`: a paired device gives and ends a project's clear grant with a confirm code. The
//! code binds the device, the project, the verb and the generation the act will touch (read at issue),
//! and it takes no claim. The device's act runs the CLI's own plan and command kinds, so the ledger
//! lines and the rows are the CLI's with the device named, a revoke commits with the controller's
//! commands stopped, and a clear that a device gives wakes a request that waited below the line.
//!
//! The controller runs in the test process on the wake rig (the fake adapter, a recording chat); the
//! device verbs are called through `ApiBridge::call`, as the router calls them. Nothing here starts
//! `claude`, spends a token or reaches beyond `127.0.0.1`.

mod common;
#[path = "common/settle_rig.rs"]
mod settle_rig;
#[path = "common/wake_rig.rs"]
mod wake_rig;

use std::sync::Arc;
use std::time::Duration;

use common::chat::*;
use common::ctl::RebindScript;
use common::{code, stderr};
use pf_api::ApiHost;
use pf_api::code::PairingCode;
use pf_api::host::StreamEvent;
use pf_api::types::DeviceRecord;
use pf_engine::port::store::{AdmissionOutcome, CONTROLLER_SCOPE, ClaimRow, ClearGrantRow, Store};
use pf_ipc::{Handler, Peer, Request, Response};
use pulse_factory::controller::api::ApiBridge;
use serde_json::{Value, json};
use settle_rig::{SRig, WHY, done};
use wake_rig::*;

const TTL: Duration = Duration::from_secs(120);

fn me() -> Peer {
    Peer {
        pid: Some(std::process::id()),
    }
}

/// A world with the API seam on, a bridge and a paired device `MacBook` (`D-1`).
struct G {
    w: W,
    bridge: Arc<ApiBridge>,
    d1: DeviceRecord,
    n: std::cell::Cell<u32>,
}

fn pair(w: &W, bridge: &ApiBridge, name: &str) -> DeviceRecord {
    pair_on(&w.live, bridge, name)
}

fn pair_on(live: &common::ctl::Live, bridge: &ApiBridge, name: &str) -> DeviceRecord {
    let reply = live
        .controller
        .handle_from(Request::new("device_pair", json!({})), me());
    assert!(reply.ok, "{:?}", reply.error);
    let code = PairingCode::decode(reply.result["code"].as_str().unwrap()).unwrap();
    bridge
        .redeem(&code.secret_hex(), name, "127.0.0.1".parse().unwrap())
        .unwrap_or_else(|e| panic!("pairing: {e:?}"))
        .device
}

fn g_with(units: &[&str], start: Start) -> G {
    let w = world_with(units, start, |cfg| {
        cfg.api_listen = Some("127.0.0.1:0".to_string());
        cfg.confirm_ttl = TTL;
    });
    let bridge = Arc::new(ApiBridge::new(w.live.controller.clone()));
    let d1 = pair(&w, &bridge, "MacBook");
    G {
        w,
        bridge,
        d1,
        n: std::cell::Cell::new(0),
    }
}

fn g(units: &[&str], start: Start) -> G {
    g_with(units, start)
}

fn refusal(r: &Response) -> Option<&str> {
    r.result.get("refusal").and_then(Value::as_str)
}

impl G {
    fn cmd(&self) -> String {
        self.n.set(self.n.get() + 1);
        format!("cmd-{}", self.n.get())
    }

    fn call(&self, d: &DeviceRecord, verb: &str, args: Value) -> Response {
        self.bridge.call(d, verb, args)
    }

    fn store(&self) -> &dyn Store {
        self.w.live.controller.store().as_ref()
    }

    fn subject(project: &str, verb: &str) -> Value {
        json!({ "kind": "grant", "project_id": project, "verb": verb })
    }

    /// Ask for a grant code as `d`, with a command ID of the test's own.
    fn issue_as(&self, d: &DeviceRecord, project: &str, verb: &str, cmd: &str) -> Response {
        self.call(
            d,
            "confirm_code",
            json!({ "subject": G::subject(project, verb), "command_id": cmd }),
        )
    }

    fn issue(&self, project: &str, verb: &str) -> Response {
        let cmd = self.cmd();
        self.issue_as(&self.d1.clone(), project, verb, &cmd)
    }

    /// A fresh code for the grant verb, with its issue asserted.
    fn code_for(&self, project: &str, verb: &str) -> String {
        let r = self.issue(project, verb);
        assert!(r.ok, "confirm_code refused: {:?} {}", r.error, r.result);
        r.result["code"].as_str().unwrap().to_string()
    }

    fn spend_as(
        &self,
        d: &DeviceRecord,
        verb: &str,
        project: &str,
        code: &str,
        cmd: &str,
    ) -> Response {
        self.call(
            d,
            verb,
            json!({ "project_id": project, "code": code, "command_id": cmd }),
        )
    }

    fn spend(&self, verb: &str, project: &str, code: &str) -> Response {
        let cmd = self.cmd();
        self.spend_as(&self.d1.clone(), verb, project, code, &cmd)
    }

    fn rows(&self) -> Vec<ClearGrantRow> {
        self.store().clear_grants().unwrap()
    }

    fn claims(&self) -> Vec<ClaimRow> {
        self.store().claims().unwrap()
    }

    fn ledger(&self) -> Vec<String> {
        controller_ledger(&self.w.live)
    }

    fn admission(&self, cmd: &str) -> Option<pf_engine::port::store::AdmissionRow> {
        self.store().admission(CONTROLLER_SCOPE, cmd).unwrap()
    }

    /// Add a second and a third project from the CLI; returns the IDs of the new ones.
    fn add_project(&self, name: &str) -> String {
        let dir = self.w.live.sb.root.path().join("work").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let out = self
            .w
            .live
            .cli(&["project", "add", &dir.display().to_string(), "--json"]);
        assert_eq!(code(&out), 0, "{}", stderr(&out));
        let v: Value = serde_json::from_str(&common::stdout(&out)).unwrap();
        v["project"]["id"].as_str().unwrap().to_string()
    }
}

#[test]
fn the_issue_binds_the_project_the_verb_and_the_generation_and_takes_no_claim() {
    let g = g(&["u1"], Start::NoGrant);
    let claims = g.claims();
    let r = g.issue_as(&g.d1.clone(), "P-1", "grant_clear", "i1");
    assert!(r.ok, "{:?} {}", r.error, r.result);
    let code = r.result["code"].as_str().unwrap();
    assert!(code.starts_with("pfc1-"), "{code}");
    assert_eq!(
        r.result["grant"],
        json!({"project_id": "P-1", "project_name": "alpha", "verb": "grant_clear", "generation": 1}),
        "{}",
        r.result
    );
    // A grant code binds no claim and shows none.
    assert!(r.result["generation"].is_null(), "{}", r.result);
    assert!(r.result["holder"].is_null(), "{}", r.result);
    assert_eq!(r.result["subject"]["request"], "P-1");
    assert_eq!(r.result["subject"]["kind"], "grant_clear");
    assert_eq!(r.result["subject"]["revision"], 0);
    assert_eq!(g.claims(), claims, "the issue moved a claim");
    // One admission under `@controller` and one ledger line.
    let a = g.admission("i1").expect("the issue is an admission");
    assert_eq!(a.kind, "confirm_code");
    assert_eq!(a.outcome, AdmissionOutcome::Admitted);
    assert!(
        g.ledger()
            .iter()
            .any(|l| l
                .contains("confirm_code D-1 project=P-1 verb=grant_clear generation=1 command=i1")),
        "{:#?}",
        g.ledger()
    );
    // A replay answers the first record with no code.
    let again = g.issue_as(&g.d1.clone(), "P-1", "grant_clear", "i1");
    assert!(again.ok, "{:?}", again.error);
    assert_eq!(again.result["replayed"], true);
    assert!(again.result["code"].is_null(), "{}", again.result);
    assert_eq!(again.result["grant"], r.result["grant"]);
    assert_eq!(
        g.ledger()
            .iter()
            .filter(|l| l.contains("command=i1"))
            .count(),
        1
    );
}

#[test]
fn a_subject_that_has_moved_is_refused_at_issue_with_no_admission() {
    let g = g(&["u1"], Start::NoGrant);
    // A project that holds the grant.
    g.w.grant();
    let held = g.issue_as(&g.d1.clone(), "P-1", "grant_clear", "m1");
    assert!(!held.ok);
    assert_eq!(refusal(&held), Some("subject_moved"), "{}", held.result);
    assert!(
        held.error
            .as_deref()
            .unwrap()
            .contains("project P-1 already holds the clear grant (generation 1)"),
        "{:?}",
        held.error
    );
    assert!(g.admission("m1").is_none());
    // A removed project, an unknown one, and a project with no open row.
    let p2 = g.add_project("beta");
    let out = g.w.live.cli(&["project", "remove", &p2]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let removed = g.issue_as(&g.d1.clone(), &p2, "grant_clear", "m2");
    assert_eq!(
        refusal(&removed),
        Some("subject_moved"),
        "{}",
        removed.result
    );
    assert!(
        removed
            .error
            .as_deref()
            .unwrap()
            .contains(&format!("project {p2} is removed")),
        "{:?}",
        removed.error
    );
    let unknown = g.issue_as(&g.d1.clone(), "P-99", "grant_clear", "m3");
    assert_eq!(refusal(&unknown), Some("subject_moved"));
    let p3 = g.add_project("gamma");
    let none = g.issue_as(&g.d1.clone(), &p3, "grant_revoke", "m4");
    assert_eq!(refusal(&none), Some("subject_moved"), "{}", none.result);
    assert!(
        none.error
            .as_deref()
            .unwrap()
            .contains(&format!("project {p3} holds no clear grant")),
        "{:?}",
        none.error
    );
    for c in ["m2", "m3", "m4"] {
        assert!(g.admission(c).is_none(), "{c} left an admission");
    }
}

#[test]
fn a_clear_and_a_revoke_run_the_clis_plan_with_the_device_named() {
    let g = g(&["u1"], Start::NoGrant);
    let claims = g.claims();
    let code = g.code_for("P-1", "grant_clear");
    let r = g.spend_as(&g.d1.clone(), "grant_clear", "P-1", &code, "s1");
    assert!(r.ok, "{:?} {}", r.error, r.result);
    assert_eq!(r.result["replayed"], false);
    assert_eq!(r.result["grant"]["live"], true, "{}", r.result);
    assert_eq!(r.result["grant"]["generation"], 1);
    assert_eq!(r.result["grant"]["granted_by"], "device D-1 (MacBook)");
    let rows = g.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].granted_by, "device D-1 (MacBook)");
    assert_eq!(rows[0].generation, 1);
    assert_eq!(g.claims(), claims, "a grant moved a claim");
    let a = g.admission("s1").unwrap();
    assert_eq!(a.kind, "grant_clear");
    assert_eq!(a.outcome, AdmissionOutcome::Admitted);
    let lines = g.ledger();
    assert!(
        lines.iter().any(
            |l| l.contains("grant_clear P-1 agent=orchestrator generation=1 by=D-1 command=s1")
        ),
        "{lines:#?}"
    );
    // A replay returns the first record and writes no line.
    let before = g.ledger().len();
    let again = g.spend_as(&g.d1.clone(), "grant_clear", "P-1", &code, "s1");
    assert!(again.ok, "{:?}", again.error);
    assert_eq!(again.result["replayed"], true);
    assert_eq!(g.ledger().len(), before);
    assert_eq!(g.rows().len(), 1);

    let code = g.code_for("P-1", "grant_revoke");
    let r = g.spend_as(&g.d1.clone(), "grant_revoke", "P-1", &code, "s2");
    assert!(r.ok, "{:?} {}", r.error, r.result);
    assert_eq!(r.result["grant"]["live"], false);
    let rows = g.rows();
    assert_eq!(rows[0].revoked_by.as_deref(), Some("device D-1 (MacBook)"));
    assert_eq!(g.admission("s2").unwrap().kind, "grant_revoke");
    assert!(
        g.ledger()
            .iter()
            .any(|l| l.contains("grant_revoke P-1 generation=1 by=D-1 command=s2")),
        "{:#?}",
        g.ledger()
    );
    assert_eq!(g.claims(), claims, "a revoke moved a claim");
    let again = g.spend_as(&g.d1.clone(), "grant_revoke", "P-1", &code, "s2");
    assert_eq!(again.result["replayed"], true);
    assert_eq!(g.rows().len(), 1);
}

#[test]
fn a_code_acts_only_on_the_project_the_verb_and_the_generation_it_bound() {
    let g = g(&["u1"], Start::NoGrant);
    let p2 = g.add_project("beta");
    let (req, rev) = g.w.request("u1");

    // Another project, another verb.
    let c = g.code_for("P-1", "grant_clear");
    let r = g.spend("grant_clear", &p2, &c);
    assert_eq!(
        refusal(&r),
        Some("code_subject"),
        "{:?} {}",
        r.error,
        r.result
    );
    let c = g.code_for("P-1", "grant_clear");
    let r = g.spend("grant_revoke", "P-1", &c);
    assert_eq!(refusal(&r), Some("code_subject"), "{:?}", r.error);
    // A request code on a grant verb.
    let issued = g.call(
        &g.d1.clone(),
        "confirm_code",
        json!({ "subject": {"kind": "request", "request": req, "revision": rev, "verb": "clear"},
                "command_id": g.cmd() }),
    );
    assert!(issued.ok, "{:?} {}", issued.error, issued.result);
    let c = issued.result["code"].as_str().unwrap().to_string();
    let r = g.spend("grant_clear", "P-1", &c);
    assert_eq!(refusal(&r), Some("code_subject"), "{:?}", r.error);
    // A grant code on every other device verb of a code.
    for (verb, args) in [
        ("answer", json!({"request": req, "rev": rev, "text": "x"})),
        ("clear", json!({"request": req, "rev": rev})),
        ("ack", json!({"request": req, "rev": rev})),
        (
            "arm",
            json!({"proposal": "X-1", "plan_sha256": "0".repeat(64)}),
        ),
    ] {
        let c = g.code_for("P-1", "grant_clear");
        let mut args = args;
        args["code"] = json!(c);
        args["command_id"] = json!(g.cmd());
        let r = g.call(&g.d1.clone(), verb, args);
        assert_eq!(refusal(&r), Some("code_subject"), "{verb}: {:?}", r.error);
    }
    assert!(g.rows().is_empty(), "a refused spend wrote a row");

    // An arm code on a grant verb: the table says another subject. The code is made in the table
    // as `arm`'s issue makes it.
    let arm = format!("pfc1-{}", "a".repeat(32));
    let first = serde_json::from_value(json!({
        "schema_version": 1, "replayed": true, "code": null, "expires_at": null, "device": "D-1",
        "generation": null, "holder": null,
        "subject": {"request": "X-1", "revision": 0, "kind": "start", "run": "", "unit": null,
                    "reason": ""}
    }))
    .unwrap();
    g.w.live.controller.confirm_codes().issue(
        "D-1",
        pf_engine::claim::sha256_hex(arm.as_bytes()),
        pulse_factory::controller::confirm::Subject::Arm {
            proposal: "X-1".to_string(),
            plan_sha256: "0".repeat(64),
        },
        None,
        TTL,
        Duration::from_secs(600),
        ("arm-1".to_string(), first),
    );
    let r = g.spend("grant_clear", "P-1", &arm);
    assert_eq!(refusal(&r), Some("code_subject"), "{:?}", r.error);

    // Expired, used and another device's.
    let c = g.code_for("P-1", "grant_clear");
    g.w.live
        .controller
        .advance_confirm_clock(TTL + Duration::from_secs(1));
    let r = g.spend("grant_clear", "P-1", &c);
    assert_eq!(refusal(&r), Some("code_expired"));
    let c = g.code_for("P-1", "grant_clear");
    let r = g.spend("grant_clear", "P-1", &c);
    assert!(r.ok, "{:?}", r.error);
    let r = g.spend("grant_clear", "P-1", &c);
    assert_eq!(refusal(&r), Some("code_used"), "{:?}", r.error);
    let d2 = pair(&g.w, &g.bridge, "iPad");
    let c = g.code_for("P-1", "grant_revoke");
    let r = g.spend_as(&d2, "grant_revoke", "P-1", &c, "x-1");
    assert_eq!(refusal(&r), Some("code_foreign"), "{:?}", r.error);
    // The foreign spend used the code up, and the grant is where the one good spend left it.
    let r = g.spend("grant_revoke", "P-1", &c);
    assert!(!r.ok);
    assert_eq!(g.rows().len(), 1);
    assert!(g.rows()[0].revoked_at.is_none(), "{:?}", g.rows());

    // A call with no code is no call.
    let r = g.call(
        &g.d1.clone(),
        "grant_revoke",
        json!({"project_id": "P-1", "command_id": g.cmd()}),
    );
    assert!(!r.ok);
    assert!(g.rows()[0].revoked_at.is_none());
    // No refusal, an answer or a ledger line carries a code.
    for line in g.ledger() {
        assert!(!line.contains("pfc1-"), "{line}");
    }
}

#[test]
fn a_grant_that_moved_between_the_issue_and_the_spend_is_refused_and_writes_no_row() {
    let g = g(&["u1"], Start::NoGrant);
    // The device asks for a clear code; the CLI gives the grant first.
    let c = g.code_for("P-1", "grant_clear");
    g.w.grant();
    let r = g.spend("grant_clear", "P-1", &c);
    assert_eq!(refusal(&r), Some("subject_moved"), "{:?}", r.error);
    assert_eq!(g.rows().len(), 1, "{:?}", g.rows());
    assert_eq!(g.rows()[0].granted_by, "cli");
    // The device asks for a revoke code bound to generation 1; the CLI revokes and gives again.
    let c = g.code_for("P-1", "grant_revoke");
    g.w.revoke();
    g.w.grant();
    let r = g.spend("grant_revoke", "P-1", &c);
    assert_eq!(refusal(&r), Some("subject_moved"), "{:?}", r.error);
    let text = r.error.unwrap();
    assert!(
        text.contains("moved since the code was issued: it is at generation 2, and the code was issued for generation 1"),
        "{text}"
    );
    let rows = g.rows();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].revoked_at.is_some());
    assert!(rows[1].revoked_at.is_none(), "generation 2 stays live");
}

#[test]
fn a_revoked_device_is_refused_at_issue_and_at_the_spend_and_its_codes_are_void() {
    let g = g(&["u1"], Start::NoGrant);
    let d2 = pair(&g.w, &g.bridge, "iPad");
    let held = g.code_for("P-1", "grant_clear");
    let out = g.w.live.cli(&["device", "revoke", "D-1"]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));
    let r = g.issue("P-1", "grant_clear");
    assert_eq!(refusal(&r), Some("device_revoked"), "{:?}", r.error);
    let r = g.spend("grant_clear", "P-1", &held);
    assert_eq!(refusal(&r), Some("device_revoked"), "{:?}", r.error);
    assert!(g.rows().is_empty());
    // Another device is not touched.
    let c = g.issue_as(&d2, "P-1", "grant_clear", "d2-1");
    assert!(c.ok, "{:?}", c.error);
}

#[test]
fn a_request_that_waited_below_the_line_is_woken_when_a_device_gives_the_grant() {
    let g = g(&["u1"], Start::NoGrant);
    let (id, _) = g.w.request("u1");
    g.w.tick(6);
    assert!(g.w.port.wake_sends().is_empty());
    let c = g.code_for("P-1", "grant_clear");
    let r = g.spend("grant_clear", "P-1", &c);
    assert!(r.ok, "{:?}", r.error);
    // The verb itself sends the wake: no tick in between.
    let sends = g.w.port.wake_sends();
    assert_eq!(
        sends.len(),
        1,
        "the device's grant did not wake the request"
    );
    assert!(sends[0].contains(&format!("request={id} ")), "{}", sends[0]);
    g.w.wait_woken(&id);
}

/// A stream of the device, driven by a runtime on a thread of its own: the test reads it with
/// `try_recv`, so it needs no async runtime of its own.
struct Frames {
    rx: pf_api::StreamFeed,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Frames {
    fn drop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn frames(g: &G) -> Frames {
    frames_on(&g.bridge, &g.d1)
}

fn frames_on(bridge: &ApiBridge, device: &DeviceRecord) -> Frames {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let rx = {
        let _in = rt.enter();
        bridge.open_stream(device, None, 0).expect("a stream")
    };
    let (stop, done) = tokio::sync::oneshot::channel::<()>();
    let thread = std::thread::spawn(move || {
        rt.block_on(async move {
            let _ = done.await;
        });
    });
    Frames {
        rx,
        stop: Some(stop),
        thread: Some(thread),
    }
}

impl Frames {
    /// The request-side frames (`requests`, `request`, `claim`, `grants`) that arrive until the
    /// stream is quiet for `quiet`.
    fn drain(&mut self, quiet: Duration) -> Vec<Value> {
        let mut out = Vec::new();
        let mut last = std::time::Instant::now();
        while last.elapsed() < quiet {
            match self.rx.try_recv() {
                Ok(StreamEvent::Frame(text)) => {
                    last = std::time::Instant::now();
                    let v: Value = serde_json::from_str(&text).unwrap();
                    if ["requests", "request", "claim", "grants"]
                        .contains(&v["type"].as_str().unwrap_or(""))
                    {
                        out.push(v);
                    }
                }
                Ok(StreamEvent::End(_)) => break,
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        out
    }
}

fn of_type<'a>(all: &'a [Value], kind: &str) -> Vec<&'a Value> {
    all.iter().filter(|v| v["type"] == kind).collect()
}

#[test]
fn the_frames_carry_the_live_grants_and_the_wake() {
    let g = g(&["u1"], Start::NoGrant);
    let (id, rev) = g.w.request("u1");
    let mut f = frames(&g);
    let first = f.drain(Duration::from_millis(400));
    let snap = &of_type(&first, "requests")[0];
    assert!(snap.get("grants").is_none(), "no grant is live: {snap}");

    // A device's grant sends one `grants` frame with the live set after it, and wakes the request.
    let c = g.code_for("P-1", "grant_clear");
    assert!(g.spend("grant_clear", "P-1", &c).ok);
    g.w.wait_woken(&id);
    g.w.tick(2);
    let after = f.drain(Duration::from_millis(500));
    let grants = of_type(&after, "grants");
    assert_eq!(grants.len(), 1, "{after:#?}");
    assert_eq!(grants[0]["grants"][0]["project_id"], "P-1");
    assert_eq!(grants[0]["grants"][0]["live"], true);
    // The woken request sends one `request` frame, at the same revision, with `woken_at`.
    let woken: Vec<&Value> = of_type(&after, "request")
        .into_iter()
        .filter(|v| v["request"]["id"] == id.as_str() && v["request"].get("woken_at").is_some())
        .collect();
    assert_eq!(woken.len(), 1, "{after:#?}");
    assert_eq!(woken[0]["request"]["revision"], rev);

    // A tick with nothing changed sends nothing.
    g.w.tick(3);
    let quiet = f.drain(Duration::from_millis(400));
    assert!(quiet.is_empty(), "{quiet:#?}");

    // A device's revoke sends one `grants` frame with none live; the CLI's grant sends one too.
    let c = g.code_for("P-1", "grant_revoke");
    assert!(g.spend("grant_revoke", "P-1", &c).ok);
    let after = f.drain(Duration::from_millis(500));
    let grants = of_type(&after, "grants");
    assert_eq!(grants.len(), 1, "{after:#?}");
    assert_eq!(grants[0]["grants"], json!([]));
    g.w.grant();
    let after = f.drain(Duration::from_millis(500));
    let grants = of_type(&after, "grants");
    assert_eq!(grants.len(), 1, "{after:#?}");
    assert_eq!(grants[0]["grants"][0]["granted_by"], "cli");

    // A stream that connects after a grant gets the grants in its `requests` frame.
    let mut late = frames(&g);
    let first = late.drain(Duration::from_millis(400));
    let snap = &of_type(&first, "requests")[0];
    assert_eq!(snap["grants"][0]["project_id"], "P-1", "{snap}");
}

#[test]
fn a_settled_request_carries_the_result_of_its_effect_and_a_clear_carries_none() {
    // `clear` runs no effect: no result.
    let w = world(&["u1"], Start::GrantThenStall);
    let (id, rev) = w.request("u1");
    done(&w.settle(&id, rev, "clear", None, WHY));
    let row = w.row(&id);
    assert_eq!(row["settled"]["act"], "clear", "{row}");
    assert!(row["settled"].get("result").is_none(), "{row}");

    // `resume` on a host that is gone: the result is `gone`, and the summary says so.
    let rig = SRig::new(&[], Some(10));
    rig.live.queue_item("u1", 1);
    rig.tick();
    rig.tick();
    rig.live
        .handle()
        .engine
        .park_with(
            "u1",
            pf_engine::port::store::RequestKind::SeatLost,
            pf_engine::Cause::HostUnreachable,
            "host unreachable: no answer",
            None,
        )
        .unwrap();
    rig.tick();
    *rig.live.ports.rebinds.script.lock().unwrap() = Some(RebindScript::Lost("gone".to_string()));
    let (id, rev) = rig.request("u1");
    done(&rig.settle(&id, rev, "resume", None, WHY));
    let list = cli_json(&rig.live, &["requests", "--all"]);
    let row = list["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id.as_str())
        .unwrap();
    assert_eq!(row["settled"]["result"], "gone", "{row}");
}

/// The watch key of a request holds the result of its settle (`request_frames.rs`, `state_of`; the
/// report of `r2.s3.w5` declares it as a deviation): the result is stored after the settle commits,
/// with no new revision. A stream that a tick fed between the commit and the result has the settled
/// request already; without the result in the key it would get no frame for the result, and the app
/// would show the settled row with no outcome until its next read.
#[test]
fn a_settled_request_sends_one_more_frame_when_its_result_is_stored() {
    let rig = SRig::with(&[], Some(10), |cfg| {
        cfg.api_listen = Some("127.0.0.1:0".to_string());
        cfg.confirm_ttl = TTL;
    });
    rig.live.queue_item("u1", 1);
    rig.tick();
    rig.tick();
    rig.live
        .handle()
        .engine
        .park_with(
            "u1",
            pf_engine::port::store::RequestKind::SeatLost,
            pf_engine::Cause::HostUnreachable,
            "host unreachable: no answer",
            None,
        )
        .unwrap();
    rig.tick();
    *rig.live.ports.rebinds.script.lock().unwrap() = Some(RebindScript::Lost("gone".to_string()));
    let bridge = Arc::new(ApiBridge::new(rig.live.controller.clone()));
    let device = pair_on(&rig.live, &bridge, "MacBook");
    let (id, rev) = rig.request("u1");
    let mut f = frames_on(&bridge, &device);
    let _ = f.drain(Duration::from_millis(400));

    // Hold the settle between its commit and its result, and let a tick send what it sees.
    let (entered_tx, entered) = std::sync::mpsc::channel();
    let (release, release_rx) = std::sync::mpsc::channel::<()>();
    let release_rx = std::sync::Mutex::new(release_rx);
    rig.live
        .controller
        .settle_faults()
        .set_after_commit(Some(Arc::new(move || {
            let _ = entered_tx.send(());
            let _ = release_rx.lock().unwrap().recv();
        })));
    let args = settle_rig::settle_args(&id, rev, "resume", None, WHY);
    let (child, go) = rig.spawn_caller(true, &[], "settle", &args, "helper_calls_the_controller");
    std::fs::write(&go, "").unwrap();
    entered
        .recv_timeout(Duration::from_secs(20))
        .expect("the verb reached the pause");
    rig.tick();
    let gap = f.drain(Duration::from_millis(500));
    let settled_of = |frames: &[Value]| -> Vec<Value> {
        of_type(frames, "request")
            .into_iter()
            .filter(|v| v["request"]["id"] == id.as_str() && v["request"].get("settled").is_some())
            .map(|v| v["request"]["settled"].clone())
            .collect()
    };
    let before = settled_of(&gap);
    assert_eq!(
        before.len(),
        1,
        "the tick sends the settled request once: {gap:#?}"
    );
    assert!(before[0].get("result").is_none(), "{gap:#?}");

    // The effect runs and its result is stored: one more frame, with the result.
    release.send(()).unwrap();
    done(&rig.finish_caller(child));
    let after = f.drain(Duration::from_millis(500));
    let stored = settled_of(&after);
    assert_eq!(
        stored.len(),
        1,
        "one frame for the stored result: {after:#?}"
    );
    assert_eq!(stored[0]["result"], "gone", "{after:#?}");

    // Nothing more is sent for it.
    rig.tick();
    let quiet = f.drain(Duration::from_millis(400));
    assert!(quiet.is_empty(), "{quiet:#?}");
}

#[test]
fn status_carries_the_controllers_os() {
    let g = g(&["u1"], Start::NoGrant);
    assert_eq!(g.bridge.status().os.as_deref(), Some("linux"));
    let m = {
        let w = world_with(&["u1"], Start::NoGrant, |cfg| cfg.os = "macos".to_string());
        ApiBridge::new(w.live.controller.clone()).status().os
    };
    assert_eq!(m.as_deref(), Some("macos"));
}

#[test]
fn a_device_ends_the_grant_with_the_commands_stopped_and_cannot_give_it() {
    let g = g(&["u1"], Start::NoGrant);
    let p2 = g.add_project("beta");
    let p3 = g.add_project("gamma");
    // P-1's grant is given by the device; P-3's by the CLI, for the CLI's revoke below.
    let c = g.code_for("P-1", "grant_clear");
    assert!(g.spend("grant_clear", "P-1", &c).ok);
    let out = g.w.live.cli(&["grant", "clear", "--project", &p3]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    // Stop the controller's commands: a directory is in the ledger file's place and a command that
    // commits cannot append its line.
    let ledger = g.w.live.sb.state.join("controller.ledger");
    std::fs::remove_file(&ledger).unwrap();
    std::fs::create_dir(&ledger).unwrap();
    let dir = g.w.live.sb.root.path().join("work/stop");
    std::fs::create_dir_all(&dir).unwrap();
    let out =
        g.w.live
            .cli(&["project", "add", &dir.display().to_string()]);
    assert_eq!(code(&out), 1, "{}", common::stdout(&out));
    assert!(stderr(&out).contains("committed"), "{}", stderr(&out));

    // A device's clear code is refused at issue with the stopped text, and no admission is written.
    let r = g.issue_as(&g.d1.clone(), &p2, "grant_clear", "stop-clear");
    assert!(!r.ok);
    assert!(
        r.error.as_deref().unwrap().contains("stopped"),
        "{:?}",
        r.error
    );
    assert!(g.admission("stop-clear").is_none());

    // The revoke code is issued, a replay of its command ID answers the first record, and the spend
    // commits.
    let issued = g.issue_as(&g.d1.clone(), "P-1", "grant_revoke", "stop-revoke");
    assert!(issued.ok, "{:?} {}", issued.error, issued.result);
    assert_eq!(
        g.admission("stop-revoke").unwrap().kind,
        "grant_revoke_code"
    );
    let replay = g.issue_as(&g.d1.clone(), "P-1", "grant_revoke", "stop-revoke");
    assert!(replay.ok, "{:?}", replay.error);
    assert_eq!(replay.result["replayed"], true);
    assert!(replay.result["code"].is_null());
    let c = issued.result["code"].as_str().unwrap().to_string();
    let r = g.spend_as(&g.d1.clone(), "grant_revoke", "P-1", &c, "stop-spend");
    assert!(r.ok, "{:?} {}", r.error, r.result);
    assert_eq!(r.result["grant"]["live"], false);

    // The CLI's revoke still commits there.
    let out = g.w.live.cli(&["grant", "revoke", "--project", &p3]);
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    // Both of the device's lines wait in the outbox for the next start.
    let waiting = g
        .store()
        .unwritten_ledger_lines(&ledger.display().to_string())
        .unwrap();
    let text: Vec<&str> = waiting.iter().map(|l| l.body.as_str()).collect();
    assert!(
        text.iter().any(|l| l.contains(
            "confirm_code D-1 project=P-1 verb=grant_revoke generation=1 command=stop-revoke"
        )),
        "{text:#?}"
    );
    assert!(
        text.iter()
            .any(|l| l.contains("grant_revoke P-1 generation=1 by=D-1 command=stop-spend")),
        "{text:#?}"
    );
}

#[test]
fn no_secret_is_in_a_ledger_a_frame_or_an_error() {
    let g = g(&["u1"], Start::NoGrant);
    let mut f = frames(&g);
    let c = g.code_for("P-1", "grant_clear");
    let bad = g.spend("grant_revoke", "P-1", &c);
    let c2 = g.code_for("P-1", "grant_clear");
    let ok = g.spend("grant_clear", "P-1", &c2);
    assert!(ok.ok);
    let seen = f.drain(Duration::from_millis(500));
    for secret in [&c, &c2] {
        for line in g.ledger() {
            assert!(!line.contains(secret.as_str()), "{line}");
        }
        for v in &seen {
            assert!(!v.to_string().contains(secret.as_str()), "{v}");
        }
        assert!(!format!("{:?}{}", bad.error, bad.result).contains(secret.as_str()));
        assert!(!format!("{:?}{}", ok.error, ok.result).contains(secret.as_str()));
    }
}
