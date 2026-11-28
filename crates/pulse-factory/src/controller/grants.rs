//! The clear grant: the verbs `grant_clear`, `grant_revoke` and `grant_list` (ADR-0004, ADR-0005,
//! ADR-0009, amended; `docs/contracts/cli.md`, `grant`).
//!
//! The clear grant is a stored row for each project and generation. Only the operator gives or ends
//! it. `grant_clear` and `grant_revoke` change who may act, so each passes the caller check that
//! `arm` passes (the dispatch in `mod.rs` runs it): a seat and a chat are refused. They read no
//! claim token and move no claim. Each is one controller command through `commands.rs`, under
//! `@controller`, with the caller's command ID and one ledger line.
//!
//! A revoke commits even when the controller's commands are stopped (`run_command` lets the kind
//! [`GRANT_REVOKE`] through, as it does a device revoke): the operator must be able to end the grant
//! in the state where nothing else can be recorded. `halt` revokes nothing. `project remove` writes
//! no revoke: a removed project's grant is not live for any reader, because every reader reads
//! through [`pf_engine::claim::live_grant`].
//!
//! `settle` acts under the grant (`r2.s3.w2`), and a grant that has just been given wakes the project's
//! Orchestrator for the requests below the line that waited (`r2.s3.w4`).
//!
//! A paired device gives and ends the grant too (`r2.s3.w5`): `confirm_code` with a `grant` subject,
//! then `grant_clear` or `grant_revoke` with that code. The code binds the device, the project, the
//! verb and the generation the act will touch, read at issue, and it takes no claim. The device's
//! act runs the CLI's own plan and command kinds, so a revoke commits with the commands stopped.

use pf_api::types::{
    ClearGrant, ConfirmIssued, ConfirmSubjectShown, DeviceGrantArgs, DeviceRecord, GrantChanged,
    GrantList, GrantShown, GrantVerb, SCHEMA_VERSION,
};
use pf_engine::claim::{device_holder, live_grant, open_grant, sha256_hex};
use pf_engine::port::store::{
    AdmissionRow, CONTROLLER_SCOPE, ClearGrantRow, DeviceRow, Effect, NewClearGrant,
    ORCHESTRATOR_AGENT, Store,
};
use pf_ipc::Response;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::commands::{
    GRANT_CLEAR, GRANT_REVOKE, GRANT_REVOKE_CODE, Plan, check_command_id, field, now,
};
use super::confirm::{CODE_BYTES, CODE_PREFIX, Subject};
use super::device_acts::{Refused, plan_refused, refusal, refused_reason};
use super::seat::{hex, random_bytes};
use super::{Controller, lock};

/// The `granted_by` and `revoked_by` of a grant that the operator's CLI gave or ended.
pub const BY_CLI: &str = "cli";

/// A project ID names a stored row, so it is short. A longer text is no ID.
const PROJECT_ID_MAX_CHARS: usize = 64;

/// The arguments of `grant_clear` and `grant_revoke`.
#[derive(Deserialize)]
struct GrantArgs {
    project_id: String,
    command_id: String,
}

/// The arguments of `grant_list`.
#[derive(Default, Deserialize)]
struct ListArgs {
    #[serde(default)]
    project_id: Option<String>,
}

/// The content of a `grant_clear` or a `grant_revoke` admission: the verb's arguments without the
/// command ID. The store compares these bytes, so the field order is fixed.
#[derive(Serialize)]
struct GrantContent<'a> {
    project_id: &'a str,
}

/// The wire form of one stored row. `live` is the caller's answer from [`live_grant`].
pub(super) fn grant_record(row: &ClearGrantRow, live: bool) -> ClearGrant {
    ClearGrant {
        project_id: row.project_id.clone(),
        agent_id: row.agent_id.clone(),
        generation: row.generation,
        granted_by: row.granted_by.clone(),
        granted_at: row.granted_at.clone(),
        revoked_by: row.revoked_by.clone(),
        revoked_at: row.revoked_at.clone(),
        live,
    }
}

/// Who gives or ends a grant: the operator's CLI, or a paired device.
enum GrantBy {
    Cli,
    Device { id: String, name: String },
}

impl GrantBy {
    /// What `granted_by` and `revoked_by` hold: `cli`, or the claim's holder label of the device.
    fn holder(&self) -> String {
        match self {
            GrantBy::Cli => BY_CLI.to_string(),
            GrantBy::Device { id, name } => device_holder(id, name),
        }
    }

