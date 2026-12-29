//! The scrubbers of the recorders, and the guards that decide whether a recording may be written.
//! This is test-support code in the library, as [`crate::probe`] is: the chat recorder
//! (`tests/real_probe_chat.rs`) and the seat recorder (`crates/pulse-factory/tests/real_probe_seat.rs`)
//! share it, and the fixture tests apply the same rules to what was written.
//!
//! - [`Scrubber`] is the chat scrubber, moved here unchanged from the chat recorder.
//! - [`SeatScrubber`] starts from it (Q18): it keeps four lists, writes four directory placeholders
//!   and keeps a hook event's output as scrubbed text.
//! - [`path_leak`] and [`seat_problem`] are the seat rule: no absolute path outside a placeholder,
//!   and the lists a seat recording may hold.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Removes what must not reach a fixture: the home directory, temporary paths, e-mail addresses,
/// token-shaped strings, artifact URLs and ids, the account block, and the lists that name the
/// operator's own setup. `tools` stays: the timer-tool check reads it.
pub struct Scrubber {
    pub homes: Vec<String>,
    pub temps: Vec<String>,
    pub ids: Vec<String>,
}

pub const EMPTIED: &[&str] = &[
    "plugins",
    "skills",
    "slash_commands",
    "terminal_slash_commands",
    "available_output_styles",
    "agents",
    "mcp_servers",
    "commands",
    // The `get_context_usage` response spells the same setup lists in camelCase, and holds them
    // inside objects (`skills.skillFrontmatter`, `slashCommands`).
    "skillFrontmatter",
    "slashCommands",
    "memoryFiles",
    "mcpTools",
    "mcpInstructions",
];

/// Empty every list inside `v`, whatever its depth. An object keeps its scalar fields (counts
/// and token totals name nothing) and loses what the operator's setup put in its lists.
pub fn empty_lists(v: &mut Value) {
    match v {
        Value::Array(a) => a.clear(),
        Value::Object(o) => o.values_mut().for_each(empty_lists),
        _ => {}
    }
}

/// The directory name every probe makes: `tempfile::Builder::prefix`, then random letters.
pub const PROBE_PREFIX: &str = "pf-claude-probe-";

/// Replace each `<prefix><random alphanumerics>` in `t` with `to`.
fn replace_run(t: &str, prefix: &str, digits_only: bool, to: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find(prefix) {
        out.push_str(&rest[..i]);
        let after = &rest[i + prefix.len()..];
        let n = after
            .find(|c: char| {
                if digits_only {
                    !c.is_ascii_digit()
                } else {
                    !c.is_ascii_alphanumeric()
                }
            })
            .unwrap_or(after.len());
        out.push_str(to);
        rest = &after[n..];
    }
    out.push_str(rest);
    out
}

/// Replace every form of a probe's temporary path, whichever probe made it: the directory
/// itself, the dash-encoded project slug Claude Code derives from it, and the per-user state
/// directory under `/tmp` that holds its scratchpad and task output.
pub fn scrub_probe_paths(t: &str) -> String {
    let t = replace_run(t, &format!("/tmp/{PROBE_PREFIX}"), false, "<TMP>");
    let t = replace_run(&t, &format!("-tmp-{PROBE_PREFIX}"), false, "<TMP_SLUG>");
    replace_run(&t, "/tmp/claude-", true, "<CLAUDE_TMP>")
}

/// Replace an elided home path with the placeholder a real one gets. The chat skill's own text
/// spells an example path as `/home/…` (the ellipsis stands for the rest), and a case that reads
/// the skill back records it. The guard (`dirty`) still refuses every other `/home/` and
/// `/Users/` path (operator ruling, 2026-11-10, case 20).
pub fn scrub_home_elisions(t: &str) -> String {
    t.replace("/home/\u{2026}", "<HOME>")
        .replace("/Users/\u{2026}", "<HOME>")
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '=' | '-')
}

impl Default for Scrubber {
    fn default() -> Self {
        Scrubber::new()
    }
}

impl Scrubber {
    pub fn new() -> Scrubber {
        let home = std::env::var("HOME").unwrap_or_default();
        let mut homes = vec![home.clone()];
        if let Ok(c) = std::fs::canonicalize(&home) {
            homes.push(c.display().to_string());
        }
        homes.retain(|h| !h.is_empty());
        homes.sort_by_key(|h| std::cmp::Reverse(h.len()));
        homes.dedup();
        Scrubber {
            homes,
            temps: Vec::new(),
            ids: Vec::new(),
        }
    }

