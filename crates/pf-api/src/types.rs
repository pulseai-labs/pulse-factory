//! The wire types of the API and of the verbs that the controller shares with the CLI (ADR-0004,
//! ADR-0012). Each type derives `Serialize`, `Deserialize` and `ts_rs::TS`: the clients take their
//! types from the generated files in `apps/api-client/src/gen/`, and a test fails when those drift.
//!
//! The project shapes moved here from the controller with the same JSON. The controller imports them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The `schema_version` of every answer (ADR-0004).
pub const SCHEMA_VERSION: u32 = 1;

// ------------------------------------------------------------------ projects

/// The arguments of `project_add`. `root` is an absolute path. The controller makes it canonical.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectAddArgs {
    pub root: String,
    /// The default is the last component of the canonical root.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub name: Option<String>,
    /// Run `git init` in the root before the project is added (`r1.s5.w5`). The default is false.
    /// The root must be under the server's home folder and must not be in a repository.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub git_init: Option<bool>,
    pub command_id: String,
}

/// The arguments of `project_remove`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectRemoveArgs {
    pub id: String,
    /// End the project's live chat sessions first (`r1.s5.w5`). The default is false: a live session
    /// then refuses the remove, as the store's rule says.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub end_sessions: Option<bool>,
    pub command_id: String,
}

/// What a project is (ADR-0015): a git repository's main worktree, or a plain folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(rename_all = "lowercase")]
pub enum ProjectKind {
    Git,
    Folder,
}

/// One project, as every verb shows it.
///
/// `kind` is null only for a project that was added before the kind existed and that the
/// controller could not detect at its start. `kind_error` is then the cause, from a fresh detection
/// at list time, and it is null otherwise. `remote_key` is `host/path` of the git remote, for a
/// `git` project with one: never a URL, because a URL can hold a token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectRecord {
    pub id: String,
    pub name: String,
    pub root: String,
    pub created_at: String,
    pub removed_at: Option<String>,
    pub kind: Option<ProjectKind>,
    pub remote_key: Option<String>,
    pub kind_error: Option<String>,
}

/// The answer of `project_add` and `project_remove`. `replayed` is true when the command ID was
/// admitted before with the same content: the project is the first record's. `ended` is in the answer
/// of a `project_remove` that had `end_sessions`: the sessions that command ended, in session order
/// (a replay names the same ones). It is absent from every other answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectChanged {
    pub schema_version: u32,
    pub replayed: bool,
    pub project: ProjectRecord,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub ended: Option<Vec<String>>,
}

/// The answer of `project_list`: the live projects, in creation order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ProjectList {
    pub schema_version: u32,
    pub projects: Vec<ProjectRecord>,
}

/// The arguments of `folder_list` (`r1.s5.w5`). No path means the home folder. A path is absolute and
/// is the home folder or lies under it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FolderListArgs {
    #[serde(default)]
    #[ts(optional = nullable)]
    pub path: Option<String>,
}

/// One folder of a listing. `path` is canonical: for a symlink it is the target. `git` is true when the
/// folder has a `.git`, and `branch` is its branch, or null for a detached HEAD or a git failure.
/// `project_id` is the live project whose root is this folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    pub git: bool,
    pub branch: Option<String>,
    pub project_id: Option<String>,
}

/// The answer of `folder_list`: the folders of one path inside the home folder, sorted by name, at most
/// 500. `parent` is null at the home folder. `repo` is the top level of the repository that holds the
/// listed path, or null. A file is never listed and never opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FolderList {
    pub schema_version: u32,
    pub home: String,
    pub path: String,
    pub parent: Option<String>,
    pub repo: Option<String>,
    pub entries: Vec<FolderEntry>,
    pub truncated: bool,
}

// ------------------------------------------------------------------ devices and pairing

/// One device, as `device list` and the API show it. The record never holds the token or its hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceRecord {
    pub id: String,
    pub name: String,
    pub paired_at: String,
    pub last_seen_at: Option<String>,
    pub last_peer: Option<String>,
    pub revoked_at: Option<String>,
}

/// The body of `POST /v1/pair`: the pairing code and a name for the device (1 to 64 characters).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PairRequest {
    pub code: String,
    pub device_name: String,
}

/// The answer of `POST /v1/pair`. The token is 64 hex digits, and it appears here once and nowhere
/// else. The server keeps only its SHA-256.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PairResult {
    pub schema_version: u32,
    pub device: DeviceRecord,
    pub token: String,
}

/// The server an answer comes from: the SHA-256 of the key pinned at pairing, and the server's
/// name. The id is public: any TLS peer sees the key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ServerRef {
    /// The SPKI SHA-256 as 64 hex digits. `None` with the API off.
    pub id: Option<String>,
    pub name: String,
}

/// The answer of `GET /v1/status`. `key_spki_sha256` is 64 hex digits. `device` is the calling
/// device. A host fills the first three fields and the router fills the device. `server` is absent
/// from an answer of an older server, so a client still parses it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ApiStatus {
    pub schema_version: u32,
    pub version: String,
    pub key_spki_sha256: String,
    pub device: Option<DeviceRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub server: Option<ServerRef>,
    /// The controller's operating system as its config holds it (`linux`, `macos`, ...). Left out by
    /// a server that does not send it. The app reads it to say that a server that does not run Linux
    /// settles nothing below the line yet (`r2.s3.w5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub os: Option<String>,
}

/// The body of every error answer of the API. It never holds a token, a code or a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ApiError {
    pub error: String,
    /// Why a device verb refused, as one word of the closed list `host::REFUSALS` (`r1.s4.w1`). Only
    /// a 422 of a device verb carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub refusal: Option<String>,
}

/// The arguments of `device_revoke`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceRevokeArgs {
    pub id: String,
    pub command_id: String,
}

/// The answer of `device_revoke`. `replayed` is true when the command ID was admitted before with
/// the same content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceRevoked {
    pub schema_version: u32,
    pub replayed: bool,
    pub device: DeviceRecord,
}

/// The answer of `device_list`: live devices first, each group in pairing order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceList {
    pub schema_version: u32,
    pub devices: Vec<DeviceRecord>,
}

