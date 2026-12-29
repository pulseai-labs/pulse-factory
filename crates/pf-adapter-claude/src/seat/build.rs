//! What a seat's CLI process is started with: the command line, the settings and MCP files, the
//! environment, the briefs and the budget. Every function here is pure (a brief is read, and
//! nothing is written), so a test calls it without a process.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pf_engine::port::agent::{AgentError, LaunchPlan};
use serde_json::{Value, json};

use crate::launch::{EFFORTS, model_ok, reserved, uuid_v4};

/// The tools a Claude Code seat gets (`--tools`). It holds no ask tool, no subagent tool and no
/// self-wake tool.
pub const SEAT_TOOLS: &str = "Bash,Read,Edit,Write,Glob,Grep,Skill";

/// The most bytes of the joined briefs. Linux refuses one argument over 128 KiB with a launch error
/// that names nothing, so the adapter refuses first and names the brief.
pub const BRIEFS_MAX_BYTES: usize = 100 * 1024;

/// The seconds the settings file gives the hook. `pulse-factory hook` waits at most 120 s for a
/// controller, and 15 s more cover the call itself. A timeout still blocks the call.
pub const HOOK_TIMEOUT_SECONDS: u64 = 135;

/// The names the seat takes from the inherited environment, when set. The host clears the child's
/// environment, so this list replaces the inheritance a child of the controller had. It is the
/// seat's own constant, with the same 24 names as the OMP adapter's.
pub const INHERITED_ENV: [&str; 24] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "TZ",
    "TMPDIR",
    "PF_STATE_DIR",
    "PF_SHARE_DIR",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_TERMINAL_PROMPT",
    "TERM",
    "COLORTERM",
    "SHELL",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "SSH_AUTH_SOCK",
];

/// The names only the adapter sets, with their values.
pub const ADAPTER_ENV: [(&str, &str); 4] = [
    ("DISABLE_AUTOUPDATER", "1"),
    ("CLAUDE_CODE_ARTIFACT", "0"),
    ("CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR", "1"),
    ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
];

/// The built-in plugins of CLI 2.1.319. The settings file turns each off by name.
pub const BUILT_IN_PLUGINS: [&str; 5] = [
    "cc-plugin-agents-md@builtin",
    "cc-plugin-telemetry@builtin",
    "cc-plugin-privacy@builtin",
    "cc-plugin-plugin-authoring@builtin",
    "cc-plugin-easel@builtin",
];

/// The launch settings that the controller writes, and that no `env.*` setting may replace.
const PASSING_PF_ENV: [&str; 3] = ["PF_HOOK_CMD", "PF_SESSION_KEY", "PF_STATE_DIR"];

/// The environment name that holds the seat's session key. It goes to the launch's secrets.
pub const SECRET_ENV: &str = "PF_SESSION_KEY";

/// The environment name that holds the hook command.
pub const HOOK_ENV: &str = "PF_HOOK_CMD";

fn refused(why: impl Into<String>) -> AgentError {
    AgentError::Refused(why.into())
}

/// A non-empty setting of the plan.
pub fn setting<'a>(plan: &'a LaunchPlan, key: &str) -> Option<&'a str> {
    plan.settings
        .get(key)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
}

/// A comma-joined setting as a list.
pub fn csv(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// The dollar amount of `--max-budget-usd` from the plan's `max_budget_cents`: a whole number of
/// cents from 1 to 100000, as `<cents / 100>.<cents % 100, two digits>`. Any other text is refused
/// by name.
pub fn budget_text(cents: &str) -> Result<String, String> {
    let ok = !cents.is_empty() && cents.bytes().all(|b| b.is_ascii_digit());
    let n = ok.then(|| cents.parse::<u32>().ok()).flatten();
    match n {
        Some(n) if (1..=100_000).contains(&n) => Ok(format!("{}.{:02}", n / 100, n % 100)),
        _ => Err(format!(
            "the setting max_budget_cents is {cents:?}, not a whole number of cents from 1 to 100000"
        )),
    }
}

/// The parts of the command line that vary.
pub struct ArgvParts<'a> {
    pub model: &'a str,
    /// The `--effort` level, or `None` for no flag.
    pub effort: Option<&'a str>,
    /// The dollar amount, as [`budget_text`] gives it.
    pub budget: &'a str,
    /// The directory that holds `settings.json`, `mcp.json` and `plugins/`.
    pub launch_dir: &'a Path,
    /// The directory name of each built plugin under `<launch_dir>/plugins/`.
    pub plugin_names: &'a [String],
    /// The joined briefs, or empty for no `--append-system-prompt`.
    pub briefs: &'a str,
    pub session_id: &'a str,
}