    pub fn add_temp(&mut self, p: &Path) {
        self.temps.push(p.display().to_string());
        if let Ok(c) = std::fs::canonicalize(p) {
            self.temps.push(c.display().to_string());
        }
        self.temps.sort_by_key(|h| std::cmp::Reverse(h.len()));
        self.temps.dedup();
    }

    /// Collect artifact ids from URLs and from keys named for an artifact id.
    pub fn learn(&mut self, v: &Value) {
        match v {
            Value::String(s) => {
                let mut rest = s.as_str();
                while let Some(i) = rest.find("artifact/") {
                    let after = &rest[i + "artifact/".len()..];
                    let id: String = after
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                        .collect();
                    if id.len() >= 6 && !self.ids.contains(&id) {
                        self.ids.push(id);
                    }
                    rest = after;
                }
            }
            Value::Array(a) => a.iter().for_each(|x| self.learn(x)),
            Value::Object(o) => {
                for (k, x) in o {
                    if matches!(k.as_str(), "artifact_id" | "artifactId" | "artifactID")
                        && let Some(id) = x.as_str()
                        && id.len() >= 6
                        && !self.ids.contains(&id.to_string())
                    {
                        self.ids.push(id.to_string());
                    }
                    self.learn(x);
                }
            }
            _ => {}
        }
    }

    pub fn str(&self, s: &str) -> String {
        let mut t = s.to_string();
        for p in &self.temps {
            t = t.replace(p.as_str(), "<TMP>");
        }
        for h in &self.homes {
            t = t.replace(h.as_str(), "<HOME>");
        }
        // A rescrub knows no temp directory, and a path can also be spelled in its slug form.
        let t = scrub_probe_paths(&t);
        let t = scrub_home_elisions(&t);
        // Token pass: split on separators, keep them.
        let sep = |c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '(' | '<' | '>' | ',' | '`')
        };
        let mut out = String::with_capacity(t.len());
        let mut tok = String::new();
        let flush = |tok: &mut String, out: &mut String| {
            if tok.is_empty() {
                return;
            }
            let lower = tok.to_ascii_lowercase();
            let email = tok.find('@').is_some_and(|i| {
                i > 0 && tok[i + 1..].contains('.') && !tok[i + 1..].starts_with('.')
            });
            if lower.contains("claude.ai") && lower.contains("artifact") {
                out.push_str("<ARTIFACT_URL>");
            } else if email {
                out.push_str("<EMAIL>");
            } else if lower.contains("sk-ant") || (tok.len() >= 40 && tok.chars().all(token_char)) {
                out.push_str("<TOKEN>");
            } else {
                out.push_str(tok);
            }
            tok.clear();
        };
        for c in t.chars() {
            if sep(c) {
                flush(&mut tok, &mut out);
                out.push(c);
            } else {
                tok.push(c);
            }
        }
        flush(&mut tok, &mut out);
        let mut t = out;
        for id in &self.ids {
            t = t.replace(id.as_str(), "<ARTIFACT_ID>");
        }
        t
    }

    pub fn value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.str(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.value(x)),
            Value::Object(o) => {
                o.remove("account");
                o.remove("credential_expires_at");
                // A hook's own output and a plugin's status text name the operator's setup.
                if o.contains_key("hook_event") {
                    for k in ["output", "stdout", "stderr"] {
                        if let Some(x) = o.get_mut(k)
                            && x.is_string()
                        {
                            *x = json!("<HOOK OUTPUT>");
                        }
                    }
                }
                if o.get("subtype").and_then(Value::as_str) == Some("ui_status") {
                    o.insert("plugin".into(), json!("<PLUGIN>"));
                    o.insert("text".into(), json!("<STATUS>"));
                }
                if o.get("type").and_then(Value::as_str) == Some("rate_limit_event") {
                    o.insert("rate_limit_info".into(), json!({"status": "allowed"}));
                }
                if o.get("subtype").and_then(Value::as_str) == Some("init") {
                    o.insert("output_style".into(), json!("default"));
                    o.insert("messaging_socket_path".into(), json!("<SOCKET>"));
                }
                for (k, x) in o.iter_mut() {
                    if EMPTIED.contains(&k.as_str()) && (x.is_array() || x.is_object()) {
                        empty_lists(x);
                    } else if k == "signature" && x.is_string() {
                        *x = json!("<SIGNATURE>");
                    } else {
                        self.value(x);
                    }
                }
            }
            _ => {}
        }
    }
}

