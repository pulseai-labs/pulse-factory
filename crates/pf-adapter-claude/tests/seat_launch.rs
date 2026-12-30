//! AC-2: the pure builders of a seat's launch: the command line, the settings and MCP files, the
//! environment, the briefs and the budget. No process starts.

use std::collections::BTreeMap;

use pf_adapter_claude::seat::build::{
    self, ADAPTER_ENV, ArgvParts, BRIEFS_MAX_BYTES, BUILT_IN_PLUGINS, INHERITED_ENV, SEAT_TOOLS,
};
use pf_engine::port::agent::{AgentError, LaunchPlan};
use serde_json::json;

const KEY: &str = "0123456789abcdef0123456789abcdef";

fn plan(cwd: &std::path::Path, run_dir: &std::path::Path) -> LaunchPlan {
    let mut settings = BTreeMap::new();
    for (k, v) in [
        ("cwd", cwd.display().to_string()),
        ("run_dir", run_dir.display().to_string()),
        ("max_budget_cents", "1000".to_string()),
        ("message", "work on the item".to_string()),
        (
            "env.PF_HOOK_CMD",
            "'/opt/pf/pulse-factory' hook".to_string(),
        ),
        ("env.PF_SESSION_KEY", KEY.to_string()),
        ("env.PF_STATE_DIR", "/var/pf-state".to_string()),
    ] {
        settings.insert(k.to_string(), v);
    }
    LaunchPlan {
        run_id: "r1".into(),
        unit_id: "u1".into(),
        stage: "implement".into(),
        role: "implementer".into(),
        model: "sonnet".into(),
        runtime: "claude-code".into(),
        attempt: 1,
        settings,
    }
}

