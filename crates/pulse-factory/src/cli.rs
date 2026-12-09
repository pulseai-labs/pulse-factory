//! The command line (ADR-0004): `arm`, `status`, `halt`, `requests`, `show`, `claim`, `answer`,
//! `clear`, `ack`, `project`, `session`, `settings`, `chat-runtime`, `grant`, `device`, `api`, `store`,
//! `hook` and `controller`.
//!
//! No verb waits or watches. Exit codes: 0 ok, 1 a refusal or an error, 2 `arm` with neither
//! `--dry-run` nor `--yes` (or a command line that clap refuses).

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "pulse-factory",
    version,
    about = "Arm a run of seats and watch item PRs merge, with no operator present."
)]
pub struct Cli {
    #[command(subcommand)]
    pub verb: Verb,
}

#[derive(Subcommand, Debug)]
pub enum Verb {
    /// Check a plan, show what it will spend, and start a run.
    Arm(ArmArgs),
    /// Propose a start from the Orchestrator chat: the controller posts a start card, and nothing
    /// is armed until the operator confirms it on a paired device.
    Propose(ProposeArgs),
    /// Show a run: its units, sessions, cost and notes.
    Status(StatusArgs),
    /// Stop new launches and merges. Running seats finish their stage.
    Halt(HaltArgs),
    /// List the open requests: what waits for an answer.
    Requests(RequestsArgs),
    /// Show one request: every field, its body, its answer and the verbs that answer it.
    Show(ShowArgs),
    /// Take the claim: this session becomes the one that may answer.
    Claim(ClaimArgs),
    /// Answer a request with a ruling. A parked unit resumes at the stage it parked in.
    Answer(AnswerArgs),
    /// Resume a parked unit, at the stage it parked in or at `--to`.
    Clear(ClearArgs),
    /// Ack a merge request: the spine PR merges with the head SHA the request names.
    Ack(AckArgs),
    /// Settle a request below the line under the project's clear grant. Only a session of the
    /// project's Orchestrator calls it.
    Settle(SettleArgs),
    /// Add, list and remove the projects on this host. A project is an ID, a name and one root.
    Project(ProjectArgs),
    /// Chat with a project's Orchestrator: start, send, answer, set, interrupt, end, list, read.
    Session(SessionArgs),
    /// Read, set and unset the scoped settings: how a chat behaves, per server, project or agent.
    Settings(SettingsArgs),
    /// Install the managed Claude Code copy that the chat runs.
    ChatRuntime(ChatRuntimeArgs),
    /// Give, end and read a project's clear grant. Only you give or end it.
    Grant(GrantArgs),
    /// Pair, list and revoke the devices that call the network API. A device acts as you.
    Device(DeviceArgs),
    /// Show whether the network API is off, waiting for its address or listening.
    Api(ApiArgs),
    /// Back up, restore and check the store with no controller running (CLI only).
    Store(StoreArgs),
    /// Judge one tool call of a seat (the OMP extension or the Claude Code hook runs this; stdin
    /// holds the call).
    Hook(HookArgs),
    /// Run the controller in the foreground.
    Controller(ControllerArgs),
}

#[derive(Args, Debug, Clone)]
pub struct HookArgs {
    /// The shape of the call on stdin and of the answer: the OMP extension's, or Claude Code's
    /// `PreToolUse` hook.
    #[arg(long, value_enum, default_value_t = crate::hook::HookFormat::Omp)]
    pub format: crate::hook::HookFormat,
}