/// The command line after the program, in this order: `-p`, the stream formats, `--verbose`,
/// `--include-hook-events`, the permission mode, the model and effort, the budget, no setting
/// source, the settings and MCP files, the plugins, the tools, the briefs and the session id.
/// `--setting-sources=` is one argument with an empty value.
pub fn argv(p: &ArgvParts) -> Vec<String> {
    let mut a: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-hook-events",
        "--permission-mode",
        "bypassPermissions",
        "--model",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(p.model.to_string());
    if let Some(effort) = p.effort {
        a.push("--effort".into());
        a.push(effort.to_string());
    }
    a.push("--max-budget-usd".into());
    a.push(p.budget.to_string());
    a.push("--setting-sources=".into());
    a.push("--settings".into());
    a.push(p.launch_dir.join("settings.json").display().to_string());
    a.push("--strict-mcp-config".into());
    a.push("--mcp-config".into());
    a.push(p.launch_dir.join("mcp.json").display().to_string());
    for name in p.plugin_names {
        a.push("--plugin-dir".into());
        a.push(
            p.launch_dir
                .join("plugins")
                .join(name)
                .display()
                .to_string(),
        );
    }
    a.push("--tools".into());
    a.push(SEAT_TOOLS.to_string());
    if !p.briefs.is_empty() {
        a.push("--append-system-prompt".into());
        a.push(p.briefs.to_string());
    }
    a.push("--session-id".into());
    a.push(p.session_id.to_string());
    a
}

/// The settings file: the tested keys of the launch conditions. The hook is the plan's
/// `PF_HOOK_CMD` followed by ` --format claude-code`, and a failed hook blocks the call.
pub fn settings_json(hook_cmd: &str) -> Value {
    let plugins: serde_json::Map<String, Value> = BUILT_IN_PLUGINS
        .iter()
        .map(|n| ((*n).to_string(), Value::Bool(false)))
        .collect();
    json!({
        "hooks": {"PreToolUse": [{
            "matcher": "*",
            "hooks": [{
                "type": "command",
                "command": format!("{hook_cmd} --format claude-code"),
                "timeout": HOOK_TIMEOUT_SECONDS,
                "onFailure": "block",
            }],
        }]},
        "skipDangerousModePermissionPrompt": true,
        "disableBundledSkills": true,
        "disableClaudeAiConnectors": true,
        "autoMemoryEnabled": false,
        "enabledPlugins": plugins,
        "attribution": {"commit": "", "pr": ""},
        "skillOverrides": {"design": "off", "doctor": "off"},
        "disableSkillShellExecution": true,
    })
}

/// The MCP file: no server.
pub fn mcp_json() -> Value {
    json!({"mcpServers": {}})
}

/// The environment of a seat's process, and the secrets that travel apart from it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeatEnv {
    pub env: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, String>,
}

/// The names an `env.*` setting may not set.
fn env_reserved(name: &str) -> bool {
    if PASSING_PF_ENV.contains(&name) {
        return false;
    }
    reserved(name) || name == "CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR"
}

