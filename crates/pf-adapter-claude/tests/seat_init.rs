//! AC-11: the init check of a seat (G12). The synthetic `init-2.1.319` passes with run 6's five
//! tools, the plugin `pf-seat-probe` `0.0.1` and its skill. Each copy that changes one field fails
//! with that field named. The scrubbed `init` of `case_01_launch` passes with the seven tools of
//! `SEAT_TOOLS`.

mod common;

use common::*;
use pf_adapter_claude::pinned;
use pf_adapter_claude::seat::SEAT_TOOLS;
use pf_adapter_claude::seat::init::{Expect, check_init};
use serde_json::{Value, json};

fn init_of(name: &str) -> Value {
    let f = seat_fixtures()
        .into_iter()
        .find(|f| f.name == name)
        .unwrap();
    f.body
        .iter()
        .map(|(_, m)| m)
        .find(|m| m["type"] == "system" && m["subtype"] == "init")
        .unwrap_or_else(|| panic!("{name} holds no init"))
        .clone()
}

fn expect_run6() -> Expect {
    Expect {
        tools: ["Bash", "Edit", "Read", "Skill", "Write"]
            .map(String::from)
            .to_vec(),
        plugins: vec![("pf-seat-probe".into(), "0.0.1".into())],
        skills: vec!["pf-seat-probe:canary".into()],
        version: pinned::CLI_VERSION.into(),
    }
}

#[test]
fn the_synthetic_init_passes_with_run_6s_tools() {
    let init = init_of("init-2.1.319");
    assert_eq!(check_init(&init, &expect_run6()), Ok(()));
    // Its 37 slash commands and 6 agents are not read: emptying them changes nothing.
    let mut bare = init.clone();
    bare["slash_commands"] = json!([]);
    bare["agents"] = json!([]);
    assert_eq!(check_init(&bare, &expect_run6()), Ok(()));
    // The tools compare as a set: the order of the flag is not the order of the event.
    let mut reversed = init.clone();
    reversed["tools"] = json!(["Write", "Skill", "Read", "Edit", "Bash"]);
    assert_eq!(check_init(&reversed, &expect_run6()), Ok(()));
}

#[test]
fn each_changed_field_fails_with_that_field_named() {
    let init = init_of("init-2.1.319");
    type Mutation = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Mutation, &str)> = vec![
        (
            "an extra tool",
            Box::new(|i| i["tools"].as_array_mut().unwrap().push(json!("Agent"))),
            "Agent",
        ),
        (
            "a missing tool",
            Box::new(|i| {
                i["tools"].as_array_mut().unwrap().pop();
            }),
            "missing",
        ),
        (
            "an MCP server",
            Box::new(|i| i["mcp_servers"] = json!([{"name": "x", "status": "connected"}])),
            "mcp_servers",
        ),
        (
            "an undelivered skill",
            Box::new(|i| i["skills"] = json!(["pf-seat-probe:canary", "ossify:close"])),
            "ossify:close",
        ),
        (
            "another plugin",
            Box::new(|i| i["plugins"] = json!([{"name": "other", "version": "0.0.1"}])),
            "other",
        ),
        (
            "another plugin version",
            Box::new(|i| i["plugins"][0]["version"] = json!("0.0.2")),
            "0.0.2",
        ),
        (
            "another CLI version",
            Box::new(|i| i["claude_code_version"] = json!("2.1.320")),
            "claude_code_version",
        ),
        (
            "another permission mode",
            Box::new(|i| i["permissionMode"] = json!("default")),
            "permissionMode",
        ),
    ];
    for (what, edit, named) in cases {
        let mut copy = init.clone();
        edit(&mut copy);
        let err =
            check_init(&copy, &expect_run6()).expect_err(&format!("{what} must fail the check"));
        assert!(
            err.contains(named),
            "{what}: the error names {named}: {err}"
        );
    }
    // Two differences are both named.
    let mut two = init.clone();
    two["permissionMode"] = json!("plan");
    two["claude_code_version"] = json!("9.9.9");
    let err = check_init(&two, &expect_run6()).unwrap_err();
    assert!(
        err.contains("permissionMode") && err.contains("claude_code_version"),
        "{err}"
    );
}

#[test]
fn the_launch_scrubbed_init_passes_with_the_seven_seat_tools() {
    let init = init_of("case_01_launch");
    let expect = Expect {
        tools: SEAT_TOOLS.split(',').map(String::from).collect(),
        plugins: vec![("pf-seat-probe".into(), "0.0.1".into())],
        skills: vec!["pf-seat-probe:canary".into()],
        version: pinned::CLI_VERSION.into(),
    };
    assert_eq!(check_init(&init, &expect), Ok(()));
}
