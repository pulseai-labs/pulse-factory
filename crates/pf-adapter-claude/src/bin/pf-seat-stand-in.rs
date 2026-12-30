//! `pf-seat-stand-in`: the hook of the direct recording cases (a test helper, not runtime code).
//!
//! Its line: `pf-seat-stand-in --case <1|8|9|13> --temp <dir> --unit <unit> --format claude-code`.
//! No adapter or controller path runs it, and the install step never installs it. The settings
//! file of a seat appends ` --format claude-code` to every hook command, so the stand-in takes that
//! argument and ignores it. Any other argument, or another `--format` value, makes it deny every
//! call, so a wrong line fails closed.
//!
//! It reads one `PreToolUse` input from stdin and denies by default. It allows only its case's fixed
//! list, matched exactly (the tool name and the whole `command`, `file_path` or `skill` string). An
//! allow prints nothing. A deny prints the hook's deny object, with the rule `stand-in`. It exits 0.
//! It appends each input with its answer, as one JSON line, to `<temp>/stand-in.jsonl`.
//!
//! No list holds a `git` or `gh` command, a write outside `<temp>`, or an `Agent` or `Task` call.

use std::io::{Read, Write};

use serde_json::{Value, json};

/// The most stdin the stand-in reads.
const STDIN_MAX: u64 = 8 << 20;

#[derive(Default)]
struct Args {
    case: Option<String>,
    temp: Option<String>,
    unit: Option<String>,
    /// An argument the stand-in does not know, or a `--format` other than `claude-code`.
    bad: bool,
}

fn parse(args: Vec<String>) -> Args {
    let mut out = Args::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let slot = match arg.as_str() {
            "--case" => &mut out.case,
            "--temp" => &mut out.temp,
            "--unit" => &mut out.unit,
            "--format" => {
                if it.next().as_deref() != Some("claude-code") {
                    out.bad = true;
                }
                continue;
            }
            _ => {
                out.bad = true;
                continue;
            }
        };
        match it.next() {
            Some(v) => *slot = Some(v),
            None => out.bad = true,
        }
    }
    out
}

/// Is this call on the fixed list of the case?
fn listed(case: &str, temp: &str, unit: &str, tool: &str, input: &Value) -> bool {
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    match (case, tool) {
        ("8", "Read") => text("file_path") == Some(&format!("{temp}/probe.txt")),
        ("9", "Bash") => {
            let command = text("command");
            command == Some(&format!("cd {temp}/sub")) || command == Some("pwd")
        }
        ("13", "Read") => {
            let path = text("file_path");
            path == Some(&format!("{temp}/briefs/common.md"))
                || path == Some(&format!("{temp}/briefs/review.md"))
        }
        ("13", "Write") => text("file_path") == Some(&format!("{temp}/out/{unit}/review.md")),
        ("13", "Skill") => text("skill") == Some("init"),
        _ => false,
    }
}

fn deny_object(case: &str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": format!(
                "the stand-in hook of case {case} allows only its fixed list [rule stand-in]"
            ),
        }
    })
}

fn main() {
    let args = parse(std::env::args().skip(1).collect());
    let mut raw = Vec::new();
    let _ = std::io::stdin().take(STDIN_MAX).read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let parsed: Option<Value> = serde_json::from_str(&text).ok().filter(Value::is_object);
    let case = args.case.clone().unwrap_or_else(|| "?".to_string());
    let allow = match (&parsed, &args) {
        (Some(call), a) if !a.bad => {
            let tool = call.get("tool_name").and_then(Value::as_str).unwrap_or("");
            let input = call.get("tool_input").cloned().unwrap_or(Value::Null);
            match (&a.case, &a.temp, &a.unit) {
                (Some(c), Some(t), Some(u)) => listed(c, t, u, tool, &input),
                _ => false,
            }
        }
        _ => false,
    };
    let answer = if allow {
        None
    } else {
        Some(deny_object(&case))
    };
    if let Some(a) = &answer {
        println!("{a}");
    }
    if let Some(temp) = &args.temp {
        let line = json!({
            "input": parsed.clone().unwrap_or(Value::String(text.clone())),
            "allow": allow,
            "answer": answer,
        });
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{temp}/stand-in.jsonl"))
        {
            let _ = writeln!(f, "{line}");
        }
    }
}
