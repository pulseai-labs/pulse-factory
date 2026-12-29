//! `pf-adapter-claude`: the chat and agent adapters for Claude Code. It drives a managed copy of Anthropic's
//! official CLI binary, pinned by version and SHA-256, headless over `stream-json`, on the
//! operator's subscription login (ADR-0014).
//!
//! - [`ClaudeChat`] implements the chat port of `pf-engine`.
//! - [`ClaudeSeat`] implements the agent port: a workflow role runs as a Claude Code seat on a
//!   session host, with only the skills its stage declares.
//! - `pf-claude-replay` (a binary of this crate) stands in for the CLI and plays a recorded fixture
//!   back, so tests and demos run the real adapter with no tokens and no network.
//! - [`probe`] is the budget of real processes, for the marked qualification tests.
//!
//! The contracts: `docs/contracts/chat-adapter.md` and, for seats, `docs/contracts/agent-adapter.md`
//! ("Claude Code seats").

mod chat;
pub mod decode;
pub mod launch;
pub mod pinned;
pub mod probe;
pub mod runtime;
pub mod scrub;
pub mod seat;
pub mod sha256;
pub mod version;

pub use chat::{CLAUDE_CODE_RUNTIME, ClaudeChat, ClaudeConfig};
pub use seat::{ClaudeSeat, SeatConfig};