/// The answer of `device_pair`: one copyable code and the time it stops working.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DevicePairing {
    pub schema_version: u32,
    pub code: String,
    pub expires_at: String,
}

// ------------------------------------------------------------------ the clear grant

/// One row of a project's clear grant, as `grant list` shows it (ADR-0005, amended). A revoke ends a
/// generation, and the next grant takes the next one. `live` is true for the one row of a live
/// project that has no revoke: a removed project's row is never live.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClearGrant {
    pub project_id: String,
    pub agent_id: String,
    #[ts(type = "number")]
    pub generation: u64,
    pub granted_by: String,
    pub granted_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub revoked_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub revoked_at: Option<String>,
    pub live: bool,
}

/// The answer of `grant_list`: every row asked for, by project, and in a project newest generation
/// first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GrantList {
    pub schema_version: u32,
    pub grants: Vec<ClearGrant>,
}

/// The answer of `grant_clear` and `grant_revoke`: the row the command wrote. `replayed` is true when
/// the command ID was admitted before with the same content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GrantChanged {
    pub schema_version: u32,
    pub replayed: bool,
    pub grant: ClearGrant,
}

// ------------------------------------------------------------------ the listener's state

/// Where the listener stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(rename_all = "lowercase")]
pub enum ListenState {
    /// No address is set. No key was made.
    Off,
    /// The listener is bound and serves.
    Listening,
    /// The address is not on this host yet (Tailscale may start after the controller). The
    /// controller tries again every 5 seconds.
    Waiting,
    /// The bind failed for another reason, or the key could not be made. The controller does not
    /// try again, and it keeps serving the socket.
    Failed,
}

/// The answer of `api_status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ApiState {
    pub schema_version: u32,
    pub state: ListenState,
    pub listen: Option<String>,
    pub key_spki_sha256: Option<String>,
    /// Why the state is `failed`: one line that names no token, code or key.
    pub error: Option<String>,
}

// ------------------------------------------------------------------ chat sessions (r1.s3.w3)

/// What a live chat session is doing. The same three words as the store's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ChatState {
    Working,
    NeedsYou,
    Idle,
}

/// A session's summed usage: the exact sum of its turns' own usage (C8). The cost is in millionths
/// of a dollar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatUsage {
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cache_read_tokens: u64,
    #[ts(type = "number")]
    pub cache_write_tokens: u64,
    #[ts(type = "number")]
    pub cost_micros: u64,
}

/// A background task a chat started and has not seen finish.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatTaskRecord {
    pub id: String,
    pub kind: String,
    pub description: String,
    /// When the task started, as UTC text.
    pub since: String,
}

/// The live process of a chat session, and why it is held. `releases_at` is `None` while a holder
/// (a turn, a task or a pending request) holds the process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatProcessRecord {
    pub since: String,
    pub runtime_version: String,
    /// False for an override binary: every view marks it `unqualified`.
    pub qualified: bool,
    pub turn_since: Option<String>,
    pub waiting_since: Option<String>,
    pub tasks: Vec<ChatTaskRecord>,
    pub releases_at: Option<String>,
}

/// The context gauge of a chat: tokens used, and the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatContext {
    #[ts(type = "number")]
    pub used_tokens: u64,
    #[ts(type = "number")]
    pub max_tokens: u64,
}

/// One chat session, as every verb and the stream show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatSessionRecord {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub worktree_id: String,
    pub worktree_dir: String,
    /// Read live. `None` for a folder.
    pub branch: Option<String>,
    pub detached: bool,
    pub agent_id: String,
    pub runtime: String,
    pub runtime_session_ref: Option<String>,
    pub state: ChatState,
    /// Why the session cannot resume, when it cannot (C15). The session is ended and started anew.
    pub context_lost: Option<String>,
    /// `None`: no live process.
    pub process: Option<ChatProcessRecord>,
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    /// The session's own runtime options (they start as the agent's and change per chat).
    pub runtime_options: BTreeMap<String, String>,
    /// Options set and not yet in the live process: they apply at the next open.
    pub pending_options: BTreeMap<String, String>,
    pub usage: ChatUsage,
    pub last_turn_at: Option<String>,
    /// 300 or 3600: the cache-warm timer of the last turn.
    pub cache_ttl_seconds: Option<u32>,
    pub context: Option<ChatContext>,
    pub created_at: String,
    pub updated_at: String,
    pub ended_at: Option<String>,
}

/// One option a runtime declares.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatOptionRecord {
    pub id: String,
    pub label: String,
    pub values: Vec<String>,
    pub default: String,
    pub free: bool,
    pub live: bool,
}

/// What a message sent during a turn does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MidTurnMode {
    Steer,
    NextTurn,
}

/// One chat runtime this server has: its declared options, what a mid-turn send does, and whether
/// it can open a chat now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatRuntimeRecord {
    pub id: String,
    pub options: Vec<ChatOptionRecord>,
    pub mid_turn: MidTurnMode,
    pub ready: bool,
    pub error: Option<String>,
}

/// One agent: a persona with its runtime settings. The record holds no environment value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AgentRecord {
    pub id: String,
    pub name: String,
    pub title: String,
    pub built_in: bool,
    pub colour: String,
    pub head: String,
    pub runtime: String,
    pub model: String,
    pub effort: String,
    pub permission_mode: String,
    pub skills: Vec<String>,
    pub runtime_options: BTreeMap<String, String>,
}

/// The answer of `session_list`: the server, the runtimes, the agents and the sessions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionList {
    pub schema_version: u32,
    pub server: ServerRef,
    pub runtimes: Vec<ChatRuntimeRecord>,
    pub agents: Vec<AgentRecord>,
    pub sessions: Vec<ChatSessionRecord>,
}

/// The answer of `session_send`, `session_answer`, `session_interrupt` and `session_set`. `note`
/// says why an admitted command could not act (an open that failed after the admission).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionChanged {
    pub schema_version: u32,
    pub replayed: bool,
    pub session: ChatSessionRecord,
    pub note: Option<String>,
}

/// A tool call's input or output: the text as the adapter capped it, the size before the cut, and
/// whether it was cut.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ToolTextRecord {
    pub text: String,
    #[ts(type = "number")]
    pub bytes: u64,
    pub truncated: bool,
}