/// What a clean fixture line must not hold. The same rules as `tests/fixtures_clean.rs`.
pub fn dirty(line: &str) -> Option<&'static str> {
    if line.contains("/home/") {
        return Some("a home path");
    }
    if line.contains("/Users/") {
        return Some("a home path");
    }
    if line.contains("/tmp/") || line.contains(PROBE_PREFIX) {
        return Some("a temporary path");
    }
    if line.contains("sk-ant") {
        return Some("an API key");
    }
    if line.contains("\"account\"") {
        return Some("an account block");
    }
    let lower = line.to_ascii_lowercase();
    if lower.contains("claude.ai/") && lower.contains("artifact") {
        return Some("an artifact URL");
    }
    for word in line
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | '+' | '-')))
    {
        if let Some(i) = word.find('@')
            && i > 0
            && word[i + 1..].contains('.')
        {
            return Some("an e-mail address");
        }
    }
    None
}
// ------------------------------------------------------------------ the seat scrubber

/// The lists the seat scrubber keeps: the guard reads their names, not their count.
pub const SEAT_KEPT: [&str; 4] = ["slash_commands", "agents", "plugins", "skills"];

/// The four directories a seat recording names, each written as a placeholder.
#[derive(Clone, Debug)]
pub struct SeatDirs {
    /// The seat's launch `cwd`, written `<launch_cwd>`.
    pub launch_cwd: PathBuf,
    /// The seat's state directory, written `<state>`.
    pub state: PathBuf,
    /// The directory that holds everything else the case made, written `<outside>`.
    pub outside: PathBuf,
    /// The operator's home, written `<home>`.
    pub home: PathBuf,
}

