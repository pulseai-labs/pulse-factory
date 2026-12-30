//! The qualification recorder of the Claude Code seat (`r2.s4.w3`, Approach 0.5): the five direct
//! cases, run against the managed copy of CLI 2.1.319 with raw stream-json lines, not through the
//! adapter. The test is `#[ignore]`d and returns at once unless `PF_REAL_CLAUDE=1`.
//!
//! Every real process is reserved from the probe budget (`pf_adapter_claude::probe`) before it
//! starts, and the test starts nothing unless the counter reads 31 (or `PF_W3_RERUN_FROM`, which a
//! rerun ruling gives). Run it by hand, once, from the worktree root:
//!
//! `nice -n 10 ionice -c3 cargo build -p pf-adapter-claude --bins && PF_REAL_CLAUDE=1 setsid -w nice -n 10 ionice -c3 cargo test -p pulse-factory --test real_probe_seat -- --ignored --nocapture --test-threads=1 --exact w3_direct_cases </dev/null`
//!
//! `PF_W3_CASES` (a comma-separated list of case numbers) limits a rerun to the named cases: each
//! starts once, in the driver's order, with no case 8 order gate and no retry, and a miss is a
//! `STOP`. With it unset, the run is the one above.
//!
//! It prints `FINDING case_<n>.<key>: <value>` lines, writes a fixture for each passed case to
//! `crates/pf-adapter-claude/fixtures/seat/`, and panics with `STOP` when a case disproves its
//! claim or a miss has no retry left. Without `--ignored`, `cargo test` runs no case.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use pf_adapter_claude::{pinned, probe};

mod seat_probe;

use seat_probe::{REAL_BOUNDS, Setup, Verdict};

fn share_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("PF_SHARE_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").expect("HOME is set");
    PathBuf::from(home).join(".local/share/pulse-factory")
}

/// The managed copy: `<share_dir>/claude/<version>/claude`. Never a `claude` on `PATH`. Its size
/// and its `--version` are checked against the pin before any start.
fn managed_bin() -> PathBuf {
    let bin = share_dir()
        .join("claude")
        .join(pinned::CLI_VERSION)
        .join("claude");
    let plat = pinned::host_platform().expect("this host has a pinned platform");
    let pin = pinned::PLATFORMS
        .iter()
        .find(|p| p.platform == plat)
        .expect("a pin for this platform");
    let size = std::fs::metadata(&bin)
        .unwrap_or_else(|e| panic!("the managed copy {} is missing: {e}", bin.display()))
        .len();
    assert_eq!(size, pin.size, "the managed copy has the wrong size");
    let out = Command::new(&bin)
        .arg("--version")
        .output()
        .expect("run --version");
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert_eq!(v, format!("{} (Claude Code)", pinned::CLI_VERSION));
    bin
}

fn today() -> String {
    let out = Command::new("date")
        .args(["-u", "+%Y-%m-%d"])
        .output()
        .expect("run date");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn target_bin(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let bin = exe.parent().unwrap().parent().unwrap().join(name);
    assert!(
        bin.is_file(),
        "{} is missing: run `cargo build -p pf-adapter-claude --bins` first",
        bin.display()
    );
    bin
}

#[test]
#[ignore = "spends real turns; runs only with PF_REAL_CLAUDE=1"]
fn w3_direct_cases() {
    if !probe::enabled() {
        println!("PF_REAL_CLAUDE is not 1: nothing was started");
        return;
    }
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../..");
    let setup = Setup {
        claude: managed_bin(),
        stand_in: target_bin("pf-seat-stand-in"),
        pulse_factory: PathBuf::from(env!("CARGO_BIN_EXE_pulse-factory")),
        briefs_src: root.join("workflows/ossify-spine/briefs"),
        workflow: root.join("workflows/ossify-spine/workflow.yaml"),
        inherited: std::env::vars().collect::<BTreeMap<_, _>>(),
        bounds: REAL_BOUNDS,
        fixtures: Some(manifest.join("../pf-adapter-claude/fixtures/seat")),
        recorded: today(),
    };
    let run =
        seat_probe::run_cases(&setup).unwrap_or_else(|e| panic!("nothing more was played: {e}"));
    for p in &run.played {
        println!(
            "case {} start {}: {}",
            p.case,
            p.attempt,
            match &p.verdict {
                Verdict::Pass => "pass".to_string(),
                Verdict::Miss(why) => format!("miss: {why}"),
                Verdict::Stop(why) => format!("STOP: {why}"),
            }
        );
    }
    println!(
        "the probe counter reads {}",
        probe::used().map_or_else(|e| e, |n| n.to_string())
    );
    if let Some(stop) = run.stop {
        panic!("{stop}");
    }
}

/// Rewrites one case's fixture from the raw recording that a refused fixture left behind (the
/// recorder keeps the temp directory and prints its path). It starts no process and counts nothing:
/// `PF_RESCRUB_SEAT=<kept temp directory> PF_RESCRUB_CASE=<n>`.
#[test]
#[ignore = "rewrites one fixture from a kept raw recording; runs only with PF_RESCRUB_SEAT=<dir>"]
fn rescrub_one_seat_fixture() {
    let Some(kept) = std::env::var_os("PF_RESCRUB_SEAT") else {
        println!("PF_RESCRUB_SEAT is not set: nothing was written");
        return;
    };
    let case: u32 = std::env::var("PF_RESCRUB_CASE")
        .expect("PF_RESCRUB_CASE names the case")
        .parse()
        .expect("PF_RESCRUB_CASE is a case number");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pf-adapter-claude/fixtures/seat");
    let n = seat_probe::rescrub_from_raw(Path::new(&kept), case, &fixtures, &today())
        .unwrap_or_else(|e| panic!("{e}"));
    println!("FINDING case_{case:02}.fixture: {n} body lines written (from the raw recording)");
}