/// How a request ended: the operator answered it, the process that asked is gone, or the runtime
/// withdrew it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AnswerOutcome {
    Answered,
    Lost,
    Withdrawn,
}

/// One choice of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QuestionChoiceRecord {
    pub label: String,
    pub description: String,
}

/// One question the agent asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QuestionRecord {
    pub text: String,
    pub header: String,
    pub options: Vec<QuestionChoiceRecord>,
    pub multi_select: bool,
}

/// The body of one chat item, by its kind. A redacted row shows the marks only, and a kind this
/// binary does not know shows as `unknown` with its own kind text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
// An item is built, serialised and dropped, and a store row holds its text. Only a start card carries
// a whole plan summary, and boxing it would change every construction site and match for a size that
// no one keeps.
#[allow(clippy::large_enum_variant)]
pub enum ChatItemBody {
    OperatorMessage {
        text: String,
    },
    AssistantText {
        text: String,
    },
    ToolCall {
        call_id: String,
        tool: String,
        input: Option<ToolTextRecord>,
        output: Option<ToolTextRecord>,
        is_error: bool,
        finished: bool,
    },
    ApprovalRequest {
        request_id: String,
        tool: String,
        input: Option<ToolTextRecord>,
        reason: Option<String>,
    },
    ApprovalAnswer {
        outcome: AnswerOutcome,
        reason: Option<String>,
        /// `allow` or `deny`, for an answer that the operator gave.
        decision: Option<String>,
        message: Option<String>,
    },
    QuestionRequest {
        request_id: String,
        items: Vec<QuestionRecord>,
    },
    QuestionAnswer {
        outcome: AnswerOutcome,
        reason: Option<String>,
        answers: Option<BTreeMap<String, String>>,
    },
    BackgroundTask {
        /// `started` or `finished`.
        event: String,
        task_id: String,
        task_kind: Option<String>,
        description: Option<String>,
        end: Option<String>,
        summary: Option<String>,
    },
    /// A line the controller adds: `idle_release`, `context_lost`, `exited`, `halted`,
    /// `open_failed` or `option_restart`.
    Notice {
        code: String,
        text: String,
    },
    TurnResult {
        cause: String,
        usage: ChatUsage,
        is_error: bool,
        stop: String,
        #[ts(type = "number")]
        duration_ms: u64,
        cache_ttl_seconds: Option<u32>,
    },
    /// A start card: the controller built a plan from a proposal, and nothing is armed until the
    /// operator confirms it on a paired device.
    StartCard {
        proposal: String,
        project_id: String,
        project_name: String,
        plan_sha256: String,
        summary: ArmSummary,
        params: BTreeMap<String, String>,
        ledger: String,
        plugin_roots: Vec<String>,
    },
    /// How a start card ended: armed, withdrawn or failed.
    StartResult {
        outcome: AnswerOutcome,
        result: StartResultKind,
        reason: Option<String>,
        run: Option<String>,
        device: Option<String>,
    },
    /// A redacted row: the marks only.
    Redacted {
        item_kind: String,
    },
    /// A kind this binary does not know.
    Unknown {
        item_kind: String,
    },
}

/// One item of a chat's display log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatItemRecord {
    pub session_id: String,
    #[ts(type = "number")]
    pub seq: u64,
    /// An answer item: the `seq` of the request it answers.
    #[ts(type = "number | null")]
    pub answers_seq: Option<u64>,
    pub created_at: String,
    pub redacted_at: Option<String>,
    pub body: ChatItemBody,
}

/// The answer of `session_items`: stored items after a `seq`, at most 500.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionItems {
    pub schema_version: u32,
    pub session_id: String,
    pub items: Vec<ChatItemRecord>,
}

/// One frame of the chat stream (`GET /v1/stream`), as a JSON text message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
// A frame lives for one send: it is built, serialised and dropped. Boxing the record would change
// every construction site and match, for a size that no one keeps.
#[allow(clippy::large_enum_variant)]
pub enum ChatFrame {
    /// The first frame: the server, every session, the session followed and the `seq` the stored
    /// items start after.
    Hello {
        server: ServerRef,
        sessions: Vec<ChatSessionRecord>,
        following: Option<String>,
        #[ts(type = "number")]
        after_seq: u64,
    },
    /// A session's record changed: its state, cost, holders or options.
    Session { session: ChatSessionRecord },
    /// One stored item, in `seq` order.
    Item { item: ChatItemRecord },
    /// The stored items are sent. What follows is live.
    Caught {
        session_id: String,
        #[ts(type = "number")]
        last_seq: u64,
    },
    /// Text as it streams. A delta is never stored and is not replayed after a reconnect.
    Delta { session_id: String, text: String },
    /// A tool call started and has not finished.
    ToolRunning {
        session_id: String,
        call_id: String,
        tool: String,
    },
}

fn orchestrator_agent() -> String {
    "orchestrator".to_string()
}

/// The arguments of `session_start`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionStartArgs {
    pub project_id: String,
    /// The default is `orchestrator`.
    #[serde(default = "orchestrator_agent")]
    #[ts(optional, as = "Option<String>")]
    pub agent_id: String,
    pub command_id: String,
}

/// The arguments of `session_send`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionSendArgs {
    pub session_id: String,
    pub text: String,
    pub command_id: String,
}

/// The answer to an approval or a question, as the chat port's `ChatAnswer` writes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ChatAnswerArg {
    Allow,
    Deny {
        message: String,
    },
    /// Question text to the chosen answer.
    Answers(BTreeMap<String, String>),
}

/// The arguments of `session_answer`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionAnswerArgs {
    pub session_id: String,
    /// The `seq` of the request item.
    #[ts(type = "number")]
    pub seq: u64,
    pub answer: ChatAnswerArg,
    pub command_id: String,
}

/// The arguments of `session_interrupt`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionInterruptArgs {
    pub session_id: String,
    pub command_id: String,
}

/// The arguments of `session_set`: at least one of the four fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionSetArgs {
    pub session_id: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub model: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub effort: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub permission_mode: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub options: Option<BTreeMap<String, String>>,
    pub command_id: String,
}

/// The arguments of `session_end`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionEndArgs {
    pub session_id: String,
    pub command_id: String,
}