    /// What the ledger line's `by=` holds: `cli`, or the device's ID.
    fn tag(&self) -> &str {
        match self {
            GrantBy::Cli => BY_CLI,
            GrantBy::Device { id, .. } => id,
        }
    }
}

/// The generation the next grant of a project takes: the highest it ever had, plus 1.
fn next_generation(rows: &[ClearGrantRow], id: &str) -> u64 {
    rows.iter()
        .filter(|g| g.project_id == id)
        .map(|g| g.generation)
        .max()
        .unwrap_or(0)
        + 1
}

/// The subject of a grant admission: the project and the generation the command wrote or ended, so a
/// replay names the same row as the first call did.
fn subject(project_id: &str, generation: u64) -> String {
    format!("{project_id}:{generation}")
}

fn parse_subject(subject: &str) -> Option<(&str, u64)> {
    let (project, generation) = subject.rsplit_once(':')?;
    Some((project, generation.parse().ok()?))
}

impl Controller {
    /// The live clear grants: for each live project, the one row with no revoke. A removed project's
    /// grant is never here.
    pub(super) fn live_grant_records(&self) -> Result<Vec<ClearGrant>, String> {
        let rows = self.store.clear_grants().map_err(|e| e.to_string())?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let projects = self.store.projects().map_err(|e| e.to_string())?;
        Ok(projects
            .iter()
            .filter_map(|p| live_grant(&rows, p))
            .map(|g| grant_record(g, true))
            .collect())
    }

    /// Parse the arguments of a verb that gives or ends a grant, and check what needs no store.
    fn grant_args(&self, args: &Value) -> Result<GrantArgs, Response> {
        let args: GrantArgs = serde_json::from_value(args.clone())
            .map_err(|e| Response::err(format!("the arguments are not readable: {e}")))?;
        check_command_id(&args.command_id).map_err(Response::err)?;
        check_project_id(&args.project_id).map_err(Response::err)?;
        Ok(args)
    }

    /// `grant_clear`: give a live project its clear grant at the next generation.
    pub(super) fn verb_grant_clear(&self, args: &Value) -> Response {
        let args = match self.grant_args(args) {
            Ok(a) => a,
            Err(response) => return response,
        };
        let id = args.project_id.as_str();
        let content = serde_json::to_string(&GrantContent { project_id: id }).unwrap_or_default();
        // The plan reads the grant rows and the command commits from that read. A device's spend does
        // the same under `claim_lock`, between its code's generation check and its plan, so the CLI
        // takes the lock too: no grant can move between a device's two reads (`r2.s3.w5`, C1).
        let outcome = {
            let _one_at_a_time = lock(&self.claim_lock);
            match self.plan_grant_clear(id, &args.command_id, &GrantBy::Cli) {
                Ok(plan) => self.run_command(GRANT_CLEAR, &args.command_id, content, plan),
                Err(why) => return Response::err(why),
            }
        };
        match outcome {
            Ok((admission, replayed)) => {
                let response = self.grant_answer(&admission, replayed);
                // A grant that has just been given wakes the project's Orchestrator for the
                // requests below the line that waited for it (`r2.s3.w4`, call 3). A replay gives
                // nothing new.
                if !replayed {
                    self.wake_check(id);
                }
                // The app reads the live grants from the frames (`r2.s3.w5`).
                self.publish_request_frames();
                response
            }
            Err(why) => Response::err(why),
        }
    }

    fn plan_grant_clear(&self, id: &str, command_id: &str, by: &GrantBy) -> Result<Plan, String> {
        let Some(project) = self.store.project(id).map_err(|e| e.to_string())? else {
            return Ok(Plan::Refuse(format!("project {id} is not in the store")));
        };
        if project.removed_at.is_some() {
            return Ok(Plan::Refuse(format!("project {id} is removed")));
        }
        let rows = self.store.clear_grants().map_err(|e| e.to_string())?;
        if let Some(live) = live_grant(&rows, &project) {
            return Ok(Plan::Refuse(format!(
                "project {id} already holds the clear grant (generation {})",
                live.generation
            )));
        }
        let next = next_generation(&rows, id);
        Ok(Plan::Admit {
            effects: vec![Effect::GrantClear(NewClearGrant {
                project_id: id.to_string(),
                generation: next,
                agent_id: ORCHESTRATOR_AGENT.to_string(),
                granted_by: by.holder(),
                granted_at: now(),
            })],
            subject: subject(id, next),
            line: format!(
                "grant_clear {} agent={ORCHESTRATOR_AGENT} generation={next} by={} command={command_id}",
                field(id),
                by.tag()
            ),
        })
    }

