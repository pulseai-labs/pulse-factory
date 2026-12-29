//! AC-12 and AC-13: the plugin copy of a Claude Code seat (Q8). Synthetic trees show what the build
//! copies, what it drops and what it refuses; `ossify_tree_builds` (`#[ignore]`) builds the real
//! ossify tree that `PF_OSSIFY_TREE` names.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use pf_adapter_claude::seat::plugins::{Delivered, build_plugins, dir_hash};
use serde_json::{Value, json};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A plugin `name` 1.2.3 with skills `run-spine` and `close`, a `bin/tool` (mode 755), `lib/x.sh`,
/// and files the build must not copy.
fn plugin(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    write(
        &dir.join(".claude-plugin/plugin.json"),
        &json!({"name": name, "version": "1.2.3", "description": "d", "extra": "x"}).to_string(),
    );
    write(
        &dir.join("skills/run-spine/SKILL.md"),
        "---\nname: run-spine\ndescription: x\n---\nbody\n",
    );
    write(&dir.join("skills/run-spine/references/a.md"), "a\n");
    write(
        &dir.join("skills/close/SKILL.md"),
        "---\nname: close\ndescription: x\n---\nbody\n",
    );
    write(&dir.join("skills/close/references/b.md"), "b\n");
    write(
        &dir.join("skills/other/SKILL.md"),
        "---\nname: other\ndescription: x\n---\nbody\n",
    );
    write(&dir.join("skills/other/references/c.md"), "c\n");
    write(&dir.join("bin/tool"), "#!/bin/sh\necho t\n");
    std::fs::set_permissions(dir.join("bin/tool"), std::fs::Permissions::from_mode(0o755)).unwrap();
    write(&dir.join("lib/x.sh"), "x\n");
    write(&dir.join("agents/a.md"), "agent\n");
    write(&dir.join("commands/c.md"), "command\n");
    write(&dir.join("omp/o.txt"), "omp\n");
    write(&dir.join("tests/t.sh"), "test\n");
    write(&dir.join("README.md"), "readme\n");
    write(&dir.join(".in_use/x"), "marker\n");
    dir
}