/// The arguments of `session_list`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SessionListArgs {
    #[serde(default)]
    #[ts(optional = nullable)]
    pub project_id: Option<String>,
    /// Also the ended sessions.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub all: Option<bool>,
}

/// The arguments of `session_redact`. The verb is the CLI's only, so this type has no TypeScript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRedactArgs {
    pub session_id: String,
    pub seq: u64,
    pub command_id: String,
}

// ------------------------------------------------------------------ settings (ADR-0016)

/// The value of a setting: a JSON number or a list of strings. The controller's registry decides
/// which keys exist and what each value may be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum SettingValue {
    Number(#[ts(type = "number")] u64),
    List(Vec<String>),
}

/// Where a setting row sits: the server default, one project, one agent, or one agent in one
/// project. `built_in` is the scope of a value that no row set (the binary's own default).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingScope {
    #[ts(inline)]
    pub kind: SettingScopeKind,
    pub project_id: Option<String>,
    pub agent_id: Option<String>,
}

/// The kinds of a [`SettingScope`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case")]
pub enum SettingScopeKind {
    Server,
    Project,
    Agent,
    ProjectAgent,
    BuiltIn,
}

/// How a key combines the rows of its scope chain. `override`: the most specific row wins whole, and
/// every other stored row on the chain is masked. `intersect`: every stored row cuts the built-in
/// list. Later modes (`union`, `min`) add variants, with no migration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case")]
pub enum SettingMerge {
    Override,
    /// The value is the built-in list cut by every stored value on the chain, in the built-in order.
    /// No row hides another, so `masked` is empty (`authority.clear_acts`).
    Intersect,
}

/// When a change of a setting takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case")]
pub enum SettingApplies {
    /// At the next self-started turn of a live process.
    NextTurn,
    /// At the chat's next launch.
    NextLaunch,
}

/// One stored row on the scope chain of a context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingLayer {
    pub scope: SettingScope,
    pub value: SettingValue,
    /// `cli`, or the ID of the device that set it.
    pub set_by: String,
    pub set_at: String,
}

/// One key as a context reads it: the resolved value and the scope it came from, the binary's
/// default, how the key merges, when a change applies, every stored row on the chain (`layers`,
/// most specific first) and the rows the resolved value hides (`masked`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingRecord {
    pub key: String,
    pub value: SettingValue,
    pub from: SettingScope,
    pub built_in: SettingValue,
    pub merge: SettingMerge,
    #[ts(inline)]
    pub applies: SettingApplies,
    #[ts(inline)]
    pub layers: Vec<SettingLayer>,
    #[ts(inline)]
    pub masked: Vec<SettingLayer>,
}

/// The arguments of `settings_get`. No key asks for every key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingsGetArgs {
    #[serde(default)]
    #[ts(optional = nullable)]
    pub key: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub project_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub agent_id: Option<String>,
}

/// The arguments of `settings_set`. The scope is the project and the agent named: none is the server
/// default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingsSetArgs {
    pub key: String,
    pub value: SettingValue,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub project_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub agent_id: Option<String>,
    pub command_id: String,
}

/// The arguments of `settings_unset`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingsUnsetArgs {
    pub key: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub project_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub agent_id: Option<String>,
    pub command_id: String,
}

/// The answer of `settings_get`: one record for each known key, or the one key asked for, as the
/// context (`project_id`, `agent_id`) reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingsView {
    pub schema_version: u32,
    pub project_id: Option<String>,
    pub agent_id: Option<String>,
    #[ts(inline)]
    pub settings: Vec<SettingRecord>,
}

/// The answer of `settings_set` and `settings_unset`. `replayed` is true when the command ID was
/// admitted before with the same content. `value` is null after an unset. `resolved` is the key as the
/// scope of the change reads it now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingChanged {
    pub schema_version: u32,
    pub replayed: bool,
    pub key: String,
    pub scope: SettingScope,
    pub value: Option<SettingValue>,
    pub resolved: SettingRecord,
}

// ------------------------------------------------------------------ requests and the claim (r1.s4.w1)

/// The current claim, as `requests` and the stream show it. It never holds the token or its hash.
/// `device` is the ID of the paired device that holds it, and null for a CLI holder. `revoked` is true
/// when that device was revoked: the claim stays current and no one can use it until the operator
/// claims again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClaimRecord {
    #[ts(type = "number")]
    pub generation: u64,
    pub holder: String,
    pub device: Option<String>,
    pub revoked: bool,
    pub claimed_at: String,
}

/// One request, as `requests` and the stream show it. `verbs` are the verbs that answer it now:
/// `ack` for a `merge_ack`, `answer` and `clear` for a unit's request, `answer` alone for a run-level
/// request, none once it is closed. A `merge_ack` row also names its PR, its base and its head SHA.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestSummary {
    pub id: String,
    pub revision: u32,
    pub kind: String,
    pub status: String,
    pub run: String,
    pub unit: Option<String>,
    pub stage: String,
    pub blocks: Vec<String>,
    pub opened_at: String,
    pub answered_at: Option<String>,
    pub reason: String,
    pub verbs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub head_sha: Option<String>,
    /// Why the unit parked, from the closed list of causes (`docs/contracts/requests.md`). Left
    /// out for a request with no decision block, and for a block this binary cannot read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cause: Option<String>,
    /// The controller's one-sentence summary of the halt. It holds no seat's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub summary: Option<String>,
    /// Which side of the line the request is on: `below` (the project's clear grant may settle it,
    /// or the claim) or `above` (the claim alone). The engine computes it at each read from the
    /// request's cause and its track's merge, and never stores it. A request whose class cannot be
    /// computed reads `above`. Left out by a controller that has no line class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line: Option<String>,
    /// Who settled the request, under which grant, with which act and why. Present for a request
    /// that the Orchestrator settled with `settle`, and for no other. For such a request `line` is
    /// the class that the settle recorded, not a computed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub settled: Option<RequestSettled>,
    /// When the Orchestrator was woken for the request: the time the woken turn's result was
    /// stored (`docs/contracts/requests.md`, "The wake"). Present for an open request below the
    /// line that a wake listed and whose turn ended, and for no other. A client that does not know
    /// the field decodes the frame as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub woken_at: Option<String>,
}

