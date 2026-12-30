//! AC-4: the scrubber of the recorders. The chat scrubber moved from `tests/real_probe_chat.rs` into
//! `pf_adapter_claude::scrub`, unchanged: each rule gives the output it gave before the move. The
//! seat scrubber sits beside it (Q18): it keeps four lists, writes four directory placeholders
//! (longest first), writes `<SOCKET>`, and keeps a hook event's `output`, `stdout` and `stderr` as
//! scrubbed text.

use pf_adapter_claude::scrub::{self, EMPTIED, Scrubber, SeatDirs, SeatScrubber, dirty};
use serde_json::{Value, json};

fn chat() -> Scrubber {
    Scrubber {
        homes: vec!["/home/probe-operator".to_string()],
        temps: vec!["/tmp/pf-claude-probe-AbC1".to_string()],
        ids: vec!["art_123456".to_string()],
    }
}

#[test]
fn the_chat_scrubber_gives_the_output_it_gave_before_the_move() {
    let s = chat();
    // A home path, a temp path (known and not known), an e-mail address, a token, an artifact URL.
    assert_eq!(s.str("see /home/probe-operator/x"), "see <HOME>/x");
    assert_eq!(s.str("in /tmp/pf-claude-probe-AbC1/a"), "in <TMP>/a");
    assert_eq!(s.str("in /tmp/pf-claude-probe-zzz9/a"), "in <TMP>/a");
    assert_eq!(
        s.str("slug -tmp-pf-claude-probe-zzz9-x and /tmp/claude-1001/y"),
        "slug <TMP_SLUG>-x and <CLAUDE_TMP>/y"
    );
    assert_eq!(s.str("mail a.b@example.com now"), "mail <EMAIL> now");
    assert_eq!(s.str("key sk-ant-api03-abc"), "key <TOKEN>");
    let long = "A".repeat(40);
    assert_eq!(s.str(&format!("tok {long} end")), "tok <TOKEN> end");
    assert_eq!(
        s.str("open https://claude.ai/artifact/abc please"),
        "open <ARTIFACT_URL> please"
    );
    assert_eq!(s.str("id art_123456 here"), "id <ARTIFACT_ID> here");

    // An account block, an emptied list, a hook output, an init, a signature.
    let mut msg = json!({
        "account": {"email": "x"},
        "credential_expires_at": 5,
        "skills": ["a", "b"],
        "nested": {"slash_commands": ["c"], "plugins": [{"name": "p"}]},
        "hook_event": "PreToolUse",
        "output": "a hook said /home/probe-operator/x",
        "stdout": "out",
        "stderr": "err",
        "signature": "abc",
    });
    s.value(&mut msg);
    assert!(msg.get("account").is_none());
    assert!(msg.get("credential_expires_at").is_none());
    assert_eq!(msg["skills"], json!([]));
    assert_eq!(msg["nested"]["slash_commands"], json!([]));
    assert_eq!(msg["nested"]["plugins"], json!([]));
    assert_eq!(msg["output"], "<HOOK OUTPUT>");
    assert_eq!(msg["stdout"], "<HOOK OUTPUT>");
    assert_eq!(msg["stderr"], "<HOOK OUTPUT>");
    assert_eq!(msg["signature"], "<SIGNATURE>");
    let mut init = json!({"type": "system", "subtype": "init", "messaging_socket_path": "/run/x.sock", "output_style": "fancy"});
    s.value(&mut init);
    assert_eq!(init["messaging_socket_path"], "<SOCKET>");
    assert_eq!(init["output_style"], "default");
    assert_eq!(EMPTIED.len(), 13);
}

/// The chat skill's own text spells an example path as `/home/…` (operator ruling, 2026-11-10).
#[test]
fn scrub_skill_text_home_elision() {
    let scrub = Scrubber {
        homes: vec!["/home/probe-operator".to_string()],
        temps: Vec::new(),
        ids: Vec::new(),
    };
    let skill_text = "170\tpulse-factory project list                                    # P-1  pulse-factory  /home/…\n\
                      197\tpulse-factory session start --project P-1            # session S-1 started in /home/… (worktree W-1)\n\
                      198\tpulse-factory session send S-1 \"what is open?\"";
    let mut msg = json!({
        "type": "user",
        "message": {"content": [{"type": "tool_result", "content": skill_text}]},
    });
    scrub.value(&mut msg);
    let line = msg.to_string();
    assert_eq!(dirty(&line), None, "the scrubbed line still leaks: {line}");
    assert!(
        line.contains("pulse-factory  <HOME>\\n"),
        "the first elision keeps its place: {line}"
    );
    assert!(
        line.contains("started in <HOME> (worktree W-1)"),
        "the second elision keeps its place: {line}"
    );
    assert_eq!(dirty("see /home/someone-else/notes"), Some("a home path"));
    assert_eq!(dirty("see /home/"), Some("a home path"));
    assert_eq!(dirty("see /Users/someone-else/notes"), Some("a home path"));
}

fn dirs() -> SeatDirs {
    SeatDirs {
        launch_cwd: "/tmp/pf-claude-probe-AAA/worktree".into(),
        state: "/tmp/pf-claude-probe-AAA/state".into(),
        outside: "/tmp/pf-claude-probe-AAA".into(),
        home: "/home/probe-operator".into(),
    }
}

