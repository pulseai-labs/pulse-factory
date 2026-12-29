//! AC-10: the recordings leak nothing. Every fixture parses as JSON lines and holds no home path,
//! e-mail address, key, account block, operator setup list or artifact URL. The check reads each
//! line **and** each content block with its stream deltas joined, because a secret split across
//! text deltas shows in no single line (the page URL of `artifact_publish` once did).

mod common;

use std::collections::BTreeMap;

use common::*;
use pf_adapter_claude::scrub;
use serde_json::{Value, json};

/// Every case of the qualification that was kept.
const CASES: [&str; 23] = [
    "plain_turn",
    "init",
    "env_allowlist",
    "hooks_quiet",
    "fresh_worktree",
    "models",
    "permissions",
    "bypass_dialogs",
    "interrupt",
    "mid_turn",
    "background_task",
    "live_changes",
    "context_usage",
    "big_output",
    "resume_first",
    "resume",
    "resume_missing",
    "stop_group",
    "artifacts_on",
    "artifacts_off",
    "artifact_publish",
    "deny_rules",
    "start_proposal",
];

/// The lists that name the operator's own setup. Each must be empty wherever it is a list, and
/// no list may be left inside it where it is an object (`get_context_usage` answers with
/// `skills.skillFrontmatter` and `slashCommands`).
const SETUP_LISTS: [&str; 11] = [
    "plugins",
    "skills",
    "slash_commands",
    "agents",
    "mcp_servers",
    "commands",
    "skillFrontmatter",
    "slashCommands",
    "memoryFiles",
    "mcpTools",
    "mcpInstructions",
];

/// A path of a list inside `value` that holds an element, if any.
fn non_empty_list(value: &Value) -> Option<String> {
    match value {
        Value::Array(a) if !a.is_empty() => Some(format!("a list of {}", a.len())),
        Value::Object(o) => o.values().find_map(non_empty_list),
        _ => None,
    }
}

fn has_email(text: &str) -> bool {
    let b = text.as_bytes();
    let local = |c: u8| c.is_ascii_alphanumeric() || b"._%+-".contains(&c);
    let domain = |c: u8| c.is_ascii_alphanumeric() || c == b'.' || c == b'-';
    for (i, &c) in b.iter().enumerate() {
        if c != b'@' || i == 0 || !local(b[i - 1]) {
            continue;
        }
        let rest: Vec<u8> = b[i + 1..]
            .iter()
            .copied()
            .take_while(|c| domain(*c))
            .collect();
        if let Some(dot) = rest.iter().rposition(|c| *c == b'.') {
            let tld = &rest[dot + 1..];
            if tld.len() >= 2 && tld.iter().all(u8::is_ascii_alphabetic) && dot > 0 {
                return true;
            }
        }
    }
    false
}

/// Why `text` is not clean, if it is not.
fn leak(text: &str) -> Option<&'static str> {
    if text.contains("/home/") {
        return Some("a /home/ path");
    }
    if text.contains("/Users/") {
        return Some("a /Users/ path");
    }
    if text.contains("/tmp/") || text.contains("pf-claude-probe-") {
        return Some("a temporary path");
    }
    if text.contains("sk-ant") {
        return Some("an sk-ant key");
    }
    if text.contains("claude.ai/artifact") || text.contains("claude.ai/code/artifact") {
        return Some("an artifact URL");
    }
    if has_email(text) {
        return Some("an e-mail address");
    }
    None
}