/// What a settle recorded on its request (`docs/contracts/requests.md`, "Settle"): the act, the
/// stage a `redispatch` resumed at, the reason (redacted and bounded), the chat session that
/// settled, and the grant it acted under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestSettled {
    pub act: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub to_stage: Option<String>,
    pub reason: String,
    pub session: String,
    pub project: String,
    #[ts(type = "number")]
    pub generation: u64,
    pub agent: String,
    /// What the act's effect did, from the stored `settle-result` (`ran`, `attached`, `gone`,
    /// `failed` or `unknown`). Left out for an act with no effect, and while the effect has no
    /// result (`r2.s3.w5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub result: Option<String>,
}

/// The answer of `settle`. `replayed` is true when the settle was admitted before: `settled` is then
/// the first record, with the first reason.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettleAnswer {
    pub schema_version: u32,
    pub request_id: String,
    pub revision: u32,
    pub replayed: bool,
    pub settled: RequestSettled,
}

/// The answer of `show`: the summary, the request's body and answer, the decision block, and the
/// generation that answered it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestDetail {
    pub schema_version: u32,
    #[serde(flatten)]
    #[ts(flatten)]
    pub summary: RequestSummary,
    #[ts(type = "unknown")]
    pub body: serde_json::Value,
    #[ts(type = "unknown")]
    pub answer: serde_json::Value,
    #[ts(type = "number | null")]
    pub answer_generation: Option<u64>,
    /// The decision block of the request's body. Left out when the body holds none, or holds a
    /// block of a version this binary does not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decision: Option<Decision>,
}

/// The decision block of a request (`docs/contracts/requests.md`, "The decision block"): why the
/// work stopped, what each possible answer does, and what a fresh session needs to pick the request
/// up. It is data for a reader. An act names one of its options (`--option`), and the engine reads
/// what the option does from the stored block, never from the caller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Decision {
    /// The version of the block's shape. A block of another version is not decoded.
    pub v: u32,
    pub cause: String,
    /// One sentence the controller writes. It never holds a seat's words.
    pub summary: String,
    /// Zero to four options.
    pub options: Vec<DecisionOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recommended: Option<Recommended>,
    pub refs: DecisionRefs,
    /// The number of stage nodes of the parked stage for the unit. 0 for a park at the merge.
    #[ts(type = "number")]
    pub attempt: u64,
    pub asked_by: AskedBy,
    /// The seat the halt concerns, when the controller asked and a stage node of the unit exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub about: Option<DecisionAbout>,
    /// Why a stop file's options could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub options_error: Option<String>,
    /// True when a text answer reaches a seat, because the request's own file declares an answer
    /// hook, or because the stage declares a fallback hook.
    pub takes_text: bool,
}

/// One option of a decision block.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DecisionOption {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub effect: OptionEffect,
    /// Who wrote the option: `controller`, `workflow` or `seat`. A block stored before the field
    /// existed has none: a reader takes `seat` for a stop and `controller` for any other cause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub by: Option<String>,
}

/// What an option does when it is taken: it says which verb carries the option out. The engine reads
/// the effect from the stored request, never from the caller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub enum OptionEffect {
    /// Answer with this text, and resume the unit at the stage `to` when it is set.
    Answer {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        to: Option<String>,
    },
    /// Resume the unit, at the stage `to` when it is set.
    Resume {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        to: Option<String>,
    },
    /// Ack the merge.
    Ack,
}

/// The option that is recommended, and who recommends it: `controller`, `workflow` or `seat`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Recommended {
    pub option: String,
    pub by: String,
    pub why: String,
}

/// The IDs a fresh session needs. A fact that does not exist is left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DecisionRefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project: Option<String>,
    pub run: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr: Option<String>,
}

/// Who asked: the seat, when its own file opened the request, and the controller otherwise.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskedBy {
    Seat { role: String, unit: String },
    Controller,
}

/// The seat a halt concerns, when the controller is the one who asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DecisionAbout {
    pub role: String,
    pub unit: String,
}

/// The answer of `requests`: the requests (the open ones, or all with `all`), newest last, the count of
/// open ones and the current claim.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestList {
    pub schema_version: u32,
    #[ts(type = "number")]
    pub open: u64,
    pub requests: Vec<RequestSummary>,
    pub claim: Option<ClaimRecord>,
    /// The live clear grants: one for each project whose Orchestrator may settle what is below the
    /// line. A removed project's grant is never here. Left out when no grant is live.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<ClearGrant>>", optional)]
    pub grants: Vec<ClearGrant>,
}

/// The arguments of `requests`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestsArgs {
    #[serde(default)]
    #[ts(optional = nullable)]
    pub run: Option<String>,
    /// Also the requests that are answered or withdrawn.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub all: Option<bool>,
}

/// The arguments of `show`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ShowArgs {
    pub id: String,
}

/// The verb a confirm code is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case")]
pub enum ConfirmVerb {
    Answer,
    Clear,
    Ack,
}

/// The two verbs that give and end the clear grant: the verb of a `grant` confirm code (`r2.s3.w5`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case")]
pub enum GrantVerb {
    GrantClear,
    GrantRevoke,
}

impl GrantVerb {
    /// The verb's name on the wire and in the ledger.
    pub fn as_str(self) -> &'static str {
        match self {
            GrantVerb::GrantClear => "grant_clear",
            GrantVerb::GrantRevoke => "grant_revoke",
        }
    }
}

/// What a confirm code is for. The tag `kind` names the subject, so a later subject is a new tag and
/// not a new field. A request subject binds the request, its revision, the verb and the verb's own
/// parameters: for `answer` the SHA-256 of the answer text (64 lower-case hex digits: the text never
/// reaches the controller's code table) and the stage `to` or its absence, for `clear` the target
/// stage `to` or its absence, for `ack` nothing (the code binds the PR's head SHA the controller
/// reads when it issues the code). A code for an option binds the option's ID instead of a text
/// hash, a stage and a head of its own: the controller reads what the option does from the request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(tag = "kind", rename_all = "snake_case")]
pub enum ConfirmSubjectArg {
    Request {
        request: String,
        revision: u32,
        verb: ConfirmVerb,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        text_sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        to: Option<String>,
        /// The option of the request's decision block the code is for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        option: Option<String>,
    },
    /// A start card's proposal and the hash of its plan. An arm code takes no claim.
    Arm {
        proposal: String,
        plan_sha256: String,
    },
    /// A project's clear grant and the verb that gives or ends it. The device names the project and
    /// the verb; the controller reads the generation at issue and binds it. A grant code takes no
    /// claim (`r2.s3.w5`).
    Grant { project_id: String, verb: GrantVerb },
}