    /// `grant_revoke`: end the project's grant. A removed project with an open row is admitted: its
    /// grant already reads as not live, and the revoke closes the row.
    pub(super) fn verb_grant_revoke(&self, args: &Value) -> Response {
        let args = match self.grant_args(args) {
            Ok(a) => a,
            Err(response) => return response,
        };
        let id = args.project_id.as_str();
        let content = serde_json::to_string(&GrantContent { project_id: id }).unwrap_or_default();
        // Under `claim_lock`, as `verb_grant_clear` is: see the note there.
        let response = {
            let _one_at_a_time = lock(&self.claim_lock);
            match self.plan_grant_revoke(id, &args.command_id, &GrantBy::Cli) {
                Ok(plan) => self.grant_command(GRANT_REVOKE, &args.command_id, content, plan),
                Err(why) => return Response::err(why),
            }
        };
        // The app reads the live grants from the frames (`r2.s3.w5`).
        self.publish_request_frames();
        response
    }

    fn plan_grant_revoke(&self, id: &str, command_id: &str, by: &GrantBy) -> Result<Plan, String> {
        if self.store.project(id).map_err(|e| e.to_string())?.is_none() {
            return Ok(Plan::Refuse(format!("project {id} is not in the store")));
        }
        let rows = self.store.clear_grants().map_err(|e| e.to_string())?;
        let Some(open) = open_grant(&rows, id) else {
            return Ok(Plan::Refuse(format!("project {id} holds no clear grant")));
        };
        let generation = open.generation;
        Ok(Plan::Admit {
            effects: vec![Effect::RevokeClearGrant {
                project_id: id.to_string(),
                generation,
                revoked_by: by.holder(),
                revoked_at: now(),
            }],
            subject: subject(id, generation),
            line: format!(
                "grant_revoke {} generation={generation} by={} command={command_id}",
                field(id),
                by.tag()
            ),
        })
    }

    fn grant_command(
        &self,
        kind: &'static str,
        command_id: &str,
        content: String,
        plan: Plan,
    ) -> Response {
        match self.run_command(kind, command_id, content, plan) {
            Ok((admission, replayed)) => self.grant_answer(&admission, replayed),
            Err(why) => Response::err(why),
        }
    }

    /// The answer for a stored admission: the row it wrote or ended.
    fn grant_answer(&self, admission: &AdmissionRow, replayed: bool) -> Response {
        let Some((project_id, generation)) = admission.unit_id.as_deref().and_then(parse_subject)
        else {
            return Response::err("the admission names no grant");
        };
        let rows = match self.store.clear_grants() {
            Ok(rows) => rows,
            Err(e) => return Response::err(e.to_string()),
        };
        let Some(row) = rows
            .iter()
            .find(|g| g.project_id == project_id && g.generation == generation)
        else {
            return Response::err(format!(
                "generation {generation} of the clear grant of {project_id} is not in the store"
            ));
        };
        let live = match self.store.project(project_id) {
            Ok(Some(project)) => {
                live_grant(&rows, &project).is_some_and(|g| g.generation == generation)
            }
            Ok(None) => false,
            Err(e) => return Response::err(e.to_string()),
        };
        Response::ok(
            serde_json::to_value(GrantChanged {
                schema_version: SCHEMA_VERSION,
                replayed,
                grant: grant_record(row, live),
            })
            .unwrap_or(Value::Null),
        )
    }