fn declared(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn files_under(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        for n in names {
            let p = dir.join(&n);
            let r = if rel.is_empty() {
                n
            } else {
                format!("{rel}/{n}")
            };
            if p.is_dir() {
                walk(&p, &r, out);
            } else {
                out.push(r);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out
}

#[test]
fn the_built_copy_holds_only_what_the_allow_list_names() {
    let t = tempfile::tempdir().unwrap();
    let src = plugin(&t.path().join("src"), "ossify");
    let launch = t.path().join("launch");
    let got = build_plugins(
        std::slice::from_ref(&src),
        &declared(&["run-spine", "close"]),
        &launch,
    )
    .unwrap();
    let built = launch.join("plugins/ossify");
    assert_eq!(
        files_under(&built),
        [
            ".claude-plugin/plugin.json",
            "bin/tool",
            "lib/x.sh",
            "skills/close/SKILL.md",
            "skills/close/references/b.md",
            "skills/other/references/c.md",
            "skills/run-spine/SKILL.md",
            "skills/run-spine/references/a.md",
        ],
        "the undeclared skill's SKILL.md is absent and its other files stay"
    );
    // The manifest holds name, version and description only: no component path, no `extra`.
    let m: Value = serde_json::from_str(
        &std::fs::read_to_string(built.join(".claude-plugin/plugin.json")).unwrap(),
    )
    .unwrap();
    let mut keys: Vec<&str> = m.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["description", "name", "version"]);
    // `bin/` keeps its mode.
    let mode = std::fs::metadata(built.join("bin/tool"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o755);
    // What was delivered.
    assert_eq!(got.skills, ["ossify:run-spine", "ossify:close"]);
    assert_eq!(got.plugins.len(), 1);
    assert_eq!(got.plugins[0].name, "ossify");
    assert_eq!(got.plugins[0].version, "1.2.3");
    assert_eq!(got.plugins[0].source, src.display().to_string());
    // The record's shape.
    let j = got.to_json();
    assert_eq!(j["plugins"][0]["name"], "ossify");
    assert_eq!(j["skills"][1], "ossify:close");
}

#[test]
fn the_hash_is_the_rule_of_pin_dir() {
    let t = tempfile::tempdir().unwrap();
    let src = plugin(&t.path().join("src"), "ossify");
    let launch = t.path().join("launch");
    let got = build_plugins(&[src], &declared(&["run-spine"]), &launch).unwrap();
    let built = launch.join("plugins/ossify");
    let pinned = pf_workflow::pin::pin_dir("ossify", "1.2.3", None, &built).unwrap();
    assert_eq!(got.plugins[0].sha256, pinned.content);
    assert_eq!(dir_hash(&built).unwrap(), pinned.content);
    // A second tree, another shape: an empty `lib/` file and a nested binary.
    write(&built.join("lib/empty"), "");
    write(&built.join("bin/sub/deep"), "deep\n");
    let again = pf_workflow::pin::pin_dir("ossify", "1.2.3", None, &built).unwrap();
    assert_eq!(dir_hash(&built).unwrap(), again.content);
}

#[test]
fn a_root_name_outside_the_allow_list_refuses_by_name() {
    for (what, rel) in [
        ("monitors", "monitors/monitors.json"),
        ("hooks", "hooks/hooks.json"),
        ("themes", "themes/t.json"),
        ("workflows", "workflows/w.yaml"),
        ("output-styles", "output-styles/s.md"),
        (".mcp.json", ".mcp.json"),
        (".lsp.json", ".lsp.json"),
        ("settings.json", "settings.json"),
        ("mystery", "mystery/x"),
    ] {
        let t = tempfile::tempdir().unwrap();
        let src = plugin(&t.path().join("src"), "ossify");
        write(&src.join(rel), "{}\n");
        let err = build_plugins(&[src], &declared(&["run-spine"]), &t.path().join("launch"))
            .expect_err(what);
        assert!(err.contains(&format!("{what:?}")), "{what}: {err}");
    }
}

#[test]
fn a_manifest_that_declares_a_component_refuses() {
    for key in ["mcpServers", "hooks", "monitors"] {
        let t = tempfile::tempdir().unwrap();
        let src = plugin(&t.path().join("src"), "ossify");
        write(
            &src.join(".claude-plugin/plugin.json"),
            &json!({"name": "ossify", "version": "1.2.3", key: {}}).to_string(),
        );
        let err = build_plugins(&[src], &declared(&["run-spine"]), &t.path().join("launch"))
            .expect_err(key);
        assert!(err.contains(key), "{key}: {err}");
    }
}

#[test]
fn a_bad_skill_declaration_or_tree_refuses() {
    let t = tempfile::tempdir().unwrap();
    // A declared skill with `hooks` in its frontmatter.
    let src = plugin(&t.path().join("a"), "ossify");
    write(
        &src.join("skills/run-spine/SKILL.md"),
        "---\nname: run-spine\nhooks:\n  PreToolUse: x\n---\nbody\n",
    );
    let err = build_plugins(
        std::slice::from_ref(&src),
        &declared(&["run-spine"]),
        &t.path().join("la"),
    )
    .unwrap_err();
    assert!(err.contains("hooks") && err.contains("run-spine"), "{err}");
    // An undeclared skill with `hooks` is not read: it is dropped.
    assert!(build_plugins(&[src], &declared(&["close"]), &t.path().join("lb")).is_ok());
    // A declared skill that no plugin holds.
    let src = plugin(&t.path().join("c"), "ossify");
    let err = build_plugins(
        std::slice::from_ref(&src),
        &declared(&["run-spine", "missing"]),
        &t.path().join("lc"),
    )
    .unwrap_err();
    assert!(err.contains("missing"), "{err}");
    // A name with `*`.
    let err = build_plugins(
        std::slice::from_ref(&src),
        &declared(&["run-*"]),
        &t.path().join("ld"),
    )
    .unwrap_err();
    assert!(err.contains("run-*"), "{err}");
    // A symlink in a copied tree, by path.
    std::os::unix::fs::symlink("/etc/hosts", src.join("lib/link")).unwrap();
    let err = build_plugins(&[src], &declared(&["run-spine"]), &t.path().join("le")).unwrap_err();
    assert!(err.contains("lib/link") && err.contains("symlink"), "{err}");
}

#[test]
fn a_hooks_key_refuses_in_every_yaml_spelling() {
    // Each of these is the key `hooks` at the top level of the frontmatter.
    for key_line in [
        "hooks:",
        "hooks :",
        "hooks:   ",
        "\"hooks\":",
        "'hooks':",
        "\"hooks\" :",
        "hooks",
    ] {
        let t = tempfile::tempdir().unwrap();
        let src = plugin(&t.path().join("a"), "ossify");
        write(
            &src.join("skills/run-spine/SKILL.md"),
            &format!("---\nname: run-spine\n{key_line}\n  PreToolUse: x\n---\nbody\n"),
        );
        let err = build_plugins(&[src], &declared(&["run-spine"]), &t.path().join("l"))
            .expect_err(key_line);
        assert!(
            err.contains("hooks") && err.contains("run-spine"),
            "{key_line}: {err}"
        );
    }
    // These are not the key: another key, a value, a nested key.
    for ok_line in [
        "hookshot: x",
        "\"hooksx\": x",
        "description: see hooks: in the docs",
        "metadata:\n  hooks: y",
    ] {
        let t = tempfile::tempdir().unwrap();
        let src = plugin(&t.path().join("a"), "ossify");
        write(
            &src.join("skills/run-spine/SKILL.md"),
            &format!("---\nname: run-spine\n{ok_line}\n---\nbody\n"),
        );
        build_plugins(&[src], &declared(&["run-spine"]), &t.path().join("l"))
            .unwrap_or_else(|e| panic!("{ok_line}: {e}"));
    }
}

#[test]
fn only_a_root_file_named_md_is_skipped_never_a_directory() {
    // A root directory whose name ends in `.md` is not a root FILE: it refuses by name.
    let t = tempfile::tempdir().unwrap();
    let src = plugin(&t.path().join("a"), "ossify");
    write(&src.join("hooks.md/x"), "{}\n");
    let err = build_plugins(&[src], &declared(&["run-spine"]), &t.path().join("l")).unwrap_err();
    assert!(err.contains("\"hooks.md\""), "{err}");
    // A root file whose name ends in `.md` is skipped, and is not copied.
    let t = tempfile::tempdir().unwrap();
    let src = plugin(&t.path().join("a"), "ossify");
    write(&src.join("NOTES.md"), "notes\n");
    build_plugins(&[src], &declared(&["run-spine"]), &t.path().join("l")).unwrap();
    assert!(!t.path().join("l/plugins/ossify/NOTES.md").exists());
}

/// The root names of ossify 1.45.17, with stub contents: `.in_use` is a dot name and is not
/// copied, so the tree builds.
#[test]
fn a_tree_with_ossify_1_45_17s_root_names_builds() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("ossify");
    write(
        &src.join(".claude-plugin/plugin.json"),
        &json!({"name": "ossify", "version": "1.45.17", "description": "d"}).to_string(),
    );
    write(&src.join(".codex-plugin/plugin.json"), "{}\n");
    write(&src.join(".in_use/marker"), "x\n");
    for md in ["CHANGELOG.md", "README.md"] {
        write(&src.join(md), "text\n");
    }
    write(&src.join("agents/a.md"), "a\n");
    write(&src.join("bin/oss"), "#!/bin/sh\n");
    write(&src.join("commands/c.md"), "c\n");
    write(&src.join("lib/l.sh"), "l\n");
    write(&src.join("omp/o"), "o\n");
    write(&src.join("tests/t"), "t\n");
    for s in ["run-spine", "work-item", "close"] {
        write(
            &src.join(format!("skills/{s}/SKILL.md")),
            &format!("---\nname: {s}\ndescription: d\n---\n"),
        );
    }
    let got = build_plugins(
        &[src],
        &declared(&["run-spine", "work-item", "close"]),
        &t.path().join("launch"),
    )
    .unwrap();
    assert_eq!(
        got.skills,
        ["ossify:run-spine", "ossify:work-item", "ossify:close"]
    );
    assert!(!t.path().join("launch/plugins/ossify/.in_use").exists());
}

#[test]
fn two_plugins_deliver_each_its_own_declared_skills() {
    let t = tempfile::tempdir().unwrap();
    let a = plugin(&t.path().join("src"), "ossify");
    let b = plugin(&t.path().join("src"), "other-plugin");
    let got: Delivered =
        build_plugins(&[a, b], &declared(&["close"]), &t.path().join("launch")).unwrap();
    assert_eq!(got.skills, ["ossify:close", "other-plugin:close"]);
    assert_eq!(got.plugins.len(), 2);
}

/// AC-13: builds the tree that `PF_OSSIFY_TREE` names with the declared skills `run-spine`,
/// `work-item` and `close`. It panics when the variable is unset or names no directory.
#[test]
#[ignore = "reads the installed ossify tree; runs only with PF_OSSIFY_TREE=<dir>"]
fn ossify_tree_builds() {
    let tree = std::env::var("PF_OSSIFY_TREE").expect("PF_OSSIFY_TREE names the ossify tree");
    let tree = PathBuf::from(tree);
    assert!(
        tree.is_dir(),
        "PF_OSSIFY_TREE {} is not a directory",
        tree.display()
    );
    let t = tempfile::tempdir().unwrap();
    let got = build_plugins(
        &[tree],
        &declared(&["run-spine", "work-item", "close"]),
        &t.path().join("launch"),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got.skills.len(), 3, "{:?}", got.skills);
    assert_eq!(got.plugins.len(), 1);
    assert!(!got.plugins[0].sha256.is_empty());
}
