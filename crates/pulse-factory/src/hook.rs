//! `hook`: a seat's runtime runs this for each tool call. It has two forms, chosen by `--format`.
//!
//! The OMP form (the default): the extension runs it, and stdin holds `{role, tool, input}`. The
//! answer is `{"decision":"allow"|"deny","reason":…}` and the exit code is 0.
//!
//! The Claude Code form: the CLI's `PreToolUse` hook runs it, and stdin holds `{hook_event_name,
//! tool_name, tool_input, cwd, …}`. An allow prints nothing. A deny prints
//! `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny",
//! "permissionDecisionReason":…}}`, and the reason ends with the rule that made it. The exit code is
//! 0 (the CLI reads stdout only on exit 0).
//!
//! Both forms share one judge, so every failure is a deny in either form: no key, an unknown key,
//! no controller, unreadable input. Only the key, the tool, the command or path and (Claude Code
//! form) the call's directory go to the controller, so a large file's content never reaches the
//! 1 MiB limit of the socket.

use std::io::Read;
use std::time::{Duration, Instant};

use pf_ipc::ClientError;
use serde_json::{Value, json};

/// The most stdin the hook reads. A write call carries a whole file.
const STDIN_MAX: u64 = 64 << 20;

/// How long the hook waits for a controller to answer when none does, if `PF_HOOK_WAIT_SECONDS` is
/// absent or out of range (`session.hook_wait_seconds`, Q8).
pub const DEFAULT_WAIT_SECONDS: u64 = 15;

/// The gap between two attempts to reach the controller.
const RETRY_GAP: Duration = Duration::from_millis(200);

/// The seconds the hook waits for a controller: the value of `PF_HOOK_WAIT_SECONDS` when it is a
/// whole number from 1 to 120, else 15. The seat's launch record carries the resolved
/// `session.hook_wait_seconds` in that variable.
pub fn wait_seconds(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|n| (1..=120).contains(n))
        .unwrap_or(DEFAULT_WAIT_SECONDS)
}

/// Call the controller. When none answers the socket, try again every 200 ms until `wait` has
/// passed since the first attempt: a controller that restarts takes a moment to bind its socket
/// (tier 1 runs first). An answer, a deny included, is final, and so is any failure after the
/// controller was reached.
fn call_waiting(req: &Value, wait: Duration) -> Result<pf_ipc::Response, ClientError> {
    let first = Instant::now();
    loop {
        match pf_ipc::call(&pf_ipc::state_dir(), "hook", req.clone()) {
            Err(ClientError::NoController { .. }) if first.elapsed() < wait => {
                std::thread::sleep(RETRY_GAP.min(wait.saturating_sub(first.elapsed())));
            }
            other => return other,
        }
    }
}

/// The shape of the hook's input and output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum HookFormat {
    /// The OMP extension's protocol.
    #[default]
    Omp,
    /// Claude Code's `PreToolUse` hook protocol.
    ClaudeCode,
}

/// What the judge decided: the allow or deny, its reason, and the rule that made a deny.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub allow: bool,
    pub reason: String,
    /// What made the deny: the controller's rule for a judged call, `controller` for a controller
    /// deny with no rule, `background`, `no-cwd`, or `hook` for any other deny the hook makes.
    pub rule: Option<String>,
}

/// The reason of the deny for a command that asks to run in the background.
const BACKGROUND_REASON: &str = "a seat may not run a command in the background";

/// The reason of the deny for an input that names no working directory.
const NO_CWD_REASON: &str = "the call names no working directory";

/// The most characters of a reason that the Claude Code form prints before its rule suffix.
const REASON_MAX: usize = 500;

fn deny(reason: &str, rule: &str) -> Verdict {
    Verdict {
        allow: false,
        reason: reason.to_string(),
        rule: Some(rule.to_string()),
    }
}

/// The rule of a deny that the hook makes while it turns a call into a request.
fn rule_of_refusal(why: &str) -> &'static str {
    match why {
        BACKGROUND_REASON => "background",
        NO_CWD_REASON => "no-cwd",
        _ => "hook",
    }
}

/// Turn the extension's call into the controller's request. `Err` is a deny reason.
pub fn request_of(call: &Value, key: &str) -> Result<Value, String> {
    if key.is_empty() {
        return Err("no session key in the environment (PF_SESSION_KEY)".to_string());
    }
    let tool = call
        .get("tool")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or("the call names no tool")?
        .to_string();
    let input = call.get("input").cloned().unwrap_or(Value::Null);
    let lower = tool.to_ascii_lowercase();
    let mut req = json!({ "key": key, "tool": tool });
    if lower == "bash" {
        let command = input
            .get("command")
            .and_then(Value::as_str)
            .ok_or("a bash call carries no command")?;
        req["command"] = json!(command);
    } else if pf_rules::is_write_tool(&lower) {
        let path = ["path", "file_path"]
            .iter()
            .find_map(|k| input.get(*k).and_then(Value::as_str))
            .filter(|p| !p.is_empty())
            .ok_or("a write tool with no path is denied, because the rules cannot judge it")?;
        req["path"] = json!(path);
    }
    Ok(req)
}

