//! Skill delivery of a Claude Code seat (Q8): the plugin copy a seat runs with, built from an
//! allow-list, so a seat gets only the skills its stage declares.
//!
//! For each pinned plugin directory, [`build_plugins`] writes `<launch>/plugins/<name>`:
//! a new manifest with `name`, `version` and `description` only, and the copies of `skills/`, `bin/`
//! and `lib/`, minus the `SKILL.md` of each skill the stage does not declare. Anything else a plugin
//! can carry (hooks, monitors, MCP servers, themes, a settings file, an unknown root name) refuses
//! the launch by name.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::sha256::{Sha256, hash_file};

/// One plugin the adapter built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveredPlugin {
    pub name: String,
    pub version: String,
    /// The pinned directory the copy was built from.
    pub source: String,
    /// The hash of the built copy: the SHA-256 of the sorted `<rel>\0<sha256 of the file>\n`
    /// manifest, the rule of `pf_workflow::pin` that `arm` pins plugin copies with.
    pub sha256: String,
}

/// What the adapter delivered: each plugin, and each delivered skill as `<plugin>:<skill>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Delivered {
    pub plugins: Vec<DeliveredPlugin>,
    pub skills: Vec<String>,
}

impl Delivered {
    /// The record's `runtime.delivered`: `{plugins: [{name, version, source, sha256}…], skills: […]}`.
    pub fn to_json(&self) -> Value {
        json!({
            "plugins": self.plugins.iter().map(|p| json!({
                "name": p.name, "version": p.version, "source": p.source, "sha256": p.sha256,
            })).collect::<Vec<_>>(),
            "skills": self.skills,
        })
    }
}

/// Root names that are copied.
const COPIED: [&str; 3] = ["skills", "bin", "lib"];
/// Root names that are not copied and do not refuse.
const SKIPPED: [&str; 4] = ["agents", "commands", "omp", "tests"];
/// Manifest keys that make a plugin refuse.
const REFUSED_KEYS: [&str; 3] = ["mcpServers", "hooks", "monitors"];

fn fail<T>(msg: String) -> Result<T, String> {
    Err(msg)
}

/// The hash of a directory by `pf_workflow::pin`'s rule: the SHA-256 of the manifest of
/// `<rel>\0<sha256 of the file>\n` lines in sorted order.
pub fn dir_hash(dir: &Path) -> Result<String, String> {
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    collect(dir, "", &mut files)?;
    let mut manifest = Vec::new();
    for (rel, hash) in &files {
        manifest.extend_from_slice(rel.as_bytes());
        manifest.push(0);
        manifest.extend_from_slice(hash.as_bytes());
        manifest.push(b'\n');
    }
    let mut h = Sha256::new();
    h.update(&manifest);
    Ok(h.finish_hex())
}

fn collect(dir: &Path, rel: &str, out: &mut BTreeMap<String, String>) -> Result<(), String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("a name under {} is not UTF-8", dir.display()))?;
        let path = entry.path();
        let rel_path = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
        if meta.is_dir() {
            collect(&path, &rel_path, out)?;
        } else {
            let hash =
                hash_file(&path).map_err(|e| format!("cannot hash {}: {e}", path.display()))?;
            out.insert(rel_path, hash);
        }
    }
    Ok(())
}

/// The text between the first two `---` lines of a `SKILL.md`, if it starts with one.
fn frontmatter(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---") else {
        return "";
    };
    let rest = rest.trim_start_matches(['\r', '\n']);
    match rest.find("\n---") {
        Some(end) => &rest[..end],
        None => "",
    }
}

/// Whether a frontmatter line is the top-level key `hooks`, in any spelling YAML gives a plain or
/// quoted key: `hooks:`, `hooks :`, `"hooks":`, `'hooks':`, or the bare word. An indented line is a
/// nested key and a comment is not a key.
fn is_hooks_key(line: &str) -> bool {
    let line = line.trim_end();
    let (key, rest) = match line.chars().next() {
        Some(q @ ('"' | '\'')) => match line[1..].split_once(q) {
            Some((key, rest)) => (key, rest.trim_start()),
            None => return false,
        },
        _ => match line.find(':') {
            Some(i) => (line[..i].trim_end(), &line[i..]),
            None => (line, ""),
        },
    };
    key == "hooks" && (rest.is_empty() || rest.starts_with(':'))
}

fn has_hooks_key(skill_md: &str) -> bool {
    frontmatter(skill_md).lines().any(is_hooks_key)
}

/// Copy a tree, keeping each file's mode. A symlink anywhere refuses by path. `drop_md` names the
/// `SKILL.md` files (relative to the copied root) that are left out.
fn copy_tree(from: &Path, to: &Path, drop: &dyn Fn(&Path) -> bool) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(from)
        .map_err(|e| format!("cannot stat {}: {e}", from.display()))?;
    if meta.file_type().is_symlink() {
        return fail(format!(
            "{} is a symlink: a plugin tree with a symlink is refused",
            from.display()
        ));
    }
    if meta.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| format!("cannot make {}: {e}", to.display()))?;
        let mut names: Vec<_> = std::fs::read_dir(from)
            .map_err(|e| format!("cannot read {}: {e}", from.display()))?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<Result<_, _>>()
            .map_err(|e| format!("cannot read {}: {e}", from.display()))?;
        names.sort();
        for name in names {
            copy_tree(&from.join(&name), &to.join(&name), drop)?;
        }
        return Ok(());
    }
    if drop(from) {
        return Ok(());
    }
    std::fs::copy(from, to)
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
    Ok(())
}

