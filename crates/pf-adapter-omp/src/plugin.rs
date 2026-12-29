//! Finding a plugin by name and version. It reads directories only and makes no prompt.

use std::path::{Path, PathBuf};

use pf_engine::port::agent::{AgentError, ResolvedPlugin};

use crate::version::version_at_least;

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}

pub(crate) fn manifest_version(dir: &Path) -> Option<String> {
    for rel in [".claude-plugin/plugin.json", "package.json", "plugin.json"] {
        let Ok(text) = std::fs::read_to_string(dir.join(rel)) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(ver) = v.get("version").and_then(|x| x.as_str()) {
            return Some(ver.to_string());
        }
    }
    None
}

/// Candidates under one root. A plugin is `<root>/<name>`, `<root>/<name>/<version>` or
/// `<root>/<marketplace>/<name>/<version>`.
fn candidates(root: &Path, name: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut add_name_dir = |dir: PathBuf| {
        if let Some(v) = manifest_version(&dir) {
            out.push((v, dir.clone()));
        }
        for sub in subdirs(&dir) {
            let v = manifest_version(&sub).or_else(|| {
                sub.file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| n.chars().next().is_some_and(|c| c.is_ascii_digit()))
                    .map(str::to_string)
            });
            if let Some(v) = v {
                out.push((v, sub));
            }
        }
    };
    let direct = root.join(name);
    if direct.is_dir() {
        add_name_dir(direct);
    }
    for market in subdirs(root) {
        let nested = market.join(name);
        if nested.is_dir() {
            add_name_dir(nested);
        }
    }
    out
}

/// The highest version of `name` under the roots that is at least `min_version`.
pub fn resolve(
    roots: &[PathBuf],
    name: &str,
    min_version: &str,
) -> Result<ResolvedPlugin, AgentError> {
    let mut best: Option<(String, PathBuf)> = None;
    let mut found_lower: Option<String> = None;
    for root in roots {
        for (version, path) in candidates(root, name) {
            if !version_at_least(&version, min_version) {
                found_lower = Some(version);
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|(b, _)| version_at_least(&version, b))
            {
                best = Some((version, path));
            }
        }
    }
    match (best, found_lower) {
        (Some((version, path)), _) => Ok(ResolvedPlugin {
            name: name.to_string(),
            version,
            path: path.display().to_string(),
        }),
        (None, Some(v)) => Err(AgentError::Refused(format!(
            "plugin {name} is at version {v}, below the minimum {min_version}"
        ))),
        (None, None) => Err(AgentError::Refused(format!(
            "plugin {name} was not found in any plugin directory"
        ))),
    }
}

/// The hash of a directory by `pf_workflow::pin`'s rule: the SHA-256 of the manifest of
/// `<rel>\0<hash of the entry>\n` lines in sorted order. A file is hashed by its bytes and a
/// symlink by the text `link:<target>`. A test checks this function against `pin_dir`.
pub fn dir_hash(dir: &Path) -> Result<String, String> {
    let mut entries = std::collections::BTreeMap::new();
    collect(dir, "", &mut entries)?;
    let mut manifest = Vec::new();
    for (rel, hash) in &entries {
        manifest.extend_from_slice(rel.as_bytes());
        manifest.push(0);
        manifest.extend_from_slice(hash.as_bytes());
        manifest.push(b'\n');
    }
    Ok(pf_engine::claim::sha256_hex(&manifest))
}

fn collect(
    dir: &Path,
    rel: &str,
    out: &mut std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let fail = |p: &Path, e: &dyn std::fmt::Display| format!("cannot read {}: {e}", p.display());
    for entry in std::fs::read_dir(dir).map_err(|e| fail(dir, &e))? {
        let name = entry.map_err(|e| fail(dir, &e))?.file_name();
        let name = name
            .into_string()
            .map_err(|_| format!("a name under {} is not UTF-8", dir.display()))?;
        let path = dir.join(&name);
        let rel_path = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let meta = std::fs::symlink_metadata(&path).map_err(|e| fail(&path, &e))?;
        if meta.is_dir() {
            collect(&path, &rel_path, out)?;
        } else if meta.file_type().is_symlink() {
            let target = std::fs::read_link(&path).map_err(|e| fail(&path, &e))?;
            out.insert(
                rel_path,
                pf_engine::claim::sha256_hex(format!("link:{}", target.display()).as_bytes()),
            );
        } else if meta.is_file() {
            let bytes = std::fs::read(&path).map_err(|e| fail(&path, &e))?;
            out.insert(rel_path, pf_engine::claim::sha256_hex(&bytes));
        } else {
            return Err(format!(
                "{} is neither a file, a directory nor a symlink",
                path.display()
            ));
        }
    }
    Ok(())
}

/// What an OMP launch delivers, for the launch record: each plugin directory as passed with its
/// name (the directory name), its manifest version, its path and its hash, and the `skills`
/// setting's entries as given.
pub fn delivered(plugins: &[String], skills: &[String]) -> Result<serde_json::Value, AgentError> {
    let mut list = Vec::new();
    for p in plugins {
        let dir = PathBuf::from(p);
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| p.clone());
        let sha256 = dir_hash(&dir).map_err(AgentError::Refused)?;
        list.push(serde_json::json!({
            "name": name,
            "version": manifest_version(&dir).unwrap_or_else(|| "unknown".to_string()),
            "source": p,
            "sha256": sha256,
        }));
    }
    Ok(serde_json::json!({"plugins": list, "skills": skills}))
}