/// The arguments of `confirm_code`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ConfirmCodeArgs {
    pub subject: ConfirmSubjectArg,
    pub command_id: String,
}

/// The subject of a confirm code as the dialog shows it: the request, and for a `merge_ack` the PR, its
/// base, its head branch and its head SHA.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ConfirmSubjectShown {
    pub request: String,
    pub revision: u32,
    pub kind: String,
    pub run: String,
    pub unit: Option<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub pr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub head_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub head_sha: Option<String>,
    /// A code for an option: the option's ID, and its label as the dialog shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub option: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub option_label: Option<String>,
}

/// The answer of `confirm_code`. Issuing a code changes no claim. `code` is shown once: it is `pfc1-` and
/// 32 lower-case hex digits, it works once, for this device and this subject, and it stops working at
/// `expires_at`. It is null on a replay of the command ID, and a replay answers the first record: the same
/// `expires_at`, `generation`, `holder` and `subject` as the first answer gave, whatever moved since. (A
/// replay after a restart, or 10 minutes past the expiry, has lost the first record: it carries the facts
/// the store still has, with `expires_at` and `generation` null.) `generation` is the claim generation the
/// code binds, null when no claim existed. `holder` is the claim at the issue: spending the code takes it
/// from that holder, or refuses `claim_moved` when the claim moved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ConfirmIssued {
    pub schema_version: u32,
    pub replayed: bool,
    pub code: Option<String>,
    pub expires_at: Option<String>,
    pub device: String,
    #[ts(type = "number | null")]
    pub generation: Option<u64>,
    pub holder: Option<ClaimRecord>,
    pub subject: ConfirmSubjectShown,
    /// An arm code: the typed facts of the proposal. Absent for a request code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub start: Option<StartShown>,
    /// A grant code: the typed facts of the grant it binds. Absent for a request code and an arm code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grant: Option<GrantShown>,
}

/// The grant a `grant` code binds, as the app shows it: the project, the verb and the generation the
/// code was issued for (`r2.s3.w5`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GrantShown {
    pub project_id: String,
    pub project_name: String,
    pub verb: GrantVerb,
    #[ts(type = "number")]
    pub generation: u64,
}

/// The arguments of `grant_clear` and `grant_revoke` from a paired device: the project, a confirm
/// code from a `grant` subject, and a command ID (`r2.s3.w5`). The answer is `GrantChanged`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceGrantArgs {
    pub project_id: String,
    pub code: String,
    pub command_id: String,
}

/// The proposal an arm code binds, as the dialog shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StartShown {
    pub proposal: String,
    pub session: String,
    pub project_id: String,
    pub spine: String,
    pub plan_sha256: String,
}

/// How a start card ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case")]
pub enum StartResultKind {
    Armed,
    Withdrawn,
    Failed,
}

/// The workflow a plan runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmWorkflow {
    pub name: String,
    pub version: u32,
}

/// One role of the workflow, with its runtime and model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmRole {
    pub name: String,
    pub runtime: String,
    pub model: String,
}

/// How often a seed runs at most.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmSeedCap {
    pub id: String,
    pub max: u32,
}

/// One loop a unit can take, and how often.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmLoop {
    pub track: String,
    pub from: String,
    pub to: String,
    pub max: u32,
}

/// The caps of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmCaps {
    pub model_sessions: u32,
    pub cold_builds: u32,
    pub seeds: Vec<ArmSeedCap>,
    pub relaunch: String,
    pub loops: Vec<ArmLoop>,
}

/// A plugin the plan needs, as found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmPlugin {
    pub name: String,
    pub version: String,
}

/// One merge line of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmMerge {
    pub track: String,
    pub base: String,
    pub sentence: String,
}

/// One stage that pushes a base branch before it runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmBasePush {
    pub track: String,
    pub stage: String,
    pub dir: String,
    pub branch: String,
}

/// What a plan will do, as the operator reads it. `arm --dry-run --json` prints it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmSummary {
    pub schema_version: u32,
    pub spine: String,
    #[ts(type = "number | null")]
    pub items: Option<u64>,
    pub workflow: ArmWorkflow,
    pub roles: Vec<ArmRole>,
    pub caps: ArmCaps,
    pub plugins: Vec<ArmPlugin>,
    #[ts(type = "number | null")]
    pub most_launches: Option<u64>,
    pub merges: Vec<ArmMerge>,
    /// One entry for each stage with `base_push`.
    pub base_pushes: Vec<ArmBasePush>,
    pub replaces: Option<String>,
    pub paper: Option<String>,
    pub forge_repo: String,
    pub default_branch: String,
}

/// The arguments of `arm` from a device: the proposal of a start card, the hash of its plan and a
/// one-use confirm code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceArmArgs {
    pub proposal: String,
    pub plan_sha256: String,
    pub code: String,
    pub command_id: String,
}

/// The answer of a device's `arm`. On a replay of the command ID `run_id` names the run the first
/// call armed, or is null.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ArmActed {
    pub schema_version: u32,
    pub replayed: bool,
    pub device: String,
    pub proposal: String,
    pub run_id: Option<String>,
    pub project_id: Option<String>,
}

/// The arguments of `answer` from a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceAnswerArgs {
    pub request: String,
    pub rev: u32,
    /// The ruling. An act that takes an option sends it empty: an empty text is no text, and a
    /// text beside an option is refused.
    #[serde(default)]
    pub text: String,
    /// Resume at this stage of the unit's track. The code binds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub to: Option<String>,
    /// The option of the request's decision block this answer takes, in place of a text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub option: Option<String>,
    pub code: String,
    pub command_id: String,
}