/// Turn Claude Code's `PreToolUse` input into the controller's request. `Err` is a deny reason.
///
/// The request holds the key, the tool, the command (a `Bash` call) or the path (a write tool), and
/// the call's `cwd`, which the controller holds to the seat's launch directory. It never holds
/// `tool_input`, so a large file's content stays out of the socket.
pub fn claude_request_of(call: &Value, key: &str) -> Result<Value, String> {
    if key.is_empty() {
        return Err("no session key in the environment (PF_SESSION_KEY)".to_string());
    }
    match call.get("hook_event_name").and_then(Value::as_str) {
        Some("PreToolUse") => {}
        Some(other) => {
            return Err(format!(
                "the hook event is {other}, not PreToolUse (this hook judges PreToolUse only)"
            ));
        }
        None => {
            return Err(
                "the call names no hook event (this hook judges PreToolUse only)".to_string(),
            );
        }
    }
    let tool = call
        .get("tool_name")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or("the call names no tool")?
        .to_string();
    let input = call.get("tool_input").cloned().unwrap_or(Value::Null);
    let lower = tool.to_ascii_lowercase();
    let mut req = json!({ "key": key, "tool": tool });
    if lower == "bash" {
        let command = input
            .get("command")
            .and_then(Value::as_str)
            .ok_or("a bash call carries no command")?;
        req["command"] = json!(command);
        // Only an absent key or the JSON `false` is no background. A value the hook cannot read as
        // that is read as background.
        if input
            .get("run_in_background")
            .is_some_and(|v| *v != Value::Bool(false))
        {
            return Err(BACKGROUND_REASON.to_string());
        }
    }
    let cwd = call
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
        .ok_or(NO_CWD_REASON)?;
    req["cwd"] = json!(cwd);
    if pf_rules::is_write_tool(&lower) {
        let path = ["file_path", "notebook_path", "path"]
            .iter()
            .find_map(|k| {
                input
                    .get(*k)
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
            })
            .ok_or("a write tool with no path is denied, because the rules cannot judge it")?;
        req["path"] = json!(path);
    }
    Ok(req)
}

/// Read the call from stdin, turn it into the controller's request with `request_of`, ask the
/// controller and decide. Both forms share this, so they share every failure path: stdin
/// unreadable or too large, not JSON, a request that cannot be made, a controller that refuses and
/// no controller after the wait. Each of those is a deny.
fn judge(request_of: fn(&Value, &str) -> Result<Value, String>) -> Verdict {
    let mut bytes = Vec::new();
    if std::io::stdin()
        .take(STDIN_MAX + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return deny("the call could not be read", "hook");
    }
    if bytes.len() as u64 > STDIN_MAX {
        return deny("the call is too large to judge", "hook");
    }
    let Ok(call) = serde_json::from_slice::<Value>(&bytes) else {
        return deny("the call is not JSON", "hook");
    };
    let key = std::env::var("PF_SESSION_KEY").unwrap_or_default();
    let req = match request_of(&call, &key) {
        Ok(r) => r,
        Err(why) => return deny(&why, rule_of_refusal(&why)),
    };
    let wait = Duration::from_secs(wait_seconds(
        std::env::var("PF_HOOK_WAIT_SECONDS").ok().as_deref(),
    ));
    match call_waiting(&req, wait) {
        Ok(resp) if resp.ok => {
            let rule = resp.result["rule"]
                .as_str()
                .filter(|r| !r.is_empty())
                .unwrap_or("controller");
            Verdict {
                allow: resp.result["decision"].as_str() == Some("allow"),
                reason: resp.result["reason"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                rule: Some(rule.to_string()),
            }
        }
        Ok(resp) => deny(
            &format!(
                "the controller refused the call: {}",
                resp.error.unwrap_or_default()
            ),
            "controller",
        ),
        Err(e) => deny(&format!("no controller answers: {e}"), "hook"),
    }
}

/// The OMP form's answer: `{"decision":…,"reason":…}`.
pub fn omp_answer(v: &Verdict) -> Value {
    json!({ "decision": if v.allow { "allow" } else { "deny" }, "reason": v.reason })
}

/// The Claude Code form's answer. An allow is no output (`None`). A deny is the CLI's
/// `hookSpecificOutput` object, and its reason ends with ` [rule <rule>]`. The reason is cut to 500
/// characters first, so the suffix always stays.
pub fn claude_answer(v: &Verdict) -> Option<Value> {
    if v.allow {
        return None;
    }
    let reason: String = v.reason.chars().take(REASON_MAX).collect();
    let rule = v.rule.as_deref().unwrap_or("hook");
    Some(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": format!("{reason} [rule {rule}]"),
        }
    }))
}

pub fn run(format: HookFormat) -> i32 {
    match format {
        HookFormat::Omp => println!("{}", omp_answer(&judge(request_of))),
        HookFormat::ClaudeCode => {
            if let Some(answer) = claude_answer(&judge(claude_request_of)) {
                println!("{answer}");
            }
        }
    }
    0
}