/// The seat scrubber: [`Scrubber`]'s rules, then the four directories, longest first, in every
/// string. It keeps `slash_commands`, `agents`, `plugins` and `skills`; it empties the other nine
/// lists; it writes `<SOCKET>` for `messaging_socket_path`; and it keeps a hook event's `output`,
/// `stdout` and `stderr`, each scrubbed as text, because the hook is Pulse Factory's own and its
/// decision is what the recording keeps.
pub struct SeatScrubber {
    base: Scrubber,
    dirs: Vec<(String, &'static str)>,
}

impl SeatScrubber {
    pub fn new(dirs: &SeatDirs) -> SeatScrubber {
        let mut named: Vec<(String, &'static str)> = Vec::new();
        for (path, placeholder) in [
            (&dirs.launch_cwd, "<launch_cwd>"),
            (&dirs.state, "<state>"),
            (&dirs.outside, "<outside>"),
            (&dirs.home, "<home>"),
        ] {
            let text = path.display().to_string();
            if text.is_empty() {
                continue;
            }
            named.push((text.clone(), placeholder));
            if let Ok(c) = std::fs::canonicalize(path) {
                let canon = c.display().to_string();
                if canon != text {
                    named.push((canon, placeholder));
                }
            }
        }
        named.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        named.dedup();
        SeatScrubber {
            base: Scrubber {
                homes: Vec::new(),
                temps: Vec::new(),
                ids: Vec::new(),
            },
            dirs: named,
        }
    }

    /// Collect artifact ids, as [`Scrubber::learn`] does.
    pub fn learn(&mut self, v: &Value) {
        self.base.learn(v);
    }

    /// One string: the four directories first, then the chat scrubber's rules, then the bare null
    /// device (`<devnull>`).
    pub fn str(&self, s: &str) -> String {
        let mut t = s.to_string();
        for (path, placeholder) in &self.dirs {
            t = t.replace(path.as_str(), placeholder);
        }
        devnull(&self.base.str(&t))
    }

    pub fn value(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.str(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.value(x)),
            Value::Object(o) => {
                o.remove("account");
                o.remove("credential_expires_at");
                if o.get("subtype").and_then(Value::as_str) == Some("ui_status") {
                    o.insert("plugin".into(), json!("<PLUGIN>"));
                    o.insert("text".into(), json!("<STATUS>"));
                }
                if o.get("type").and_then(Value::as_str) == Some("rate_limit_event") {
                    o.insert("rate_limit_info".into(), json!({"status": "allowed"}));
                }
                if o.get("subtype").and_then(Value::as_str) == Some("init") {
                    o.insert("output_style".into(), json!("default"));
                    o.insert("messaging_socket_path".into(), json!("<SOCKET>"));
                }
                let keys: Vec<String> = o.keys().cloned().collect();
                for k in keys {
                    let Some(mut x) = o.remove(&k) else { continue };
                    if EMPTIED.contains(&k.as_str())
                        && !SEAT_KEPT.contains(&k.as_str())
                        && (x.is_array() || x.is_object())
                    {
                        empty_lists(&mut x);
                    } else if k == "signature" && x.is_string() {
                        x = json!("<SIGNATURE>");
                    } else {
                        self.value(&mut x);
                    }
                    o.insert(self.str(&k), x);
                }
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ the seat rule

/// Writes each bare `/dev/null` token as `<devnull>`: a model's own shell redirect (`2>/dev/null`)
/// names the null device, which holds no operator data, and the path rule would refuse it. A token
/// is bare when a split character, or the string's edge, stands on both sides; a longer path
/// (`/dev/nullx`, `/dev/null/x`) stays, and the path rule still refuses it.
fn devnull(text: &str) -> String {
    const DEVICE: &str = "/dev/null";
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(i) = text[from..].find(DEVICE) {
        let start = from + i;
        let end = start + DEVICE.len();
        let before_ok = text[..start].chars().next_back().is_none_or(is_split);
        let after_ok = text[end..].chars().next().is_none_or(is_split);
        out.push_str(&text[from..start]);
        out.push_str(if before_ok && after_ok {
            "<devnull>"
        } else {
            DEVICE
        });
        from = end;
    }
    out.push_str(&text[from..]);
    out
}

/// The characters that split a string into tokens: whitespace and each of
/// `"'` `` ` `` `()[]{}<>,;:=|`.
fn is_split(c: char) -> bool {
    c.is_whitespace() || "\"'`()[]{}<>,;:=|".contains(c)
}

/// The placeholder paths: each starts with one of these.
const PLACEHOLDERS: [&str; 4] = ["<launch_cwd>", "<state>", "<outside>", "<home>"];

/// The byte length of the run of `text` up to the first split character.
fn run_len(text: &str) -> usize {
    text.find(is_split).unwrap_or(text.len())
}

/// The byte ranges of `text` that the first step of the path rule cuts out: each placeholder path
/// (the placeholder and every character after it up to the next split character), and each URL (a
/// scheme, `://`, the authority, then every character up to the next split character). The scheme
/// `file`, in any case, is not cut.
fn cut_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for placeholder in PLACEHOLDERS {
        let mut from = 0;
        while let Some(i) = text[from..].find(placeholder) {
            let start = from + i;
            let after = start + placeholder.len();
            ranges.push((start, after + run_len(&text[after..])));
            from = after;
        }
    }
    let mut from = 0;
    while let Some(i) = text[from..].find("://") {
        let colon = from + i;
        from = colon + 3;
        let scheme_run = text[..colon]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            .count();
        let run = &text[colon - scheme_run..colon];
        let scheme = run.trim_start_matches(|c: char| !c.is_ascii_alphabetic());
        if scheme.is_empty() || scheme.eq_ignore_ascii_case("file") {
            continue;
        }
        let start = colon - scheme.len();
        let rest = &text[colon + 3..];
        // The authority ends at the first `/` or at any split character but `:`.
        let auth = rest
            .find(|c: char| c == '/' || (is_split(c) && c != ':'))
            .unwrap_or(rest.len());
        if auth == 0 {
            continue;
        }
        let end = if rest[auth..].starts_with('/') {
            colon + 3 + auth + run_len(&rest[auth..])
        } else {
            colon + 3 + auth
        };
        ranges.push((start, end));
    }
    ranges.sort_unstable();
    ranges
}

/// The path rule of the seat recordings (Q18): "no absolute path outside a placeholder". First the
/// placeholder paths and the URLs are cut out. Then the rest splits into tokens, and a token that
/// starts with `/` and holds a second `/` is an absolute path. A slash command (`/review`) holds
/// one `/` only. No path prefix is allowed by name. It returns the first such token.
pub fn path_leak(text: &str) -> Option<String> {
    let mut kept = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end) in cut_ranges(text) {
        if end <= at {
            continue;
        }
        if start > at {
            kept.push_str(&text[at..start]);
        }
        kept.push(' ');
        at = end;
    }
    kept.push_str(&text[at..]);
    kept.split(is_split)
        .find(|t| t.starts_with('/') && t[1..].contains('/'))
        .map(|t| format!("an absolute path outside a placeholder: {t}"))
}

/// The slash commands of CLI 2.1.319 that its own build holds (36).
pub const BUILT_IN_COMMANDS: [&str; 36] = [
    "advisor",
    "agents",
    "auto-mode-setup",
    "autocompact",
    "clear",
    "color",
    "compact",
    "config",
    "output-style",
    "context",
    "effort",
    "fast",
    "focus",
    "heapdump",
    "init",
    "mcp",
    "import",
    "model",
    "__remote-workflow",
    "workflow-launch-exec",
    "reload-plugins",
    "reload-skills",
    "rename",
    "ultrareview",
    "security-review",
    "usage-credits",
    "extra-usage",
    "usage",
    "insights",
    "recap",
    "skill-doctor",
    "goal",
    "design-consent",
    "design-revoke",
    "list-agents",
    "team-onboarding",
];

/// The agents of CLI 2.1.319 that its own build holds (6).
pub const BUILT_IN_AGENTS: [&str; 6] = [
    "claude",
    "Explore",
    "general-purpose",
    "Plan",
    "statusline-setup",
    "web-fetch",
];

/// The prefix of the names the probe plugin makes: `pf-seat-probe` and `pf-seat-probe:<skill>`.
pub const PROBE_PLUGIN: &str = "pf-seat-probe";

/// The lists a seat recording holds nothing in (the nine the seat scrubber empties).
const SEAT_EMPTY: [&str; 9] = [
    "mcp_servers",
    "commands",
    "skillFrontmatter",
    "slashCommands",
    "memoryFiles",
    "mcpTools",
    "mcpInstructions",
    "terminal_slash_commands",
    "available_output_styles",
];

fn non_empty_list(value: &Value) -> Option<String> {
    match value {
        Value::Array(a) if !a.is_empty() => Some(format!("a list of {}", a.len())),
        Value::Object(o) => o.values().find_map(non_empty_list),
        _ => None,
    }
}

fn walk_strings(v: &Value, f: &mut impl FnMut(&str)) {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => a.iter().for_each(|x| walk_strings(x, f)),
        Value::Object(o) => {
            for (k, x) in o {
                f(k);
                walk_strings(x, f);
            }
        }
        _ => {}
    }
}

fn is_probe_name(s: &str) -> bool {
    s == PROBE_PLUGIN || s.starts_with("pf-seat-probe:")
}

/// What a seat recording message holds that it must not, or `None` when it is clean: the chat's
/// [`dirty`] check on the line; the path rule on every string and key; an `account` block; an
/// `apiKeySource` other than `none`; a non-empty list among the nine that stay empty; and a name
/// outside the allow-lists in the four kept ones (`slash_commands` and `agents` hold built-in names
/// or probe names, `plugins` and `skills` hold probe names only).
pub fn seat_problem(msg: &Value) -> Option<String> {
    let line = msg.to_string();
    if let Some(why) = dirty(&line) {
        return Some(why.to_string());
    }
    let mut problem: Option<String> = None;
    walk_strings(msg, &mut |s| {
        if problem.is_none() {
            problem = path_leak(s);
        }
    });
    if problem.is_some() {
        return problem;
    }
    problem_in_keys(msg)
}

fn problem_in_keys(v: &Value) -> Option<String> {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                if k == "account" {
                    return Some("an account block".to_string());
                }
                if k == "apiKeySource" && x != "none" {
                    return Some(format!("apiKeySource is {x}, not \"none\""));
                }
                if SEAT_EMPTY.contains(&k.as_str())
                    && let Some(left) = non_empty_list(x)
                {
                    return Some(format!("`{k}` is not empty: it holds {left}"));
                }
                if let Some(bad) = kept_list_problem(k, x) {
                    return Some(bad);
                }
                if let Some(p) = problem_in_keys(x) {
                    return Some(p);
                }
            }
            None
        }
        Value::Array(a) => a.iter().find_map(problem_in_keys),
        _ => None,
    }
}

fn kept_list_problem(key: &str, value: &Value) -> Option<String> {
    let Value::Array(items) = value else {
        return None;
    };
    for item in items {
        let name = match (key, item) {
            ("plugins", Value::Object(o)) => o.get("name").and_then(Value::as_str),
            (_, Value::String(s)) => Some(s.as_str()),
            _ => None,
        };
        let ok = match (key, name) {
            ("slash_commands", Some(n)) => BUILT_IN_COMMANDS.contains(&n) || is_probe_name(n),
            ("agents", Some(n)) => BUILT_IN_AGENTS.contains(&n) || is_probe_name(n),
            ("plugins" | "skills", Some(n)) => is_probe_name(n),
            ("slash_commands" | "agents" | "plugins" | "skills", None) => false,
            _ => return None,
        };
        if !ok {
            return Some(format!("`{key}` holds {item}: not an allowed name"));
        }
    }
    None
}