fn refusal(result: Result<build::Prepared, AgentError>) -> String {
    match result {
        Err(AgentError::Refused(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn inherited() -> BTreeMap<String, String> {
    [
        ("PATH", "/usr/bin"),
        ("HOME", "/home/op"),
        ("LANG", "C.UTF-8"),
        ("LC_CTYPE", "C.UTF-8"),
        ("LC_ALL", "C"),
        ("ANTHROPIC_API_KEY", "sk-should-not-pass"),
        ("CLAUDE_CODE_ENTRYPOINT", "cli"),
        ("SSH_AUTH_SOCK", "/run/ssh.sock"),
        ("CARGO_HOME", "/home/op/.cargo"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

#[test]
fn the_argv_holds_the_flags_in_order() {
    let dir = std::path::Path::new("/run/x/claude-seats/u1/s1");
    let plugins = vec!["ossify".to_string(), "other".to_string()];
    let argv = build::argv(&ArgvParts {
        model: "sonnet",
        effort: Some("low"),
        budget: "10.00",
        launch_dir: dir,
        plugin_names: &plugins,
        briefs: "brief one\n\nbrief two",
        session_id: "11111111-2222-4333-8444-555555555555",
    });
    let want: Vec<&str> = vec![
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
        "sonnet",
        "--effort",
        "low",
        "--max-budget-usd",
        "10.00",
        "--setting-sources=",
        "--settings",
        "/run/x/claude-seats/u1/s1/settings.json",
        "--strict-mcp-config",
        "--mcp-config",
        "/run/x/claude-seats/u1/s1/mcp.json",
        "--plugin-dir",
        "/run/x/claude-seats/u1/s1/plugins/ossify",
        "--plugin-dir",
        "/run/x/claude-seats/u1/s1/plugins/other",
        "--tools",
        "Bash,Read,Edit,Write,Glob,Grep,Skill",
        "--append-system-prompt",
        "brief one\n\nbrief two",
        "--session-id",
        "11111111-2222-4333-8444-555555555555",
    ];
    assert_eq!(argv, want);
    assert_eq!(SEAT_TOOLS, "Bash,Read,Edit,Write,Glob,Grep,Skill");
    // `--setting-sources=` is one argument with an empty value.
    assert!(argv.iter().any(|a| a == "--setting-sources="));
    assert!(!argv.iter().any(|a| a == "--setting-sources"));
    assert_eq!(build::mcp_json(), json!({"mcpServers": {}}));
}

#[test]
fn no_thinking_gives_no_effort_flag_and_no_briefs_give_no_prompt_flag() {
    let dir = std::path::Path::new("/l");
    let argv = build::argv(&ArgvParts {
        model: "haiku",
        effort: None,
        budget: "0.01",
        launch_dir: dir,
        plugin_names: &[],
        briefs: "",
        session_id: "s",
    });
    assert!(!argv.iter().any(|a| a == "--effort"));
    assert!(!argv.iter().any(|a| a == "--append-system-prompt"));
    assert!(!argv.iter().any(|a| a == "--plugin-dir"));
    assert_eq!(argv.last().map(String::as_str), Some("s"));
}

#[test]
fn the_settings_file_holds_the_tested_keys() {
    let s = build::settings_json("'/opt/pf/pulse-factory' hook");
    let hook = &s["hooks"]["PreToolUse"][0];
    assert_eq!(hook["matcher"], "*");
    assert_eq!(hook["hooks"].as_array().unwrap().len(), 1);
    let h = &hook["hooks"][0];
    assert_eq!(h["type"], "command");
    assert_eq!(
        h["command"],
        "'/opt/pf/pulse-factory' hook --format claude-code"
    );
    assert_eq!(h["onFailure"], "block");
    assert_eq!(h["timeout"], 135);
    assert_eq!(s["skipDangerousModePermissionPrompt"], true);
    assert_eq!(s["disableBundledSkills"], true);
    assert_eq!(s["disableClaudeAiConnectors"], true);
    assert_eq!(s["autoMemoryEnabled"], false);
    assert_eq!(s["disableSkillShellExecution"], true);
    assert_eq!(s["attribution"], json!({"commit": "", "pr": ""}));
    assert_eq!(
        s["skillOverrides"],
        json!({"design": "off", "doctor": "off"})
    );
    let plugins = s["enabledPlugins"].as_object().unwrap();
    assert_eq!(plugins.len(), 5);
    for name in BUILT_IN_PLUGINS {
        assert_eq!(plugins[name], false, "{name}");
    }
    assert!(
        !s.to_string().contains(KEY),
        "the key is in no settings value"
    );
}

#[test]
fn the_budget_is_cents_as_dollars_and_anything_else_is_refused() {
    assert_eq!(build::budget_text("1000").unwrap(), "10.00");
    assert_eq!(build::budget_text("1").unwrap(), "0.01");
    assert_eq!(build::budget_text("10").unwrap(), "0.10");
    assert_eq!(build::budget_text("100000").unwrap(), "1000.00");
    for bad in ["0", "100001", "ten", "", "-5", "+5", "5.5", " 5"] {
        let why = build::budget_text(bad).unwrap_err();
        assert!(why.contains("max_budget_cents"), "{bad}: {why}");
    }
}

#[test]
fn a_plan_gives_its_launch() {
    let work = tempfile::tempdir().unwrap();
    let briefs = tempfile::tempdir().unwrap();
    std::fs::write(briefs.path().join("common.md"), "common text").unwrap();
    std::fs::write(briefs.path().join("review.md"), "review text").unwrap();
    let mut p = plan(work.path(), work.path());
    p.settings
        .insert("brief".into(), "common.md, review.md".into());
    let got = build::prepare(&p, &inherited(), Some(briefs.path())).unwrap();
    assert_eq!(got.budget, "10.00");
    assert_eq!(got.effort, None);
    assert_eq!(got.briefs, "common text\n\nreview text");
    assert_eq!(got.message, "work on the item");
    assert_eq!(got.hook_cmd, "'/opt/pf/pulse-factory' hook");
    // The thinking level gives `--effort`.
    p.settings.insert("thinking".into(), "low".into());
    let got = build::prepare(&p, &inherited(), Some(briefs.path())).unwrap();
    assert_eq!(got.effort.as_deref(), Some("low"));
    // 1 cent gives 0.01.
    p.settings.insert("max_budget_cents".into(), "1".into());
    assert_eq!(
        build::prepare(&p, &inherited(), Some(briefs.path()))
            .unwrap()
            .budget,
        "0.01"
    );
    // The launch directory sits under the run directory.
    assert_eq!(
        build::launch_dir(std::path::Path::new("/run/r1"), "u1", "s1"),
        std::path::PathBuf::from("/run/r1/claude-seats/u1/s1")
    );
}

#[test]
fn a_plan_that_is_not_complete_is_refused_by_name() {
    let work = tempfile::tempdir().unwrap();
    let ok = plan(work.path(), work.path());

    let mut p = ok.clone();
    p.settings.remove("max_budget_cents");
    let why = refusal(build::prepare(&p, &inherited(), None));
    assert!(why.contains("max_budget_cents"), "{why}");

    for bad in ["0", "100001", "ten"] {
        let mut p = ok.clone();
        p.settings.insert("max_budget_cents".into(), bad.into());
        let why = refusal(build::prepare(&p, &inherited(), None));
        assert!(why.contains("max_budget_cents"), "{bad}: {why}");
    }

    let mut p = ok.clone();
    p.settings.insert("thinking".into(), "huge".into());
    let why = refusal(build::prepare(&p, &inherited(), None));
    assert!(why.contains("huge"), "{why}");

    let mut p = ok.clone();
    p.model = "bad model!".into();
    let why = refusal(build::prepare(&p, &inherited(), None));
    assert!(why.contains("model"), "{why}");

    let mut p = ok.clone();
    p.settings.remove("run_dir");
    let why = refusal(build::prepare(&p, &inherited(), None));
    assert!(why.contains("run_dir"), "{why}");

    let mut p = ok.clone();
    p.settings.remove("env.PF_HOOK_CMD");
    let why = refusal(build::prepare(&p, &inherited(), None));
    assert!(why.contains("PF_HOOK_CMD"), "{why}");

    let mut p = ok.clone();
    p.settings.remove("message");
    let why = refusal(build::prepare(&p, &inherited(), None));
    assert!(why.contains("message"), "{why}");

    let mut p = ok.clone();
    p.settings.insert("cwd".into(), "/no/such/dir-pf".into());
    let why = refusal(build::prepare(&p, &inherited(), None));
    assert!(why.contains("/no/such/dir-pf"), "{why}");

    let mut p = ok.clone();
    p.settings.insert("brief".into(), "missing.md".into());
    let why = refusal(build::prepare(&p, &inherited(), Some(work.path())));
    assert!(why.contains("missing.md"), "{why}");
}

#[test]
fn briefs_are_joined_and_a_large_text_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.md"), "A").unwrap();
    std::fs::write(dir.path().join("b.md"), "B").unwrap();
    let abs = dir.path().join("b.md");
    let list = format!("a.md,{}", abs.display());
    assert_eq!(
        build::read_briefs(Some(dir.path()), &list).unwrap(),
        "A\n\nB"
    );
    assert_eq!(build::read_briefs(None, "").unwrap(), "");

    std::fs::write(dir.path().join("big.md"), "x".repeat(BRIEFS_MAX_BYTES + 1)).unwrap();
    let why = build::read_briefs(Some(dir.path()), "big.md").unwrap_err();
    assert!(why.contains("bytes"), "{why}");
    std::fs::write(dir.path().join("ok.md"), "x".repeat(BRIEFS_MAX_BYTES)).unwrap();
    assert!(build::read_briefs(Some(dir.path()), "ok.md").is_ok());
}

#[test]
fn the_environment_holds_the_allowlist_the_settings_and_the_adapter_names() {
    let mut settings = BTreeMap::new();
    settings.insert("env.FOO_BAR".to_string(), "1".to_string());
    settings.insert("env.PF_HOOK_CMD".to_string(), "'/x' hook".to_string());
    settings.insert("env.PF_SESSION_KEY".to_string(), KEY.to_string());
    settings.insert("env.PF_STATE_DIR".to_string(), "/state".to_string());
    settings.insert("cwd".to_string(), "/not-env".to_string());
    let got = build::build_env(&inherited(), &settings).unwrap();
    assert_eq!(
        got.secrets.get("PF_SESSION_KEY").map(String::as_str),
        Some(KEY)
    );
    assert!(
        !got.env.contains_key("PF_SESSION_KEY"),
        "the key is no env value"
    );
    assert_eq!(got.secrets.len(), 1);
    for (name, value) in ADAPTER_ENV {
        assert_eq!(got.env.get(name).map(String::as_str), Some(value), "{name}");
    }
    assert_eq!(got.env["FOO_BAR"], "1");
    assert_eq!(got.env["PF_HOOK_CMD"], "'/x' hook");
    assert_eq!(got.env["PF_STATE_DIR"], "/state");
    // From the inherited environment, only the 24 names that were set.
    assert_eq!(got.env["PATH"], "/usr/bin");
    assert_eq!(got.env["HOME"], "/home/op");
    assert_eq!(got.env["LC_ALL"], "C");
    assert_eq!(got.env["SSH_AUTH_SOCK"], "/run/ssh.sock");
    assert_eq!(got.env["CARGO_HOME"], "/home/op/.cargo");
    assert!(!got.env.contains_key("LC_CTYPE"), "LC_CTYPE is dropped");
    assert!(!got.env.contains_key("ANTHROPIC_API_KEY"));
    assert!(!got.env.contains_key("CLAUDE_CODE_ENTRYPOINT"));
    // The whole map: the allowlisted names that were set, the settings and the four adapter names.
    let allowed: Vec<&str> = INHERITED_ENV.to_vec();
    assert_eq!(allowed.len(), 24);
    let mut names: Vec<&str> = got.env.keys().map(String::as_str).collect();
    names.sort_unstable();
    let mut want: Vec<&str> = vec![
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "SSH_AUTH_SOCK",
        "CARGO_HOME",
        "FOO_BAR",
        "PF_HOOK_CMD",
        "PF_STATE_DIR",
    ];
    want.extend(ADAPTER_ENV.iter().map(|(n, _)| *n));
    want.sort_unstable();
    assert_eq!(names, want);
}

#[test]
fn an_env_setting_that_the_adapter_owns_is_refused_by_name() {
    for name in [
        "ANTHROPIC_API_KEY",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CONFIG_DIR",
        "CLAUDECODE",
        "DISABLE_AUTOUPDATER",
        "PF_OTHER",
        "ORCA_X",
        "HERDR_X",
        "CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR",
    ] {
        let mut settings = BTreeMap::new();
        settings.insert(format!("env.{name}"), "v".to_string());
        let why = build::build_env(&inherited(), &settings).unwrap_err();
        assert!(why.contains(name), "{name}: {why}");
    }
    let mut settings = BTreeMap::new();
    settings.insert("env.lower".to_string(), "v".to_string());
    let why = build::build_env(&inherited(), &settings).unwrap_err();
    assert!(why.contains("lower"), "{why}");
}

#[test]
fn the_session_key_is_in_no_argv_and_no_settings_value() {
    let work = tempfile::tempdir().unwrap();
    let p = plan(work.path(), work.path());
    let got = build::prepare(&p, &inherited(), None).unwrap();
    let dir = build::launch_dir(&got.run_dir, "u1", "s1");
    let argv = build::argv(&ArgvParts {
        model: &got.model,
        effort: got.effort.as_deref(),
        budget: &got.budget,
        launch_dir: &dir,
        plugin_names: &[],
        briefs: &got.briefs,
        session_id: "s1",
    });
    assert!(argv.iter().all(|a| !a.contains(KEY)));
    assert!(
        !build::settings_json(&got.hook_cmd)
            .to_string()
            .contains(KEY)
    );
    assert!(got.env.values().all(|v| v != KEY));
    assert_eq!(got.secrets["PF_SESSION_KEY"], KEY);
}