#[derive(Args, Debug, Clone)]
pub struct ArmArgs {
    /// The spine ID. It fills `param.spine`.
    pub spine: String,
    /// A workflow name under the share directory, or a path (a value with a `/`).
    #[arg(long)]
    pub workflow: String,
    /// The ledger file of the run.
    #[arg(long)]
    pub ledger: PathBuf,
    /// A workflow parameter, `key=value`. Repeat for each.
    #[arg(long = "param", value_name = "K=V")]
    pub params: Vec<String>,
    /// A directory that holds plugins. Repeat for each.
    #[arg(long = "plugin-root", value_name = "DIR")]
    pub plugin_roots: Vec<PathBuf>,
    /// Run the seats as paper scripts against a bare repo in this directory. No model, no spend.
    #[arg(long, value_name = "DIR")]
    pub paper: Option<PathBuf>,
    /// Replace this earlier run. It must have no running session.
    #[arg(long, value_name = "RUN")]
    pub replace: Option<String>,
    /// Show the summary and check the plan. Start nothing, record nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Start the run.
    #[arg(long)]
    pub yes: bool,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

/// The inputs of `arm` except `--replace`: replacing a run stays the operator's.
#[derive(Args, Debug, Clone)]
pub struct ProposeArgs {
    /// The spine ID. It fills `param.spine`.
    pub spine: String,
    /// The name of a workflow installed under the share directory. A path is refused.
    #[arg(long)]
    pub workflow: String,
    /// The ledger file of the run.
    #[arg(long)]
    pub ledger: PathBuf,
    /// A workflow parameter, `key=value`. Repeat for each.
    #[arg(long = "param", value_name = "K=V")]
    pub params: Vec<String>,
    /// A directory that holds plugins. Repeat for each.
    #[arg(long = "plugin-root", value_name = "DIR")]
    pub plugin_roots: Vec<PathBuf>,
    /// Run the seats as paper scripts against a bare repo in this directory. No model, no spend.
    #[arg(long, value_name = "DIR")]
    pub paper: Option<PathBuf>,
    /// The command ID. The same ID again answers the first proposal.
    #[arg(long)]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct StatusArgs {
    /// The run. The default is the latest.
    pub run: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct HaltArgs {
    /// The run. The default is the latest.
    pub run: Option<String>,
    /// Why the run halts.
    #[arg(long)]
    pub reason: String,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct RequestsArgs {
    /// Only this run's requests. The default is every run.
    #[arg(long, value_name = "RUN")]
    pub run: Option<String>,
    /// Also the answered and withdrawn requests.
    #[arg(long)]
    pub all: bool,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ShowArgs {
    /// The request, such as `R-3`.
    pub id: String,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ClaimArgs {
    /// A label for this session. The default is `<user>@<host>:<process>`.
    #[arg(long)]
    pub holder: Option<String>,
    /// The run to record the claim in. The default is the latest run that has not ended.
    #[arg(long, value_name = "RUN")]
    pub run: Option<String>,
    /// Print JSON. The token is never printed: it goes to the claim token file.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct AnswerArgs {
    /// The request, such as `R-3`.
    pub id: String,
    /// The revision you read with `show`. Another revision is refused.
    #[arg(long, value_name = "N")]
    pub rev: u32,
    /// Your ruling, or a note for the next seat. It is stored and shown as data and never run. A
    /// text that starts with `-` is the text, not a flag.
    #[arg(
        long,
        allow_hyphen_values = true,
        required_unless_present = "option",
        conflicts_with = "option"
    )]
    pub text: Option<String>,
    /// Resume at this stage of the unit's track, in place of the stage it parked in. Only with
    /// `--text`.
    #[arg(long, value_name = "STAGE", requires = "text")]
    pub to: Option<String>,
    /// Take this option of the request in place of a text: its ID from `show`. The option carries
    /// no text or stage of its own to name.
    #[arg(long, value_name = "ID", value_parser = option_id, conflicts_with_all = ["text", "to"])]
    pub option: Option<String>,
    /// The file that holds the claim token. The default is `<state dir>/claim-token`.
    #[arg(long, value_name = "FILE")]
    pub claim_token_file: Option<PathBuf>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

/// An option ID a caller names: 1 to 32 characters of `a-z`, `0-9`, `_` and `-`.
fn option_id(id: &str) -> Result<String, String> {
    pf_engine::claim::check_option_id(id).map(|()| id.to_string())
}

#[derive(Args, Debug, Clone)]
pub struct ClearArgs {
    /// The run.
    pub run: String,
    /// The item (the parked unit).
    pub item: String,
    /// The stage to resume at. The default is the stage the unit parked in.
    #[arg(long, value_name = "STAGE", conflicts_with = "option")]
    pub to: Option<String>,
    /// Take this option of the request in place of a stage: its ID from `show`. It needs `--rev`.
    #[arg(long, value_name = "ID", value_parser = option_id, requires = "rev")]
    pub option: Option<String>,
    /// The revision you read with `show`. An option belongs to one revision.
    #[arg(long, value_name = "N", requires = "option")]
    pub rev: Option<u32>,
    /// The file that holds the claim token. The default is `<state dir>/claim-token`.
    #[arg(long, value_name = "FILE")]
    pub claim_token_file: Option<PathBuf>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SettleArgs {
    /// The request, such as `R-3`.
    pub id: String,
    /// The revision you read with `show`. Another revision is refused.
    #[arg(long, value_name = "N")]
    pub rev: u32,
    /// The act: `clear`, `resume` or `redispatch` on this server. The request's cause says which
    /// acts it admits.
    #[arg(long, value_name = "ACT")]
    pub act: String,
    /// The stage a `redispatch` resumes at. No other act takes it.
    #[arg(long, value_name = "STAGE")]
    pub to: Option<String>,
    /// Why: one line of 1 to 300 characters. It is stored and shown, with secrets redacted.
    #[arg(long, value_name = "TEXT")]
    pub reason: String,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct AckArgs {
    /// The `merge_ack` request, such as `R-3`.
    pub id: String,
    /// The revision you read with `show`. Another revision is refused.
    #[arg(long, value_name = "N")]
    pub rev: u32,
    /// Take this option of the request: its ID from `show`. Its effect must be `ack`.
    #[arg(long, value_name = "ID", value_parser = option_id)]
    pub option: Option<String>,
    /// The file that holds the claim token. The default is `<state dir>/claim-token`.
    #[arg(long, value_name = "FILE")]
    pub claim_token_file: Option<PathBuf>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ProjectArgs {
    #[command(subcommand)]
    pub verb: ProjectVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum ProjectVerb {
    /// Register a directory as a project.
    Add(ProjectAddArgs),
    /// List the projects.
    List(ProjectListArgs),
    /// Take a project off the list.
    Remove(ProjectRemoveArgs),
}

#[derive(Args, Debug, Clone)]
pub struct ProjectAddArgs {
    /// The root: an existing directory, a git repo or a plain folder. A relative path is taken
    /// from the current directory.
    pub root: PathBuf,
    /// The name: 1 to 64 characters. The default is the last component of the root.
    #[arg(long)]
    pub name: Option<String>,
    /// Run `git init` in the root before the project is added. The root must be a folder under the
    /// server's home folder that is not in a git repository.
    #[arg(long)]
    pub git_init: bool,
    /// The command ID. A retry sends the same one, and the command is admitted once. The default
    /// is a random one for each call.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ProjectListArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ProjectRemoveArgs {
    /// The project, such as `P-1`.
    pub id: String,
    /// End the project's live chat sessions first. Without it, a live session refuses the remove.
    /// A project with an active run is never removed.
    #[arg(long)]
    pub end_sessions: bool,
    /// The command ID. A retry sends the same one, and the command is admitted once. The default
    /// is a random one for each call.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SettingsArgs {
    #[command(subcommand)]
    pub verb: SettingsVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum SettingsVerb {
    /// Show each setting as a project and an agent read it: the value, its scope, what it masks.
    Get(SettingsGetArgs),
    /// Set a setting at the server, a project, an agent, or an agent in a project.
    Set(SettingsSetArgs),
    /// Remove the setting at one scope, so the next scope or the built-in applies.
    Unset(SettingsUnsetArgs),
}

#[derive(Args, Debug, Clone)]
pub struct SettingsGetArgs {
    /// One setting, such as `chat.self_turn_cap`. The default is every setting.
    pub key: Option<String>,
    /// Read as this project does, such as `P-1`.
    #[arg(long, value_name = "P-n")]
    pub project: Option<String>,
    /// Read as this agent does, such as `orchestrator`.
    #[arg(long, value_name = "ID")]
    pub agent: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SettingsSetArgs {
    /// The setting: `chat.self_turn_cap` or `chat.deny_commands`.
    pub key: String,
    /// The value as JSON text: `5`, or `'["gh pr merge"]'`. A value that starts with `-` is taken as
    /// it is, so the controller refuses it with its rule.
    #[arg(allow_hyphen_values = true)]
    pub value: String,
    /// Set it for this project only, such as `P-1`.
    #[arg(long, value_name = "P-n")]
    pub project: Option<String>,
    /// Set it for this agent only, such as `orchestrator`.
    #[arg(long, value_name = "ID")]
    pub agent: Option<String>,
    /// The command ID. A retry sends the same one, and the command is admitted once. The default
    /// is a random one for each call.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SettingsUnsetArgs {
    /// The setting to remove.
    pub key: String,
    /// The project scope, such as `P-1`.
    #[arg(long, value_name = "P-n")]
    pub project: Option<String>,
    /// The agent scope, such as `orchestrator`.
    #[arg(long, value_name = "ID")]
    pub agent: Option<String>,
    /// The command ID. A retry sends the same one, and the command is admitted once. The default
    /// is a random one for each call.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionArgs {
    #[command(subcommand)]
    pub verb: SessionVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum SessionVerb {
    /// Start the Orchestrator of a project in its main worktree.
    Start(SessionStartArgs),
    /// Send a message to a chat. It does not wait for the reply: read it with `session items`.
    Send(SessionSendArgs),
    /// Answer an approval or a question of a chat.
    Answer(SessionAnswerArgs),
    /// End the running turn of a chat. The process stays.
    Interrupt(SessionInterruptArgs),
    /// Change the model, effort, permission mode or a runtime option of this chat only.
    Set(SessionSetArgs),
    /// End a chat and stop its process.
    End(SessionEndArgs),
    /// Redact one item of a chat's display log (CLI only).
    Redact(SessionRedactArgs),
    /// List the chats, with their state, cost and process.
    List(SessionListArgs),
    /// Read the stored items of a chat.
    Items(SessionItemsArgs),
}

#[derive(Args, Debug, Clone)]
pub struct SessionStartArgs {
    /// The project, such as `P-1`.
    #[arg(long, value_name = "P-n")]
    pub project: String,
    /// The agent. The default is the built-in Orchestrator.
    #[arg(long, default_value = "orchestrator")]
    pub agent: String,
    /// The command ID. A retry sends the same one, and the command is admitted once.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionSendArgs {
    /// The chat, such as `S-1`.
    pub id: String,
    /// The message: 1 byte to 256 KiB. It may start with `-`.
    #[arg(allow_hyphen_values = true)]
    pub text: String,
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionAnswerArgs {
    /// The chat, such as `S-1`.
    pub id: String,
    /// The `seq` of the request item (read it with `session items`).
    pub seq: u64,
    /// Allow the tool call.
    #[arg(long, conflicts_with_all = ["deny", "answer"])]
    pub allow: bool,
    /// Deny the tool call, with a message of at most 1000 characters and no line break.
    #[arg(
        long,
        value_name = "MESSAGE",
        conflicts_with = "answer",
        allow_hyphen_values = true
    )]
    pub deny: Option<String>,
    /// Answer a question: `<question>=<label>`. Repeat for each question. The last `=` that has no
    /// backslash before it separates the two; write `\=` for an `=` inside either, and `\\` for a
    /// backslash before one.
    #[arg(long, value_name = "QUESTION=LABEL", allow_hyphen_values = true)]
    pub answer: Vec<String>,
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionInterruptArgs {
    /// The chat, such as `S-1`.
    pub id: String,
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionSetArgs {
    /// The chat, such as `S-1`.
    pub id: String,
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long)]
    pub effort: Option<String>,
    /// The permission mode.
    #[arg(long, value_name = "MODE")]
    pub mode: Option<String>,
    /// A runtime option: `<id>=<value>`. Repeat for each.
    #[arg(long, value_name = "ID=VALUE", allow_hyphen_values = true)]
    pub option: Vec<String>,
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionEndArgs {
    /// The chat, such as `S-1`.
    pub id: String,
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionRedactArgs {
    /// The chat, such as `S-1`.
    pub id: String,
    /// The `seq` of the item.
    pub seq: u64,
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionListArgs {
    /// Only this project's chats.
    #[arg(long, value_name = "P-n")]
    pub project: Option<String>,
    /// Also the ended chats.
    #[arg(long)]
    pub all: bool,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SessionItemsArgs {
    /// The chat, such as `S-1`.
    pub id: String,
    /// Only the items after this `seq`.
    #[arg(long, default_value_t = 0)]
    pub after: u64,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ChatRuntimeArgs {
    #[command(subcommand)]
    pub verb: ChatRuntimeVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum ChatRuntimeVerb {
    /// Fetch the managed Claude Code copy, check it against the pin, and place it.
    Install(ChatRuntimeInstallArgs),
}

#[derive(Args, Debug, Clone)]
pub struct ChatRuntimeInstallArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct GrantArgs {
    #[command(subcommand)]
    pub verb: GrantVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum GrantVerb {
    /// Give a project's Orchestrator the clear grant. It acts on nothing that is above the line.
    Clear(GrantClearArgs),
    /// End a project's clear grant. A new grant takes the next generation.
    Revoke(GrantRevokeArgs),
    /// List the grants: every row, by project, and which one is live.
    List(GrantListArgs),
}

#[derive(Args, Debug, Clone)]
pub struct GrantClearArgs {
    /// The project, such as `P-1`.
    #[arg(long, value_name = "P-n")]
    pub project: String,
    /// The command ID. A retry sends the same one, and the command is admitted once. The default
    /// is a random one for each call.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct GrantRevokeArgs {
    /// The project, such as `P-1`.
    #[arg(long, value_name = "P-n")]
    pub project: String,
    /// The command ID. A retry sends the same one, and the command is admitted once. The default
    /// is a random one for each call.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct GrantListArgs {
    /// Only this project's rows.
    #[arg(long, value_name = "P-n")]
    pub project: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct DeviceArgs {
    #[command(subcommand)]
    pub verb: DeviceVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum DeviceVerb {
    /// Print one pairing code. It works once, for 10 minutes, and a new code replaces it.
    Pair(DevicePairArgs),
    /// List the devices: live ones first, then the revoked ones.
    List(DeviceListArgs),
    /// Revoke a device. Its next call is refused. The device pairs again with a new code.
    Revoke(DeviceRevokeArgs),
}

#[derive(Args, Debug, Clone)]
pub struct DevicePairArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct DeviceListArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct DeviceRevokeArgs {
    /// The device, such as `D-1`.
    pub id: String,
    /// The command ID. A retry sends the same one, and the command is admitted once. The default
    /// is a random one for each call.
    #[arg(long, value_name = "ID")]
    pub command_id: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ApiArgs {
    #[command(subcommand)]
    pub verb: ApiVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum ApiVerb {
    /// Show `off`, `waiting for <addr>`, `listening on <addr>` or `failed`, and the key's hash.
    Status(ApiStatusArgs),
}

#[derive(Args, Debug, Clone)]
pub struct ApiStatusArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct StoreArgs {
    #[command(subcommand)]
    pub verb: StoreVerb,
}

#[derive(Subcommand, Debug, Clone)]
pub enum StoreVerb {
    /// List the backups beside the store: path, versions, time and size.
    Backups(StoreBackupsArgs),
    /// Put a backup back as the store. It refuses while the controller answers or a host is live.
    Restore(StoreRestoreArgs),
    /// Report what an upgrade needs to know, and exit 3 when it must not start. Run it with the new
    /// binary, before an install.
    CheckUpgrade(StoreCheckUpgradeArgs),
}

#[derive(Args, Debug, Clone)]
pub struct StoreBackupsArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct StoreRestoreArgs {
    /// The backup file, such as `store.sqlite.v8-v9.<utc>.bak`.
    pub file: PathBuf,
}

#[derive(Args, Debug, Clone)]
pub struct StoreCheckUpgradeArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct ControllerArgs {
    /// Milliseconds between two ticks.
    #[arg(long, default_value_t = 2000)]
    pub tick_ms: u64,
    /// Serve the network API on this address, such as `100.90.203.21:7443`. The default is the
    /// environment variable `PF_API_LISTEN`. With neither, the API is off and no key is made.
    #[arg(long, value_name = "ADDR")]
    pub api_listen: Option<String>,
}

/// Run the command line and return the exit code.
pub fn run(args: Vec<OsString>) -> i32 {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() { 2 } else { 0 };
        }
    };
    match cli.verb {
        Verb::Arm(a) => crate::arm::run(&a),
        Verb::Propose(a) => crate::controller::client::propose(&a),
        Verb::Status(a) => crate::controller::client::status(&a),
        Verb::Halt(a) => crate::controller::client::halt(&a),
        Verb::Requests(a) => crate::controller::client::requests(&a),
        Verb::Show(a) => crate::controller::client::show(&a),
        Verb::Claim(a) => crate::controller::client::claim(&a),
        Verb::Answer(a) => crate::controller::client::answer(&a),
        Verb::Clear(a) => crate::controller::client::clear(&a),
        Verb::Ack(a) => crate::controller::client::ack(&a),
        Verb::Settle(a) => crate::controller::client::settle(&a),
        Verb::Project(a) => match a.verb {
            ProjectVerb::Add(a) => crate::controller::client::project_add(&a),
            ProjectVerb::List(a) => crate::controller::client::project_list(&a),
            ProjectVerb::Remove(a) => crate::controller::client::project_remove(&a),
        },
        Verb::Session(a) => match a.verb {
            SessionVerb::Start(a) => crate::controller::client::session_start(&a),
            SessionVerb::Send(a) => crate::controller::client::session_send(&a),
            SessionVerb::Answer(a) => crate::controller::client::session_answer(&a),
            SessionVerb::Interrupt(a) => crate::controller::client::session_interrupt(&a),
            SessionVerb::Set(a) => crate::controller::client::session_set(&a),
            SessionVerb::End(a) => crate::controller::client::session_end(&a),
            SessionVerb::Redact(a) => crate::controller::client::session_redact(&a),
            SessionVerb::List(a) => crate::controller::client::session_list(&a),
            SessionVerb::Items(a) => crate::controller::client::session_items(&a),
        },
        Verb::Settings(a) => match a.verb {
            SettingsVerb::Get(a) => crate::controller::client::settings_get(&a),
            SettingsVerb::Set(a) => crate::controller::client::settings_set(&a),
            SettingsVerb::Unset(a) => crate::controller::client::settings_unset(&a),
        },
        Verb::ChatRuntime(a) => match a.verb {
            ChatRuntimeVerb::Install(a) => crate::controller::client::chat_runtime_install(&a),
        },
        Verb::Grant(a) => match a.verb {
            GrantVerb::Clear(a) => crate::controller::client::grant_clear(&a),
            GrantVerb::Revoke(a) => crate::controller::client::grant_revoke(&a),
            GrantVerb::List(a) => crate::controller::client::grant_list(&a),
        },
        Verb::Device(a) => match a.verb {
            DeviceVerb::Pair(a) => crate::controller::client::device_pair(&a),
            DeviceVerb::List(a) => crate::controller::client::device_list(&a),
            DeviceVerb::Revoke(a) => crate::controller::client::device_revoke(&a),
        },
        Verb::Api(a) => match a.verb {
            ApiVerb::Status(a) => crate::controller::client::api_status(&a),
        },
        Verb::Store(a) => match a.verb {
            StoreVerb::Backups(a) => crate::store_verbs::backups(&a),
            StoreVerb::Restore(a) => crate::store_verbs::restore(&a),
            StoreVerb::CheckUpgrade(a) => crate::store_verbs::check_upgrade(&a),
        },
        Verb::Hook(a) => crate::hook::run(a.format),
        Verb::Controller(a) => crate::controller::run(&a),
    }
}