/// The text of each content block of the stream, deltas joined, in the order the blocks end.
fn joined_blocks(body: &[(String, Value)]) -> Vec<String> {
    let mut open: BTreeMap<(String, i64), String> = BTreeMap::new();
    let mut done = Vec::new();
    for (to, msg) in body {
        if to != "host" || msg["type"] != "stream_event" {
            continue;
        }
        let parent = msg["parent_tool_use_id"].as_str().unwrap_or("").to_string();
        let event = &msg["event"];
        let key = (parent, event["index"].as_i64().unwrap_or(-1));
        match event["type"].as_str() {
            Some("content_block_start") => {
                open.insert(key, String::new());
            }
            Some("content_block_delta") => {
                let d = &event["delta"];
                let piece = ["text", "partial_json", "thinking"]
                    .iter()
                    .find_map(|k| d[*k].as_str())
                    .unwrap_or("");
                open.entry(key).or_default().push_str(piece);
            }
            Some("content_block_stop") => {
                if let Some(text) = open.remove(&key) {
                    done.push(text);
                }
            }
            _ => {}
        }
    }
    // A block cut off by the end of the recording still counts.
    done.extend(open.into_values());
    done
}

fn walk(v: &Value, f: &mut impl FnMut(&str, &Value)) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                f(k, x);
                walk(x, f);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| walk(x, f)),
        _ => {}
    }
}

#[test]
fn every_qualified_case_has_its_fixture_and_nothing_else_is_there() {
    let mut names: Vec<String> = all_fixtures().into_iter().map(|f| f.name).collect();
    names.sort();
    let mut want: Vec<String> = CASES.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(names, want);
}

#[test]
fn every_fixture_parses_as_json_lines() {
    for entry in std::fs::read_dir(fixtures_dir()).unwrap().flatten() {
        let path = entry.path();
        // The seat's recordings sit in `fixtures/seat/`: the seat section below reads them.
        if path.is_dir() {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.ends_with('\n'),
            "{}: ends with a newline",
            path.display()
        );
        for (i, line) in text.lines().enumerate() {
            serde_json::from_str::<Value>(line)
                .unwrap_or_else(|e| panic!("{} line {}: {e}", path.display(), i + 1));
        }
    }
}

#[test]
fn no_line_and_no_joined_block_leaks_a_path_an_address_a_key_or_an_artifact_url() {
    for f in all_fixtures() {
        let text =
            std::fs::read_to_string(fixtures_dir().join(format!("{}.jsonl", f.name))).unwrap();
        for (i, line) in text.lines().enumerate() {
            if let Some(why) = leak(line) {
                panic!("{} line {}: {why}", f.name, i + 1);
            }
        }
        for block in joined_blocks(&f.body) {
            if let Some(why) = leak(&block) {
                panic!(
                    "{}: a content block with its deltas joined holds {why}",
                    f.name
                );
            }
        }
    }
}

#[test]
fn the_joining_check_sees_a_secret_that_no_single_delta_holds() {
    // The blind spot this test guards: the URL is split across three text deltas.
    let delta = |i: i64, text: &str| {
        (
            "host".to_string(),
            serde_json::json!({"type": "stream_event", "parent_tool_use_id": null,
                "event": {"type": "content_block_delta", "index": i,
                          "delta": {"type": "text_delta", "text": text}}}),
        )
    };
    let edge = |kind: &str| {
        (
            "host".to_string(),
            serde_json::json!({"type": "stream_event", "parent_tool_use_id": null,
                "event": {"type": kind, "index": 0}}),
        )
    };
    let body = vec![
        edge("content_block_start"),
        delta(0, "see https://claude.ai/arti"),
        delta(0, "fact/abc"),
        edge("content_block_stop"),
    ];
    for (_, msg) in &body {
        assert_eq!(leak(&msg.to_string()), None, "no single line shows it");
    }
    let blocks = joined_blocks(&body);
    assert_eq!(blocks.len(), 1);
    assert_eq!(leak(&blocks[0]), Some("an artifact URL"));
    assert!(has_email("write to someone@example.com now"));
    assert!(!has_email(
        "the package @anthropic-ai/claude-agent-sdk and a@b"
    ));
}