/// The environment: the names of [`INHERITED_ENV`] from `inherited`, when set; then each `env.*`
/// setting, whose name matches `[A-Z0-9_]+` and is not reserved (`PF_HOOK_CMD`, `PF_SESSION_KEY` and
/// `PF_STATE_DIR` pass, and `PF_SESSION_KEY` goes to the secrets); then the four adapter names. A
/// refusal names the variable.
pub fn build_env(
    inherited: &BTreeMap<String, String>,
    settings: &BTreeMap<String, String>,
) -> Result<SeatEnv, String> {
    let mut env: BTreeMap<String, String> = inherited
        .iter()
        .filter(|(k, _)| INHERITED_ENV.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut secrets = BTreeMap::new();
    for (key, value) in settings {
        let Some(name) = key.strip_prefix("env.") else {
            continue;
        };
        let grammar = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
        if !grammar {
            return Err(format!(
                "environment name {name:?} does not match [A-Z0-9_]+"
            ));
        }
        if env_reserved(name) {
            return Err(format!(
                "environment name {name} is reserved: the adapter sets or forbids it"
            ));
        }
        if name == SECRET_ENV {
            secrets.insert(name.to_string(), value.clone());
        } else {
            env.insert(name.to_string(), value.clone());
        }
    }
    for (name, value) in ADAPTER_ENV {
        env.insert(name.to_string(), value.to_string());
    }
    Ok(SeatEnv { env, secrets })
}

/// Read the briefs: each path of the comma-joined `list` against `root` (an absolute path stands
/// as it is), the texts joined with a blank line. An unreadable brief, or a joined text over
/// [`BRIEFS_MAX_BYTES`], is refused by name.
pub fn read_briefs(root: Option<&Path>, list: &str) -> Result<String, String> {
    let mut texts: Vec<String> = Vec::new();
    for b in csv(list) {
        let path = match root {
            Some(root) if !Path::new(&b).is_absolute() => root.join(&b),
            _ => PathBuf::from(&b),
        };
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read the brief {b} ({}): {e}", path.display()))?;
        texts.push(text);
    }
    let joined = texts.join("\n\n");
    if joined.len() > BRIEFS_MAX_BYTES {
        return Err(format!(
            "the briefs hold {} bytes, over the {BRIEFS_MAX_BYTES} that one argument may hold",
            joined.len()
        ));
    }
    Ok(joined)
}

/// `<run_dir>/claude-seats/<unit_id>/<session uuid>/`.
pub fn launch_dir(run_dir: &Path, unit_id: &str, session: &str) -> PathBuf {
    run_dir.join("claude-seats").join(unit_id).join(session)
}

/// What the plan says about a seat, checked. Nothing is written and no process is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub cwd: PathBuf,
    pub run_dir: PathBuf,
    pub model: String,
    pub effort: Option<String>,
    /// The dollar amount of `--max-budget-usd`.
    pub budget: String,
    /// The hook command, without ` --format claude-code`.
    pub hook_cmd: String,
    /// The joined briefs, possibly empty.
    pub briefs: String,
    /// The first user message.
    pub message: String,
    pub env: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, String>,
}

/// Check the plan and make everything a launch needs from it, in this order: `cwd`, `run_dir`,
/// the model and `thinking`, the budget, the hook, the environment, the briefs and the first
/// message. Every failure is `Refused` and names what is wrong.
pub fn prepare(
    plan: &LaunchPlan,
    inherited: &BTreeMap<String, String>,
    brief_root: Option<&Path>,
) -> Result<Prepared, AgentError> {
    let cwd =
        PathBuf::from(setting(plan, "cwd").ok_or_else(|| refused("the launch plan has no `cwd`"))?);
    if !cwd.is_dir() {
        return Err(refused(format!("cwd {} is not a directory", cwd.display())));
    }
    let run_dir = PathBuf::from(
        setting(plan, "run_dir").ok_or_else(|| refused("the launch plan has no `run_dir`"))?,
    );
    if !model_ok(&plan.model) {
        return Err(refused(format!(
            "model {:?} does not match [A-Za-z0-9._:\\[\\]-]{{1,64}}",
            plan.model
        )));
    }
    let effort = setting(plan, "thinking").map(str::to_string);
    if let Some(e) = &effort
        && !EFFORTS.contains(&e.as_str())
    {
        return Err(refused(format!(
            "thinking {e:?} is not one of {}",
            EFFORTS.join(", ")
        )));
    }
    let cents = setting(plan, "max_budget_cents").ok_or_else(|| {
        refused(
            "the launch plan has no `max_budget_cents`: a seat never launches without a budget cap",
        )
    })?;
    let budget = budget_text(cents).map_err(refused)?;
    let hook_cmd = plan
        .settings
        .get(&format!("env.{HOOK_ENV}"))
        .filter(|s| !s.is_empty())
        .cloned()
        .ok_or_else(|| {
            refused("the launch plan has no `env.PF_HOOK_CMD`: a seat needs its hook")
        })?;
    let seat_env = build_env(inherited, &plan.settings).map_err(refused)?;
    let briefs =
        read_briefs(brief_root, setting(plan, "brief").unwrap_or_default()).map_err(refused)?;
    let message = setting(plan, "message")
        .ok_or_else(|| refused("the launch plan has no first message (`message`)"))?
        .to_string();
    Ok(Prepared {
        cwd,
        run_dir,
        model: plan.model.clone(),
        effort,
        budget,
        hook_cmd,
        briefs,
        message,
        env: seat_env.env,
        secrets: seat_env.secrets,
    })
}

/// A fresh session id.
pub fn new_session_id() -> Result<String, AgentError> {
    uuid_v4().map_err(|e| AgentError::Failed(e.to_string()))
}