/// The arguments of `clear` from a device. `request` names the unit's open request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceClearArgs {
    pub request: String,
    pub rev: u32,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub to: Option<String>,
    /// The option of the request's decision block this clear takes, in place of a stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub option: Option<String>,
    pub code: String,
    pub command_id: String,
}

/// The arguments of `ack` from a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviceAckArgs {
    pub request: String,
    pub rev: u32,
    /// The option of the request's decision block this ack takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub option: Option<String>,
    pub code: String,
    pub command_id: String,
}

/// The answer of a device's `answer`, `clear` or `ack`. The act moved the claim to this device, or
/// found it there. On a replay of the command ID the fields after `device` are null: nothing ran again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RequestActed {
    pub schema_version: u32,
    pub replayed: bool,
    pub verb: String,
    pub device: String,
    #[ts(type = "number | null")]
    pub generation: Option<u64>,
    /// The request after the act.
    pub request: Option<RequestSummary>,
    /// `ack`: the PR merged.
    pub merged: Option<bool>,
    /// `ack`: the head SHA the merge pinned.
    pub head_sha: Option<String>,
    pub pr: Option<String>,
    pub base: Option<String>,
    /// `ack`: `landed`, or why the merge did not land.
    pub outcome: Option<String>,
    /// `answer`: the unit resumed.
    pub resumed: Option<bool>,
    /// `answer`: `none`, `passed` or `failed`.
    pub hook: Option<String>,
    /// `clear`: the stage the unit resumes at.
    pub to_stage: Option<String>,
    /// The option the act took, when it took one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub option: Option<String>,
}

/// One frame about requests on `GET /v1/stream`, beside the chat frames (`ChatFrame`). A reader keys
/// a request by `(id, revision, status)`: a change that lands between the snapshot and the live
/// frames can arrive twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(tag = "type", rename_all = "snake_case")]
// A frame is built, sent and dropped, never stored in bulk: a `Box` would change nothing but the
// size of a temporary, and it would show in every caller.
#[allow(clippy::large_enum_variant)]
pub enum RequestFrame {
    /// Sent on every connection right after `hello`: the open requests and the claim.
    Requests {
        requests: Vec<RequestSummary>,
        claim: Option<ClaimRecord>,
        /// The live clear grants, with the rule of `RequestList.grants`: left out when none is
        /// live (`r2.s3.w5`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(as = "Option<Vec<ClearGrant>>", optional)]
        grants: Vec<ClearGrant>,
    },
    /// A request opened, was revised, answered or withdrawn.
    Request { request: RequestSummary },
    /// The current claim changed.
    Claim { claim: Option<ClaimRecord> },
    /// The set of live clear grants changed: all of them, as the live set stands now (`r2.s3.w5`).
    Grants { grants: Vec<ClearGrant> },
}

// ------------------------------------------------------------------ the notice frame (r2.s11.w3)

/// One notice as a device reads it: the controller's record of one request event, with its own text
/// and the IDs a reader needs. `project`, `unit` and `cause` are left out when absent. The text holds
/// no seat's words (`docs/contracts/requests.md`, "Notices").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NoticeRecord {
    /// The notice's place in the store's one sequence, from 1. A device acknowledges a position.
    #[ts(type = "number")]
    pub position: u64,
    /// `opened`, `revised` or `closed`. Only `opened` asks for an alert.
    pub event: String,
    pub request: String,
    pub revision: u32,
    pub run: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub unit: Option<String>,
    /// The kind of the request.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cause: Option<String>,
    pub text: String,
    pub created_at: String,
    /// How often the controller sent this notice to this device, this send included.
    #[ts(type = "number")]
    pub sends: u64,
}

/// A frame about notices on `GET /v1/stream`, beside the chat frames (`ChatFrame`) and the request
/// frames (`RequestFrame`). A client that does not know the `type` skips it. A notice can arrive more
/// than once: a reader keys it by `position`, and `sends` says which send it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(tag = "type", rename_all = "snake_case")]
pub enum NoticeFrame {
    Notice { notice: NoticeRecord },
}

/// What a device did with a notice it was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case")]
pub enum NoticeOutcome {
    /// The device showed the notice.
    Shown,
    /// The device could not show it (no permission to notify). The re-send ends all the same.
    Blocked,
}

/// The arguments of `notice_ack`: the position the device has dealt with, and what it did. It
/// acknowledges every notice at or below the position.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NoticeAckArgs {
    #[ts(type = "number")]
    pub position: u64,
    pub outcome: NoticeOutcome,
}

/// The answer of `notice_ack`. `admitted` is false when the position did not rise: nothing was
/// written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NoticeAcked {
    pub schema_version: u32,
    pub device: String,
    #[ts(type = "number")]
    pub position: u64,
    pub outcome: NoticeOutcome,
    pub admitted: bool,
}

// ------------------------------------------------------------------ the run list (r1.s4.w3)

/// The arguments of `run_list`: none. An unknown field is ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RunListArgs {}

/// One run as `run_list` shows it: what the Needs you page reads of a run, and no more. The nine
/// fields are all of it (W14; `project_id` joined at `r1.s5.w5`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RunSummary {
    pub id: String,
    pub spine: String,
    pub workflow: String,
    /// `active` or `ended`.
    pub state: String,
    pub halted_reason: Option<String>,
    /// The reason the run's last `EndRun` gave.
    pub end_reason: Option<String>,
    #[ts(type = "number")]
    pub open_requests: u64,
    /// The `end_when` waiting text the last tick noted, rendered from the run's workflow; null when
    /// the last tick noted none.
    pub waiting: Option<String>,
    /// The project of the chat that proposed the run, when a device armed it from a start card; null
    /// for a run armed from the CLI. The app's Remove project reads it (`r1.s5.w5`).
    #[serde(default)]
    #[ts(optional = nullable)]
    pub project_id: Option<String>,
}

/// The answer of `run_list`: every run the controller holds, oldest first, ended runs included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RunList {
    pub schema_version: u32,
    pub runs: Vec<RunSummary>,
}

