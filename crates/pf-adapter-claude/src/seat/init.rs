//! The init check of a Claude Code seat (G12). Every `init` event of a session runs it, not the
//! first only: the CLI writes one per turn, and a later change would otherwise go unseen.

use std::collections::BTreeSet;

use serde_json::Value;

/// What the launch built, and so what an `init` may show.
#[derive(Clone, Debug)]
pub struct Expect {
    /// The `--tools` list.
    pub tools: Vec<String>,
    /// Each plugin the adapter built: `(name, version)`.
    pub plugins: Vec<(String, String)>,
    /// Each delivered skill, as `<plugin>:<skill>`.
    pub skills: Vec<String>,
    /// The pinned CLI version.
    pub version: String,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect()
}

/// Check one `init` against what the launch built. The error names each difference.
///
/// - `tools`, as a set, equals the `--tools` list (2.1.319 orders `init.tools` by its own rule);
/// - `mcp_servers` is empty;
/// - every `skills` entry is a delivered skill, as `<plugin>:<skill>`;
/// - every `plugins` entry's `name` and `version` is a plugin the adapter built;
/// - `claude_code_version` is the pin;
/// - `permissionMode` is `bypassPermissions`.
///
/// It reads no `slash_commands` and no `agents`.
pub fn check_init(init: &Value, expect: &Expect) -> Result<(), String> {
    let mut why: Vec<String> = Vec::new();
    let got: BTreeSet<String> = strings(&init["tools"]).into_iter().collect();
    let want: BTreeSet<String> = expect.tools.iter().cloned().collect();
    let extra: Vec<&String> = got.difference(&want).collect();
    let missing: Vec<&String> = want.difference(&got).collect();
    if !extra.is_empty() || !missing.is_empty() {
        why.push(format!(
            "tools differ from --tools: extra {extra:?}, missing {missing:?}"
        ));
    }
    match &init["mcp_servers"] {
        Value::Array(a) if a.is_empty() => {}
        Value::Null => {}
        other => why.push(format!("mcp_servers is not empty: {other}")),
    }
    for skill in strings(&init["skills"]) {
        if !expect.skills.contains(&skill) {
            why.push(format!("skills holds {skill:?}, which no plugin delivered"));
        }
    }
    for plugin in init["plugins"].as_array().into_iter().flatten() {
        let name = plugin["name"].as_str().unwrap_or("");
        let version = plugin["version"].as_str().unwrap_or("");
        if !expect
            .plugins
            .iter()
            .any(|(n, v)| n == name && v == version)
        {
            why.push(format!(
                "plugins holds {name:?} version {version:?}, which the adapter did not build"
            ));
        }
    }
    let version = init["claude_code_version"].as_str().unwrap_or("");
    if version != expect.version {
        why.push(format!(
            "claude_code_version is {version:?}, not the pin {:?}",
            expect.version
        ));
    }
    let mode = init["permissionMode"].as_str().unwrap_or("");
    if mode != "bypassPermissions" {
        why.push(format!(
            "permissionMode is {mode:?}, not \"bypassPermissions\""
        ));
    }
    if why.is_empty() {
        Ok(())
    } else {
        Err(why.join("; "))
    }
}