#[test]
fn the_check_sees_a_temporary_path_a_mac_home_and_a_setup_list_inside_an_object() {
    for path in [
        "output is at /tmp/claude-1001/-tmp-pf-claude-probe-dZnbA1/x/tasks/a.output",
        "{\"file_path\": \"/tmp/pf-claude-probe-ccPq90/pf-probe.html",
        "memory at <HOME>/.claude/projects/-tmp-pf-claude-probe-PDg9bs/memory/",
    ] {
        assert_eq!(leak(path), Some("a temporary path"), "{path}");
    }
    assert_eq!(leak("/Users/someone/.claude"), Some("a /Users/ path"));
    assert_eq!(
        leak("<TMP>/pf-probe.html and <CLAUDE_TMP>/<TMP_SLUG>/x"),
        None
    );
    let context_usage = serde_json::json!({"skills": {"totalSkills": 1,
        "skillFrontmatter": [{"name": "a-plugin-skill"}]}, "slashCommands": {"includedCommands": 1}});
    assert!(non_empty_list(&context_usage["skills"]).is_some());
    assert_eq!(non_empty_list(&context_usage["slashCommands"]), None);
    assert_eq!(
        non_empty_list(&serde_json::json!({"skillFrontmatter": []})),
        None
    );
}

#[test]
fn no_account_block_no_foreign_api_key_source_and_no_setup_list_is_left() {
    for f in all_fixtures() {
        for (_, msg) in &f.body {
            walk(msg, &mut |key, value| {
                assert_ne!(key, "account", "{}: an account block", f.name);
                if key == "apiKeySource" {
                    assert_eq!(value, "none", "{}: apiKeySource", f.name);
                }
                if SETUP_LISTS.contains(&key)
                    && let Some(left) = non_empty_list(value)
                {
                    panic!("{}: `{key}` is not empty: it holds {left}", f.name);
                }
            });
        }
    }
}

#[test]
fn artifact_ids_and_urls_are_only_the_placeholders() {
    for f in all_fixtures() {
        for (_, msg) in &f.body {
            walk(msg, &mut |key, value| {
                if key == "artifact_id" || key == "artifactId" {
                    assert_eq!(value, "<ARTIFACT_ID>", "{}: {key}", f.name);
                }
                if (key == "url" || key == "artifact_url")
                    && let Some(u) = value.as_str()
                {
                    assert!(
                        !u.contains("claude.ai"),
                        "{}: a claude.ai URL in `{key}`: {u}",
                        f.name
                    );
                }
            });
        }
    }
}

// ------------------------------------------------------------------ the seat section

/// The five direct recordings of `r2.s4.w3` and the synthetic `init`.
const SEAT_FIXTURES: [&str; 6] = [
    "case_01_launch",
    "case_08_budget_stop",
    "case_09_cd_pwd",
    "case_10_background",
    "case_13_review_message",
    "init-2.1.319",
];

/// The chat rule on one message: no setup list is left, whatever its name.
fn chat_rule_problem(msg: &Value) -> Option<String> {
    let mut found = None;
    walk(msg, &mut |key, value| {
        if found.is_none()
            && SETUP_LISTS.contains(&key)
            && let Some(left) = non_empty_list(value)
        {
            found = Some(format!("`{key}` is not empty: it holds {left}"));
        }
    });
    found
}

#[test]
fn the_seat_directory_holds_only_the_known_fixtures() {
    let names: Vec<String> = seat_fixtures().into_iter().map(|f| f.name).collect();
    for name in &names {
        assert!(
            SEAT_FIXTURES.contains(&name.as_str()),
            "fixtures/seat/{name}.jsonl is not a known seat fixture"
        );
    }
    assert!(
        names.contains(&"init-2.1.319".to_string()),
        "the synthetic init is there"
    );
    // The chat checks read the top level only: no chat check reads a seat file.
    let chat: Vec<String> = all_fixtures().into_iter().map(|f| f.name).collect();
    assert!(chat.iter().all(|n| !SEAT_FIXTURES.contains(&n.as_str())));
}