#[test]
fn the_seat_scrubber_writes_the_four_placeholders_longest_first() {
    let s = SeatScrubber::new(&dirs());
    assert_eq!(
        s.str("cwd /tmp/pf-claude-probe-AAA/worktree/sub; state /tmp/pf-claude-probe-AAA/state/x; launch /tmp/pf-claude-probe-AAA/launch/settings.json; home /home/probe-operator/.claude"),
        "cwd <launch_cwd>/sub; state <state>/x; launch <outside>/launch/settings.json; home <home>/.claude"
    );
    // The directory itself, with nothing after it.
    assert_eq!(s.str("/tmp/pf-claude-probe-AAA/worktree"), "<launch_cwd>");
    assert_eq!(s.str("/tmp/pf-claude-probe-AAA"), "<outside>");
    // A token pass still runs: an e-mail address is no placeholder.
    assert_eq!(s.str("mail a@b.example"), "mail <EMAIL>");
    // The result passes the seat rule.
    let clean = s.str("path /tmp/pf-claude-probe-AAA/out/u1/review.md");
    assert_eq!(clean, "path <outside>/out/u1/review.md");
    assert_eq!(scrub::path_leak(&clean), None);
}

#[test]
fn the_seat_scrubber_keeps_four_lists_and_empties_the_other_nine() {
    let s = SeatScrubber::new(&dirs());
    let mut init = json!({
        "type": "system",
        "subtype": "init",
        "cwd": "/tmp/pf-claude-probe-AAA/worktree",
        "messaging_socket_path": "/run/user/1001/cc-socks/1.sock",
        "slash_commands": ["init", "pf-seat-probe:canary"],
        "agents": ["Plan"],
        "plugins": [{"name": "pf-seat-probe", "path": "/tmp/pf-claude-probe-AAA/launch/plugins/pf-seat-probe", "version": "0.0.1"}],
        "skills": ["pf-seat-probe:canary"],
        "terminal_slash_commands": ["color"],
        "available_output_styles": ["default"],
        "mcp_servers": [{"name": "x"}],
        "commands": ["c"],
        "skillFrontmatter": [{"name": "a"}],
        "slashCommands": ["c"],
        "memoryFiles": ["m"],
        "mcpTools": ["t"],
        "mcpInstructions": ["i"],
        "output_style": "fancy",
        "account": {"email": "x"},
    });
    s.value(&mut init);
    assert_eq!(init["cwd"], "<launch_cwd>");
    assert_eq!(init["messaging_socket_path"], "<SOCKET>");
    assert_eq!(
        init["slash_commands"],
        json!(["init", "pf-seat-probe:canary"])
    );
    assert_eq!(init["agents"], json!(["Plan"]));
    assert_eq!(init["skills"], json!(["pf-seat-probe:canary"]));
    assert_eq!(
        init["plugins"][0]["path"],
        "<outside>/launch/plugins/pf-seat-probe"
    );
    for emptied in [
        "terminal_slash_commands",
        "available_output_styles",
        "mcp_servers",
        "commands",
        "skillFrontmatter",
        "slashCommands",
        "memoryFiles",
        "mcpTools",
        "mcpInstructions",
    ] {
        assert_eq!(init[emptied], json!([]), "{emptied}");
    }
    assert_eq!(init["output_style"], "default");
    assert!(init.get("account").is_none());
    assert_eq!(
        scrub::SEAT_KEPT,
        ["slash_commands", "agents", "plugins", "skills"]
    );
}

#[test]
fn the_seat_scrubber_keeps_a_hook_events_output_as_scrubbed_text() {
    let s = SeatScrubber::new(&dirs());
    let deny = "{\"hookSpecificOutput\":{\"permissionDecision\":\"deny\",\"permissionDecisionReason\":\"a seat may not run a command in the background [rule background]\"}}";
    let mut hook = json!({
        "type": "system",
        "subtype": "hook_response",
        "hook_event": "PreToolUse",
        "output": deny,
        "stdout": deny,
        "stderr": "reached /tmp/pf-claude-probe-AAA/state and /home/probe-operator/x",
        "exit_code": 0,
        "outcome": "success",
    });
    s.value(&mut hook);
    assert_eq!(hook["output"], deny, "the decision stays");
    assert_eq!(hook["stdout"], deny);
    assert_eq!(hook["stderr"], "reached <state> and <home>/x");
    assert_ne!(hook["stdout"], "<HOOK OUTPUT>");
    let _: &Value = &hook;
}

#[test]
fn the_seat_scrubber_writes_a_bare_dev_null_as_a_placeholder() {
    // A model's own shell redirect names the null device; it holds no operator data and the path
    // rule would refuse it (found in the third recording of case 13).
    let s = SeatScrubber::new(&dirs());
    assert_eq!(s.str("cat x 2>/dev/null; echo"), "cat x 2><devnull>; echo");
    assert_eq!(s.str("a >/dev/null"), "a ><devnull>");
    assert_eq!(s.str("/dev/null"), "<devnull>");
    // Only the bare device: any longer path stays, and the path rule still refuses it.
    for kept in ["/dev/nullx", "/dev/null/x", "/dev/nul", "x/dev/null2"] {
        assert_eq!(s.str(kept), kept, "{kept}");
    }
    let mut v = json!({"input": {"command": "ls 2>/dev/null"}});
    s.value(&mut v);
    assert_eq!(v["input"]["command"], "ls 2><devnull>");
    assert_eq!(scrub::seat_problem(&v), None);
}
