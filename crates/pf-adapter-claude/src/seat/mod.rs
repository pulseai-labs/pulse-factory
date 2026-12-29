//! `ClaudeSeat`: the agent port over a managed copy of Claude Code's CLI, headless on
//! `stream-json` in a session host (ADR-0011's amendment of 2026-11-16, ADR-0014).
//!
//! - [`build`] holds the pure builders of the launch: the command line, the settings and MCP files,
//!   the environment and the briefs.
//! - [`plugins`] builds the plugin copy of a seat from an allow-list (Q8).
//! - [`session`] is the adapter: launch, the session, `deliver`, `rebind` and the push watch.
//! - [`init`] checks a session's `init` event against what the launch built (G12).

pub mod build;
pub mod init;
pub mod plugins;
pub mod session;

pub use build::{SEAT_TOOLS, SeatEnv};
pub use session::{ClaudeSeat, ClockMs, SeatConfig};