/// Write the TypeScript file of every wire type, with its dependencies, as `cfg` says. The
/// generated files in `apps/api-client/src/gen/` are exactly this output.
pub fn export_all(cfg: &ts_rs::Config) -> Result<(), ts_rs::ExportError> {
    ProjectAddArgs::export_all(cfg)?;
    ProjectRemoveArgs::export_all(cfg)?;
    ProjectRecord::export_all(cfg)?;
    ProjectKind::export_all(cfg)?;
    ProjectChanged::export_all(cfg)?;
    ProjectList::export_all(cfg)?;
    FolderListArgs::export_all(cfg)?;
    FolderEntry::export_all(cfg)?;
    FolderList::export_all(cfg)?;
    DeviceRecord::export_all(cfg)?;
    ClearGrant::export_all(cfg)?;
    GrantList::export_all(cfg)?;
    GrantChanged::export_all(cfg)?;
    RequestSettled::export_all(cfg)?;
    SettleAnswer::export_all(cfg)?;
    PairRequest::export_all(cfg)?;
    PairResult::export_all(cfg)?;
    ServerRef::export_all(cfg)?;
    ApiStatus::export_all(cfg)?;
    ChatState::export_all(cfg)?;
    ChatUsage::export_all(cfg)?;
    ChatTaskRecord::export_all(cfg)?;
    ChatProcessRecord::export_all(cfg)?;
    ChatContext::export_all(cfg)?;
    ChatSessionRecord::export_all(cfg)?;
    ChatOptionRecord::export_all(cfg)?;
    MidTurnMode::export_all(cfg)?;
    ChatRuntimeRecord::export_all(cfg)?;
    AgentRecord::export_all(cfg)?;
    SessionList::export_all(cfg)?;
    SessionChanged::export_all(cfg)?;
    SessionItems::export_all(cfg)?;
    ToolTextRecord::export_all(cfg)?;
    AnswerOutcome::export_all(cfg)?;
    QuestionChoiceRecord::export_all(cfg)?;
    QuestionRecord::export_all(cfg)?;
    ChatItemBody::export_all(cfg)?;
    ChatItemRecord::export_all(cfg)?;
    ChatFrame::export_all(cfg)?;
    ChatAnswerArg::export_all(cfg)?;
    SessionStartArgs::export_all(cfg)?;
    SessionSendArgs::export_all(cfg)?;
    SessionAnswerArgs::export_all(cfg)?;
    SessionInterruptArgs::export_all(cfg)?;
    SessionSetArgs::export_all(cfg)?;
    SessionEndArgs::export_all(cfg)?;
    SessionListArgs::export_all(cfg)?;
    SettingValue::export_all(cfg)?;
    SettingScope::export_all(cfg)?;
    SettingMerge::export_all(cfg)?;
    SettingRecord::export_all(cfg)?;
    SettingsGetArgs::export_all(cfg)?;
    SettingsSetArgs::export_all(cfg)?;
    SettingsUnsetArgs::export_all(cfg)?;
    SettingsView::export_all(cfg)?;
    SettingChanged::export_all(cfg)?;
    ApiError::export_all(cfg)?;
    DeviceRevokeArgs::export_all(cfg)?;
    DeviceRevoked::export_all(cfg)?;
    DeviceList::export_all(cfg)?;
    DevicePairing::export_all(cfg)?;
    ListenState::export_all(cfg)?;
    ApiState::export_all(cfg)?;
    ClaimRecord::export_all(cfg)?;
    RequestSummary::export_all(cfg)?;
    RequestDetail::export_all(cfg)?;
    Decision::export_all(cfg)?;
    DecisionOption::export_all(cfg)?;
    OptionEffect::export_all(cfg)?;
    Recommended::export_all(cfg)?;
    DecisionRefs::export_all(cfg)?;
    AskedBy::export_all(cfg)?;
    DecisionAbout::export_all(cfg)?;
    RequestList::export_all(cfg)?;
    RequestsArgs::export_all(cfg)?;
    ShowArgs::export_all(cfg)?;
    ConfirmVerb::export_all(cfg)?;
    ConfirmSubjectArg::export_all(cfg)?;
    GrantVerb::export_all(cfg)?;
    GrantShown::export_all(cfg)?;
    DeviceGrantArgs::export_all(cfg)?;
    ConfirmCodeArgs::export_all(cfg)?;
    ConfirmSubjectShown::export_all(cfg)?;
    ConfirmIssued::export_all(cfg)?;
    StartShown::export_all(cfg)?;
    StartResultKind::export_all(cfg)?;
    ArmWorkflow::export_all(cfg)?;
    ArmRole::export_all(cfg)?;
    ArmSeedCap::export_all(cfg)?;
    ArmLoop::export_all(cfg)?;
    ArmCaps::export_all(cfg)?;
    ArmPlugin::export_all(cfg)?;
    ArmMerge::export_all(cfg)?;
    ArmBasePush::export_all(cfg)?;
    ArmSummary::export_all(cfg)?;
    DeviceArmArgs::export_all(cfg)?;
    ArmActed::export_all(cfg)?;
    DeviceAnswerArgs::export_all(cfg)?;
    DeviceClearArgs::export_all(cfg)?;
    DeviceAckArgs::export_all(cfg)?;
    RequestActed::export_all(cfg)?;
    RequestFrame::export_all(cfg)?;
    NoticeRecord::export_all(cfg)?;
    NoticeFrame::export_all(cfg)?;
    NoticeOutcome::export_all(cfg)?;
    NoticeAckArgs::export_all(cfg)?;
    NoticeAcked::export_all(cfg)?;
    RunListArgs::export_all(cfg)?;
    RunSummary::export_all(cfg)?;
    RunList::export_all(cfg)?;
    Ok(())
}

/// The rules for a device name: 1 to 64 characters, with no control character and no line break.
pub fn check_device_name(name: &str) -> Result<(), String> {
    let n = name.chars().count();
    if n == 0 {
        return Err("the device name is empty".to_string());
    }
    if n > DEVICE_NAME_MAX_CHARS {
        return Err(format!(
            "the device name has {n} characters, and the limit is {DEVICE_NAME_MAX_CHARS}"
        ));
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err("the device name holds a control character or a line break".to_string());
    }
    Ok(())
}

/// A device name is 1 to 64 characters.
pub const DEVICE_NAME_MAX_CHARS: usize = 64;