    /// `grant_list`: every row, by project, and in a project newest generation first. It is a read,
    /// open to every caller as `requests` is: no admission, no ledger line, no store write.
    pub(super) fn verb_grant_list(&self, args: &Value) -> Response {
        let args: ListArgs = if args.is_null() {
            ListArgs::default()
        } else {
            match serde_json::from_value(args.clone()) {
                Ok(a) => a,
                Err(e) => return Response::err(format!("the arguments are not readable: {e}")),
            }
        };
        if let Some(id) = &args.project_id
            && let Err(why) = check_project_id(id)
        {
            return Response::err(why);
        }
        let rows = match self.store.clear_grants() {
            Ok(rows) => rows,
            Err(e) => return Response::err(e.to_string()),
        };
        let mut grants = Vec::new();
        let mut at = 0;
        while at < rows.len() {
            // The rows of one project are together, oldest generation first.
            let end = rows[at..]
                .iter()
                .position(|g| g.project_id != rows[at].project_id)
                .map_or(rows.len(), |n| at + n);
            let group = &rows[at..end];
            at = end;
            let project_id = group[0].project_id.as_str();
            if args
                .project_id
                .as_deref()
                .is_some_and(|id| id != project_id)
            {
                continue;
            }
            let project = match self.store.project(project_id) {
                Ok(p) => p,
                Err(e) => return Response::err(e.to_string()),
            };
            let live = project
                .as_ref()
                .and_then(|p| live_grant(&rows, p))
                .map(|g| g.generation);
            grants.extend(
                group
                    .iter()
                    .rev()
                    .map(|g| grant_record(g, live == Some(g.generation))),
            );
        }
        Response::ok(
            serde_json::to_value(GrantList {
                schema_version: SCHEMA_VERSION,
                grants,
            })
            .unwrap_or(Value::Null),
        )
    }
}