#[test]
fn every_seat_fixture_parses_and_leaks_nothing() {
    for f in seat_fixtures() {
        let text =
            std::fs::read_to_string(seat_fixtures_dir().join(format!("{}.jsonl", f.name))).unwrap();
        assert!(text.ends_with('\n'), "{}: ends with a newline", f.name);
        for (i, line) in text.lines().enumerate() {
            serde_json::from_str::<Value>(line)
                .unwrap_or_else(|e| panic!("{} line {}: {e}", f.name, i + 1));
            // The chat's check on each line, then the seat rule on each message.
            if let Some(why) = leak(line) {
                panic!("{} line {}: {why}", f.name, i + 1);
            }
        }
        for block in joined_blocks(&f.body) {
            if let Some(why) = leak(&block) {
                panic!(
                    "{}: a content block with its deltas joined holds {why}",
                    f.name
                );
            }
        }
        for (_, msg) in &f.body {
            if let Some(why) = scrub::seat_problem(msg) {
                panic!("{}: {why}", f.name);
            }
            // The chat rule holds too, except the empty-list check on the four kept lists.
            let mut copy = msg.clone();
            walk_mut_kept(&mut copy);
            if let Some(why) = chat_rule_problem(&copy) {
                panic!("{}: {why}", f.name);
            }
        }
    }
}

/// Drop the four kept lists from a copy, so the chat's empty-list check skips them.
fn walk_mut_kept(v: &mut Value) {
    match v {
        Value::Object(o) => {
            for k in scrub::SEAT_KEPT {
                o.remove(k);
            }
            o.values_mut().for_each(walk_mut_kept);
        }
        Value::Array(a) => a.iter_mut().for_each(walk_mut_kept),
        _ => {}
    }
}

/// One init-shaped message that is clean, then changed by `edit`.
fn init_with(edit: impl FnOnce(&mut Value)) -> Value {
    let mut init = json!({
        "type": "system",
        "subtype": "init",
        "cwd": "<launch_cwd>",
        "tools": ["Bash"],
        "mcp_servers": [],
        "slash_commands": ["init", "pf-seat-probe:canary"],
        "terminal_slash_commands": [],
        "apiKeySource": "none",
        "agents": ["Plan"],
        "skills": ["pf-seat-probe:canary"],
        "plugins": [{"name": "pf-seat-probe", "path": "<outside>/launch/plugins/pf-seat-probe", "version": "0.0.1"}],
    });
    edit(&mut init);
    init
}

fn text_msg(text: &str) -> Value {
    json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": text}]}})
}