fn manifest_of(dir: &Path) -> Result<(String, String, Option<String>), String> {
    let path = dir.join(".claude-plugin/plugin.json");
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "plugin {} has no readable manifest {}: {e}",
            dir.display(),
            path.display()
        )
    })?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("the manifest {} is not JSON: {e}", path.display()))?;
    for key in REFUSED_KEYS {
        if v.get(key).is_some() {
            return fail(format!(
                "the manifest {} declares `{key}`: a seat plugin declares no MCP server, hook or monitor",
                path.display()
            ));
        }
    }
    let name = v["name"]
        .as_str()
        .filter(|n| {
            !n.is_empty()
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
        .ok_or_else(|| format!("the manifest {} has no usable `name`", path.display()))?
        .to_string();
    let version = v["version"]
        .as_str()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| format!("the manifest {} has no `version`", path.display()))?
        .to_string();
    let description = v["description"].as_str().map(str::to_string);
    Ok((name, version, description))
}

/// Refuse a plugin root name that is neither copied nor skipped.
fn check_root(dir: &Path) -> Result<(), String> {
    let mut names: Vec<String> = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))? {
        let e = e.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        names.push(
            e.file_name()
                .into_string()
                .map_err(|_| format!("a root name of {} is not UTF-8", dir.display()))?,
        );
    }
    names.sort();
    for name in names {
        let dot_skipped = name.starts_with('.') && name != ".mcp.json" && name != ".lsp.json";
        // Only a root file named `*.md` is skipped; a directory of that name refuses like any other.
        let md_skipped = name.ends_with(".md") && {
            let path = dir.join(&name);
            let meta = std::fs::symlink_metadata(&path)
                .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
            !meta.is_dir()
        };
        if COPIED.contains(&name.as_str())
            || SKIPPED.contains(&name.as_str())
            || dot_skipped
            || md_skipped
        {
            continue;
        }
        return fail(format!(
            "plugin {} holds the root name {name:?}, which a seat plugin may not carry",
            dir.display()
        ));
    }
    Ok(())
}

/// Build `<launch>/plugins/<name>` for each source directory, delivering only `declared` skills.
///
/// Refuses (naming the cause) a skill name with `*`, a declared skill that no plugin holds, a
/// declared skill whose `SKILL.md` frontmatter has a `hooks` key, a manifest that declares
/// `mcpServers`, `hooks` or `monitors`, a root name outside the allow-list, and a symlink anywhere
/// in the copied tree.
pub fn build_plugins(
    sources: &[PathBuf],
    declared: &[String],
    launch: &Path,
) -> Result<Delivered, String> {
    for s in declared {
        if s.contains('*') {
            return fail(format!(
                "skill {s:?} holds `*`: a Claude Code seat declares skills by exact name"
            ));
        }
    }
    let mut delivered = Delivered::default();
    let mut found: Vec<&String> = Vec::new();
    for src in sources {
        let (name, version, description) = manifest_of(src)?;
        check_root(src)?;
        let out = launch.join("plugins").join(&name);
        if out.exists() {
            return fail(format!(
                "two plugins are named {name:?}: {} is built already",
                out.display()
            ));
        }
        std::fs::create_dir_all(out.join(".claude-plugin"))
            .map_err(|e| format!("cannot make {}: {e}", out.display()))?;
        let mut manifest = json!({"name": name, "version": version});
        if let Some(d) = description {
            manifest["description"] = json!(d);
        }
        std::fs::write(
            out.join(".claude-plugin/plugin.json"),
            serde_json::to_string_pretty(&manifest).unwrap() + "\n",
        )
        .map_err(|e| format!("cannot write the manifest of {name}: {e}"))?;
        // The declared skills this plugin holds, each checked before the copy.
        let mut mine: Vec<String> = Vec::new();
        for skill in declared {
            let md = src.join("skills").join(skill).join("SKILL.md");
            if md.is_file() {
                let text = std::fs::read_to_string(&md)
                    .map_err(|e| format!("cannot read {}: {e}", md.display()))?;
                if has_hooks_key(&text) {
                    return fail(format!(
                        "skill {skill:?} of plugin {name} has a `hooks` key in its frontmatter"
                    ));
                }
                mine.push(skill.clone());
            }
        }
        for root in COPIED {
            let from = src.join(root);
            if std::fs::symlink_metadata(&from).is_err() {
                continue;
            }
            let skills_dir = src.join("skills");
            let keep: Vec<PathBuf> = mine
                .iter()
                .map(|s| skills_dir.join(s).join("SKILL.md"))
                .collect();
            let drop = move |p: &Path| {
                p.file_name().is_some_and(|n| n == "SKILL.md")
                    && p.starts_with(&skills_dir)
                    && p.parent().and_then(Path::parent) == Some(skills_dir.as_path())
                    && !keep.iter().any(|k| k == p)
            };
            copy_tree(&from, &out.join(root), &drop)?;
        }
        for s in &mine {
            delivered.skills.push(format!("{name}:{s}"));
        }
        let sha256 = dir_hash(&out)?;
        delivered.plugins.push(DeliveredPlugin {
            name,
            version,
            source: src.display().to_string(),
            sha256,
        });
        found.extend(declared.iter().filter(|s| mine.contains(s)));
    }
    for s in declared {
        if !found.contains(&s) {
            return fail(format!(
                "the declared skill {s:?} is in no plugin of the launch"
            ));
        }
    }
    Ok(delivered)
}