fn check_project_id(id: &str) -> Result<(), String> {
    let n = id.chars().count();
    if n == 0 || n > PROJECT_ID_MAX_CHARS {
        return Err(format!(
            "a project ID is 1 to {PROJECT_ID_MAX_CHARS} characters"
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------ a paired device (`r2.s3.w5`)

/// The facts of an issued grant code, as the app shows them.
#[allow(clippy::too_many_arguments)]
fn grant_issued(
    device: &str,
    project_id: &str,
    project_name: &str,
    verb: GrantVerb,
    generation: u64,
    replayed: bool,
    code: Option<String>,
    expires_at: Option<String>,
) -> ConfirmIssued {
    ConfirmIssued {
        schema_version: SCHEMA_VERSION,
        replayed,
        code,
        expires_at,
        device: device.to_string(),
        // A grant code binds no claim.
        generation: None,
        holder: None,
        subject: ConfirmSubjectShown {
            request: project_id.to_string(),
            revision: 0,
            kind: verb.as_str().to_string(),
            run: String::new(),
            unit: None,
            reason: String::new(),
            pr: None,
            base: None,
            head_branch: None,
            head_sha: None,
            option: None,
            option_label: None,
        },
        start: None,
        grant: Some(GrantShown {
            project_id: project_id.to_string(),
            project_name: project_name.to_string(),
            verb,
            generation,
        }),
    }
}

impl Controller {
    /// The generation a grant verb would touch now, or what moved. `grant_clear` touches the next
    /// generation and needs a live project with no live grant. `grant_revoke` touches the open row's
    /// generation. This is the one place that judges a grant subject, at issue and at the spend.
    pub(super) fn grant_target(&self, id: &str, verb: GrantVerb) -> Result<u64, String> {
        let Some(project) = self.store.project(id).map_err(|e| e.to_string())? else {
            return Err(format!("project {id} is not in the store"));
        };
        let rows = self.store.clear_grants().map_err(|e| e.to_string())?;
        match verb {
            GrantVerb::GrantClear => {
                if project.removed_at.is_some() {
                    return Err(format!("project {id} is removed"));
                }
                if let Some(live) = live_grant(&rows, &project) {
                    return Err(format!(
                        "project {id} already holds the clear grant (generation {})",
                        live.generation
                    ));
                }
                Ok(next_generation(&rows, id))
            }
            GrantVerb::GrantRevoke => open_grant(&rows, id)
                .map(|open| open.generation)
                .ok_or_else(|| format!("project {id} holds no clear grant")),
        }
    }

    /// `confirm_code` with the `grant` subject. The code binds the device, the project, the verb and
    /// the generation read now, and no claim. The issue is one admission under `@controller`: kind
    /// `confirm_code` for a clear, [`GRANT_REVOKE_CODE`] for a revoke, which still commits with the
    /// commands stopped. A subject that moved is refused `subject_moved` and writes no admission.
    pub(super) fn device_confirm_grant(
        &self,
        device: &DeviceRecord,
        command_id: &str,
        project_id: &str,
        verb: GrantVerb,
    ) -> Response {
        if let Err(why) = check_command_id(command_id) {
            return Response::err(why);
        }
        if let Err(why) = check_project_id(project_id) {
            return Response::err(format!("confirm_code refused: {why}"));
        }
        // Fail closed: with no random bytes there is no code, and no admission.
        let bytes = match random_bytes(&self.cfg.random_device, CODE_BYTES) {
            Ok(b) => b,
            Err(why) => {
                return Response::err(format!("confirm_code refused: no code can be made: {why}"));
            }
        };
        let _one_at_a_time = lock(&self.claim_lock);
        let dev = match self.live_device(&device.id) {
            Ok(d) => d,
            Err(r) => return r,
        };
        let kind = match verb {
            GrantVerb::GrantClear => "confirm_code",
            GrantVerb::GrantRevoke => GRANT_REVOKE_CODE,
        };
        let content_of = |generation: u64| {
            json!({
                "device": dev.id,
                "subject": {
                    "kind": "grant",
                    "project_id": project_id,
                    "verb": verb.as_str(),
                    "generation": generation,
                },
            })
            .to_string()
        };
        // A command the store has seen is decided by its record: a replay answers the first record,
        // with no code, whatever moved since. The content carries the generation the first call
        // bound, so it is read from the stored record.
        if let Ok(Some(first)) = self.store.admission(CONTROLLER_SCOPE, command_id) {
            let bound = serde_json::from_str::<Value>(&first.content)
                .ok()
                .and_then(|v| v["subject"]["generation"].as_u64())
                .unwrap_or(0);
            return match self.run_command(
                kind,
                command_id,
                content_of(bound),
                Plan::Refuse(String::new()),
            ) {
                Ok((_, true)) => {
                    self.replayed_grant_issue(&dev.id, command_id, project_id, verb, bound)
                }
                Ok((_, false)) => {
                    Response::err("confirm_code refused: the store answered a replay as new")
                }
                Err(why) => Response::err(why),
            };
        }
        let generation = match self.grant_target(project_id, verb) {
            Ok(g) => g,
            Err(why) => return refusal("subject_moved", why),
        };
        let name = self.project_name(project_id);
        let plan = Plan::Admit {
            effects: Vec::new(),
            subject: subject(project_id, generation),
            line: format!(
                "confirm_code {} project={} verb={} generation={generation} command={command_id}",
                field(&dev.id),
                field(project_id),
                verb.as_str(),
            ),
        };
        match self.run_command(kind, command_id, content_of(generation), plan) {
            Ok((_, true)) => {
                self.replayed_grant_issue(&dev.id, command_id, project_id, verb, generation)
            }
            Ok((_, false)) => {
                let code = format!("{CODE_PREFIX}{}", hex(&bytes));
                let at = std::time::SystemTime::now()
                    .checked_add(self.cfg.confirm_ttl)
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .unwrap_or_default();
                let expires_at = pf_engine::engine::format_utc(at.as_secs(), at.subsec_millis());
                let answer = grant_issued(
                    &dev.id,
                    project_id,
                    &name,
                    verb,
                    generation,
                    false,
                    Some(code.clone()),
                    Some(expires_at),
                );
                // The first record a replay of this command ID gives back: no code, `replayed` true.
                let first = ConfirmIssued {
                    replayed: true,
                    code: None,
                    ..answer.clone()
                };
                self.confirm.issue(
                    &dev.id,
                    sha256_hex(code.as_bytes()),
                    Subject::Grant {
                        project: project_id.to_string(),
                        verb,
                        generation,
                    },
                    None,
                    self.cfg.confirm_ttl,
                    self.cfg.confirm_tombstone,
                    (command_id.to_string(), first),
                );
                Response::ok(serde_json::to_value(answer).unwrap_or(Value::Null))
            }
            Err(why) => Response::err(why),
        }
    }

    /// The name of a project, or its ID when the store has none.
    fn project_name(&self, id: &str) -> String {
        match self.store.project(id) {
            Ok(Some(p)) => p.name,
            _ => id.to_string(),
        }
    }

    /// The answer to a replay of a grant `confirm_code` command: the first record, with no code.
    /// Once the table dropped it, the facts the store still has, with `expires_at` null.
    fn replayed_grant_issue(
        &self,
        device: &str,
        command_id: &str,
        project_id: &str,
        verb: GrantVerb,
        generation: u64,
    ) -> Response {
        if let Some(first) = self.confirm.first_answer(device, command_id) {
            return Response::ok(serde_json::to_value(first).unwrap_or(Value::Null));
        }
        let shown = grant_issued(
            device,
            project_id,
            &self.project_name(project_id),
            verb,
            generation,
            true,
            None,
            None,
        );
        Response::ok(serde_json::to_value(shown).unwrap_or(Value::Null))
    }

    /// `grant_clear` and `grant_revoke` from a paired device, with a confirm code. The plan is the
    /// CLI's own, and so is the command kind, so a revoke commits with the commands stopped. A
    /// request that waited below the line is woken when a device gives the grant, as when the CLI
    /// does.
    pub(super) fn device_grant(
        &self,
        device: &DeviceRecord,
        verb: GrantVerb,
        args: &Value,
    ) -> Response {
        let (response, committed) = self.device_grant_spend(device, verb, args);
        if let Some(project) = committed {
            if verb == GrantVerb::GrantClear {
                self.wake_check(&project);
            }
            self.publish_request_frames();
        }
        response
    }

    /// The spend, under `claim_lock`. The project when it committed new.
    fn device_grant_spend(
        &self,
        device: &DeviceRecord,
        verb: GrantVerb,
        args: &Value,
    ) -> (Response, Option<String>) {
        let name = verb.as_str();
        let a: DeviceGrantArgs = match serde_json::from_value(args.clone()) {
            Ok(a) => a,
            Err(e) => {
                return (
                    Response::err(format!(
                        "{name} refused: the arguments are not readable: {e}"
                    )),
                    None,
                );
            }
        };
        if let Err(why) =
            check_command_id(&a.command_id).and_then(|()| check_project_id(&a.project_id))
        {
            return (Response::err(why), None);
        }
        let _one_at_a_time = lock(&self.claim_lock);
        let dev = match self.live_device(&device.id) {
            Ok(d) => d,
            Err(r) => return (r, None),
        };
        let code_sha = sha256_hex(a.code.as_bytes());
        let content = json!({
            "project_id": a.project_id,
            "by": "device",
            "device": dev.id,
            "code_sha256": code_sha,
        })
        .to_string();
        let kind = match verb {
            GrantVerb::GrantClear => GRANT_CLEAR,
            GrantVerb::GrantRevoke => GRANT_REVOKE,
        };
        // A command the store has seen is decided by its record: a replay answers the first record,
        // and nothing is granted or ended again.
        let existing = matches!(
            self.store.admission(CONTROLLER_SCOPE, &a.command_id),
            Ok(Some(_))
        );
        let plan = if existing {
            Plan::Refuse(String::new())
        } else {
            match self.plan_device_grant(&dev, verb, &a, &code_sha) {
                Ok(plan) => plan,
                Err(why) => plan_refused(why),
            }
        };
        match self.run_command(kind, &a.command_id, content, plan) {
            Ok((admission, replayed)) => (
                self.grant_answer(&admission, replayed),
                (!replayed).then(|| a.project_id.clone()),
            ),
            Err(reason) => (refused_reason(&reason), None),
        }
    }

    /// The plan of a spend: the code, then the subject, then the CLI's plan with the device as the
    /// one who gives or ends the grant.
    fn plan_device_grant(
        &self,
        dev: &DeviceRow,
        verb: GrantVerb,
        a: &DeviceGrantArgs,
        code_sha: &str,
    ) -> Result<Plan, Refused> {
        let call = Subject::Grant {
            project: a.project_id.clone(),
            verb,
            generation: 0,
        };
        let issued = self
            .confirm
            .take(&dev.id, code_sha, &call, self.cfg.confirm_tombstone)
            .map_err(|r| (Some(r.word()), r.text().to_string()))?;
        issued
            .subject
            .fresh(self)
            .map_err(|why| (Some("subject_moved"), why))?;
        let by = GrantBy::Device {
            id: dev.id.clone(),
            name: dev.name.clone(),
        };
        match verb {
            GrantVerb::GrantClear => self.plan_grant_clear(&a.project_id, &a.command_id, &by),
            GrantVerb::GrantRevoke => self.plan_grant_revoke(&a.project_id, &a.command_id, &by),
        }
        .map_err(|why| (None, why))
    }
}