#[test]
fn the_seat_rule_refuses_each_listed_leak() {
    assert_eq!(
        scrub::seat_problem(&init_with(|_| {})),
        None,
        "the clean init"
    );
    let refused: Vec<(&str, Value)> = vec![
        (
            "a non-built-in slash command",
            init_with(|i| i["slash_commands"] = json!(["init", "my-own"])),
        ),
        (
            "a non-built-in agent",
            init_with(|i| i["agents"] = json!(["my-agent"])),
        ),
        (
            "a non-probe skill",
            init_with(|i| i["skills"] = json!(["ossify:work-item"])),
        ),
        (
            "a non-probe plugin",
            init_with(|i| i["plugins"] = json!([{"name": "ossify", "version": "1"}])),
        ),
        (
            "an mcp server",
            init_with(|i| i["mcp_servers"] = json!([{"name": "x"}])),
        ),
        (
            "a terminal slash command",
            init_with(|i| i["terminal_slash_commands"] = json!(["color"])),
        ),
        (
            "an account block",
            init_with(|i| i["account"] = json!({"email_like": "x"})),
        ),
        (
            "another apiKeySource",
            init_with(|i| i["apiKeySource"] = json!("ANTHROPIC_API_KEY")),
        ),
        (
            "a home path in a tool result",
            text_msg("it is /home/dev/x"),
        ),
        ("a path off any prefix list", text_msg("see /etc/hosts now")),
        (
            "a path off any prefix list, deeper",
            text_msg("see /opt/x/y now"),
        ),
        ("a path inside PATH", text_msg("PATH=/opt/x/y:/z")),
        ("a path after =", text_msg("cwd=/etc/x")),
        (
            "a path after : in JSON text",
            text_msg("{\"path\":\"/etc/x\"}"),
        ),
        ("a file URL", text_msg("open file:///etc/x")),
        ("a file URL in capitals", text_msg("open FILE:///etc/x")),
        ("a file URL in mixed case", text_msg("open File:///etc/x")),
        // With a host, a URL that was cut would hide the path: only the `file` rule keeps it.
        (
            "a file URL with a host",
            text_msg("open file://localhost/etc/x"),
        ),
        (
            "a file URL with a host, in capitals",
            text_msg("open FILE://localhost/etc/x"),
        ),
        (
            "a path after a URL, `,`",
            text_msg("https://a.b/c,/etc/hosts"),
        ),
        (
            "a path after a URL, `:`",
            text_msg("https://a.b/c:/etc/hosts"),
        ),
        (
            "a path after the authority, `,`",
            text_msg("https://a.b,/etc/hosts"),
        ),
        (
            "a path after the authority, `;`",
            text_msg("https://a.b;/etc/hosts"),
        ),
        (
            "a path after the authority, `\"`",
            text_msg("https://a.b\"/etc/hosts"),
        ),
        (
            "a path after the authority, `=`",
            text_msg("https://a.b=/etc/hosts"),
        ),
        (
            "a path after the authority, a space",
            text_msg("https://a.b /etc/hosts"),
        ),
        (
            "a URL query that holds a path",
            text_msg("https://a.b/c?next=/x/y"),
        ),
        (
            "a path after a placeholder path",
            text_msg("<launch_cwd>/sub:/etc/x"),
        ),
    ];
    for (what, msg) in &refused {
        assert!(
            scrub::seat_problem(msg).is_some(),
            "the seat rule passed {what}: {msg}"
        );
    }
}

#[test]
fn the_seat_rule_passes_the_recorded_shapes() {
    // The case-13 message line, as the driver renders it and the scrubber writes it.
    let message = "/review pf-probe/sandbox work/probe previous: <outside>/out/u13/review-prev.md \
         Read <outside>/briefs/common.md, then <outside>/briefs/review.md, and follow them. \
         Work item: u13. Worktree: <launch_cwd>. Branch: work/probe. Forge repo: pf-probe/sandbox. \
         OUT: <outside>/out/u13. Review file: <outside>/out/u13/review.md. \
         Stop file: <outside>/out/u13/stop.";
    for text in [
        message,
        "<launch_cwd>/sub",
        "<launch_cwd>/sub/x",
        "<outside>/out/u1/review.md",
        "https://example.com/x",
        "https://h:8080/a/b",
        "https://a.b/c?x=1",
        "/init",
        "/review",
    ] {
        assert_eq!(scrub::path_leak(text), None, "{text}");
        assert_eq!(scrub::seat_problem(&text_msg(text)), None, "{text}");
    }
}

#[test]
fn the_chat_rule_and_the_seat_rule_apart() {
    // A kept `skills` fails the chat rule and passes the seat rule.
    let msg = init_with(|_| {});
    assert!(
        chat_rule_problem(&msg).is_some(),
        "the chat rule empties every list"
    );
    assert_eq!(scrub::seat_problem(&msg), None);
    // Without the four kept lists the chat rule passes too.
    let mut stripped = msg.clone();
    walk_mut_kept(&mut stripped);
    assert_eq!(chat_rule_problem(&stripped), None);
    // A chat fixture with a kept `skills` is refused by the chat checks, which read the top level
    // only: the file would hold a list that the chat rule never allows.
    let chat_msg = json!({"type": "system", "subtype": "init", "skills": ["pf-seat-probe:canary"]});
    assert!(chat_rule_problem(&chat_msg).is_some());
}
