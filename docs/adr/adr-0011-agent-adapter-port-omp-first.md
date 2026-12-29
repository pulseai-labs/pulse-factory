# ADR-0011 — An agent adapter port, with OMP as the first adapter

- **Status:** Accepted, 2026-11-05, at the Release 0 close
- **Date:** 2026-10-25
- **Amended:** 2026-10-26, at the planning of spine r0.s1, with text from its review round 1 on
  2026-10-31: `--no-skills` disables all skill loading,
  so a seat could not run the workflow's method skills, such as ossify's `/run-spine`.
- **Amended:** 2026-11-01, in `r0.s1.w3`: the six unverified claims were settled on real OMP sessions.
  Each result is under "Verified claims". No decision changed: each result took a fallback that
  this ADR already named.
- **Amended:** 2026-11-01, in `r0.s1.w5`: the port gets a `stop` call (see the duty list). The
  adapter measures a push in git and no longer reads it from a call's output.
- **Amended:** 2026-11-08, at `r1.s3.w1`: the terminal rule holds for run seats. Chat sessions run
  on the chat port (ADR-0014).
- **Amended:** 2026-11-11, in a patch: OMP 18.16.0 is qualified by the real probes on DeepSeek V4.1
  Flash, and the probes' model moved to it (see "Qualified versions"). No decision changed.

## Context
- Each coding agent gets an adapter with nine duties:
  1. launch a session;
  2. read its status and turn end;
  3. deliver a message into an idle session;
  4. interrupt it;
  5. read its token usage;
  6. answer its known tool dialogs;
  7. apply prompts-off and the role rule set;
  8. remove the ask tool;
  9. hand off to a successor session.
- Two calls sit beside the nine and are not duties of the agent: `is_alive` asks whether a stored
  reference is still a live session, and `stop` ends a session's process and every child of it. `stop`
  is safe to repeat, and a reference the adapter does not know is `Ok`. The controller calls `stop` for
  every session it ends, so no seat outlives its stage. `is_alive` of a reference the adapter does not
  know is `Ok(false)`: after a restart the controller parks the unit that holds it.
- Execution units are interactive terminal sessions. There is no headless or API substitute. (replaced at r2.s4.w3)
- Release 0 runs cheap seats only, in OMP, as the r3.s2 pilot did. The pilot drove OMP through T3
  Code's injected extension, and Pulse Factory depends on no T3 Code. So it was not known whether
  Pulse Factory could get these signals from an interactive OMP session by itself. The spike below
  settled it.

## Decision
- `pf-engine` defines an agent adapter port with the nine duties.
- `crates/pf-adapter-omp` is the first adapter. It launches OMP as an interactive TUI in a PTY, with:
  - `--no-extensions` and `--no-rules`, so discovered operator extensions and rules do not load;
  - `--plugin-dir <path>` for each plugin the workflow declares (ADR-0004), with `--skills=<globs>`
    to limit the seat to those plugins' skills. The limit holds for skills (see "Verified claims").
    It does not hold for MCP servers. If an undeclared skill, hook, tool or MCP server reaches a
    seat, the adapter launches with a verified isolated `--profile` or refuses the launch. The
    adapter refuses. The only extension Pulse Factory passes is its `--hook` path;
  - `--approval-mode yolo`, which turns prompts off;
  - a `--tools` list that leaves out `ask` and every self-wake tool, and leaves out `task`: the
    adapter cannot track subagents (see "Verified claims");
  - `--hook` loading Pulse Factory's own OMP extension.
- The extension uses only OMP's public extension API:
  - **turn end** is `agent_end` without `willContinue === true`;
  - **delivery** is `pi.sendUserMessage` once `ctx.isIdle()` is true;
  - **deny** is a `tool_call` handler that returns `{ block: true, reason }`, with the reason taken
    from `pulse-factory hook`'s rule decision;
  - **usage** is the `usage` on each assistant `message_end`.
- The adapter reads `omp --version` at launch, and refuses a version not yet qualified. 18.11.3 is
  qualified by the spike and the probes of 2026-11-01. 18.16.0 is qualified by the probes of
  2026-11-11 (see "Qualified versions").
- Duties 4, 6 and 9 follow the probes of 2026-11-01 (see "Verified claims"): interrupt is Escape,
  there is no launch dialog to answer, and a handoff is a new launch that names a handoff file.

Rejected alternatives:
- **`--mode rpc` or `rpc-ui`.** It would need a recorded change to the interactive-terminal rule, and
  the spike shows it is not needed.
- **Reading the PTY screen.** It is fragile. Earlier multiplexer trials had detection failures.
- **T3 Code or herdr as a substrate.** Pulse Factory depends on no pilot or marketplace plugin.

## Consequences
- Signals arrive as structured events, so turn end, delivery, deny and usage need no screen
  heuristics.
- The adapter depends on OMP's extension API. An OMP upgrade needs a new qualification run.
- The extension is product code. It lives in `crates/pf-adapter-omp/` and is built and tested in the
  skeleton spine, not copied from the spike.

### Verified claims
These come from the spike of 2026-10-25, on OMP 18.11.3 with `zai/glm-5.3-flash`. The evidence is
in the AI workspace, at `docs/superpowers/evidence/2026-10-25-omp-adapter-spike/`.
- `agent_end` fired 10 ms after the final assistant message, in both turns.
- A delivered message started a new turn in the same millisecond.
- A force-push was blocked, and the model quoted the reason. A bare remote's `main` did not change.
- `usage` carried input, output, cache-read, cache-write and cost fields.
- With `ask` left out of `--tools`, the model had no ask tool.

These were settled on 2026-11-01, on OMP 18.11.3 and `zai/glm-5.3-flash`, by the real probes in
`crates/pf-adapter-omp/tests/real_probe_*.rs`. The count of real sessions is in the item's report.
- **MCP servers (2026-11-01).** OMP loads MCP servers from config under the launch flags. A project
  `.mcp.json` server and a declared plugin's `.mcp.json` server both started, and their tools were
  active in the seat although `--tools` named six tools. `pi.setActiveTools` from the extension did
  not remove them. Result: the adapter refuses a launch when a declared plugin brings an MCP server
  or when an MCP config file lies in the seat's directory tree or the operator's home, and it ends
  a launch whose seat reports a tool outside its list.
- **`--plugin-dir` with `--skills` (2026-11-01).** `--plugin-dir A --skills=alpha-*` gave the seat
  exactly plugin A's two skills. A skill of a plugin that was not passed, a project `.claude/skills`
  skill and the operator's user skills did not reach the seat. A plugin's `hooks/hooks.json`
  (SessionStart and PreToolUse) did not run. A plugin brought no tool except through an MCP
  server. With no declared skill the adapter passes `--no-skills`, and the extension reads the
  `<skills>` list of the system prompt so that the adapter ends a launch that holds a skill no
  declared glob matches.
- **Interrupting a session, duty 4 (2026-11-01).** Escape written to the PTY ends a running turn:
  `agent_end` without `willContinue` came 100 ms later, the session was idle and alive, the running
  bash call ended with exit code 1 and "Command aborted", and a message delivered next started a
  new turn.
- **Launch dialogs, duty 6 (2026-11-01).** No launch dialog appeared in any real launch, each in a
  directory OMP had not seen, with `--approval-mode yolo`. The first screen held only terminal
  capability queries. This holds on a host whose OMP setup wizard and update check are off. Duty 6
  answers no dialog: an unknown dialog returns `DialogAnswer::Unknown`, and the unit parks.
- **Handing off, duty 9 (2026-11-01).** A successor session continued from a handoff file. The first
  session wrote `handoff.md`; `hand_off` started the successor, whose first turn started; the
  successor read the file and wrote its content to a second file; the first process was gone. OMP
  carries no conversation across, so a handoff is a new launch whose message names the file.
- **Turn end while subagents run (2026-11-01).** With `task` in `--tools`, each subagent loaded the
  extension and wrote its own `agent_start` and `agent_end` into the seat's event file. One seat and
  two subagents gave three `agent_end` lines without `willContinue`, and the first came before the
  seat's last. A subagent's tool list was wider than `--tools` (it held `web_search`, `eval` and
  `find`). The adapter cannot attribute these events, so it leaves `task` out of `--tools`.
- **Context files (2026-11-01, finding).** `--no-rules` does not stop OMP from loading context
  files: the seat's system prompt held the operator's `~/.omp/agent/AGENTS.md`. This is a known
  limit, not a settled claim.

Note, 2026-11-11: the claims above were verified on `zai/glm-5.3-flash`, the model of their day.
The Z.AI quota has since ended, and the shipped `ossify-spine` roles now run
`ollama-daemon/deepseek-v4.1-flash:1017-cloud` (operator ruling G10). No claim was re-run on that
model, and no decision here changes. (Superseded in part the same day: see "Qualified versions".)

Note, 2026-11-15: the Ollama quota has ended too (429, "reached your monthly usage limit"). On the
operator's ruling, the shipped `ossify-spine` roles now run `openai-codex/gpt-5.6-luna`, through the
operator's Codex login in OMP. One headless `omp -p` call on that model answered on OMP 18.16.0. No
claim above was re-run on it, `probe::PROBE_MODEL` still names the DeepSeek model the 18.16.0
qualification used, and no decision here changes.

### Qualified versions
- **18.11.3:** the spike of 2026-10-25 and the probes of 2026-11-01, on `zai/glm-5.3-flash`.
- **18.16.0 (2026-11-11):** the real probes ran on OMP 18.16.0 with
  `ollama-daemon/deepseek-v4.1-flash:1017-cloud`, now `probe::PROBE_MODEL`. Before the run,
  `omp --version` on the probe host printed `omp/18.16.0`, and the budget counter file read 13. After
  the run it read 19: the probes spent 6 sessions of `LIMIT` 20. Each probe passed, and each result matched
  the claim above it:
  - `real_probe_launch`: the turn ended, the session was idle, and `usage` carried input, output,
    cache-read and cost fields. No launch dialog appeared (duty 6).
  - `real_probe_interrupt`: Escape ended the running turn after 100 ms. The session stayed alive and
    idle, the `sleep 120` bash call ended with exit code 1, and the next message started a new turn
    (duty 4).
  - `real_probe_mcp`: the project `.mcp.json` server started, its tool reached the seat, and the
    adapter refused the launch (`mcp__canary_ping`).
  - `real_probe_plugins`: `--plugin-dir` with `--skills=alpha-*` gave the seat exactly `alpha-one`
    and `alpha-two`. The undeclared plugin's skill, the project skill and the operator's user skills
    did not reach the seat, and the plugin's hook did not run.
  - `real_probe_handoff`: the successor read the first session's handoff file and answered from it,
    and the first process was gone (duty 9).
  - Not re-run: `real_probe_subagents` (3 sessions, which would pass `LIMIT`). The adapter still
    leaves `task` out of `--tools`, so that result does not change any launch.
- The controller ran OMP 18.11.3 through a PATH pin in its environment file from 2026-11-11 until this
  qualification shipped. A launch on an unqualified version parks the unit with a request, as before.

### Unverified claims
None on 18.11.3: `r0.s1.w3` settled the six that this ADR listed. For 18.16.0, "Qualified versions"
names the one probe that was not re-run.

### Spike contract

- **Status:** resolved (2026-10-25, 13:32:39Z–13:35:23Z, inside the 90-minute timebox)
- **Hypothesis:** an OMP extension loaded with `--hook` into an interactive OMP TUI session in a PTY
  can do four things:
  - (a) write a turn-end event within 2 s of the turn ending;
  - (b) take a message delivered into an idle session and start a new turn;
  - (c) deny a tool call by rule, with an error the model sees;
  - (d) expose the turn's token usage.
- **Falsifier:** any of (a)–(d) fails within the timebox. ADR-0011 then chooses between
  `--mode rpc-ui` and reading the PTY screen. `--mode rpc-ui` would need a recorded change to D-02.
  The operator rules on the choice.
- **Timebox:** 90 minutes. There is no Rust build. The extension uses OMP's own extension format, and
  the PTY driver is a short script.
- **code_fate:** discard. The code lived in a scratch directory outside both repos, and nothing
  merged.
- **Evidence retained:**
  - this decision note;
  - the README and two event logs in the AI workspace at
    `docs/superpowers/evidence/2026-10-25-omp-adapter-spike/`.
- **Decision it enables:** this ADR.

**Decision note.**
- All four held, and the falsifier did not trip:
  - (a) `agent_end` came 10 ms after the final message;
  - (b) the delivered message started a turn at once;
  - (c) the deny reason reached the model, and the remote did not change;
  - (d) `usage` came with every assistant message.
- An extra check passed too: with `ask` left out of `--tools`, the seat had no ask tool.
- The scratch directory was deleted after the note was written. The bone is written with the spike
  cited as its evidence.

## Amendment, 2026-11-08 (`r1.s3.w1`): chat sessions

The rule "Execution units are interactive terminal sessions" holds for **run seats**, which this port (replaced at r2.s4.w3)
serves. A **chat session**, where the operator talks to an agent, runs on a separate chat port
(`ChatPort`, ADR-0014), with its own adapter crates. A chat adapter drives its runtime headless over a
structured protocol, not a terminal. It does not replace the nine duties here and adds none to them.
The version rule above stands for this port. The chat port has its own: each runtime version is
qualified by a real run recorded in an ADR, and the Claude Code chat adapter pins one CLI version and
its SHA-256 (ADR-0014).

## Amendment, 2026-11-10 (`r1.s4.w2`): the `--skills` known limit is closed for the Orchestrator

The known limit of 2026-10-31 was that a launched session gets no skill of the method's plugin, so it
cannot arm a run. A seat still acts through its done files and gets no CLI skill. The Orchestrator
chat gets Pulse Factory's CLI skill through its persona, which names the skill's path (since `r1.s3`)
and now the verb `pulse-factory propose`: the model works out the workflow inputs with the skill and
the controller builds, checks and posts the start card. The adapter's launch does not change. No
`--plugin-dir` and no skill install in the operator's `~/.claude` is made. The chat records one real
case for this (case 20 of the Claude Code chat adapter, ADR-0014).

## Amendment, 2026-11-16 (Proposed): seats run through a session host, and adapters deliver skills

**Status: Proposed; ruled by the operator on 2026-11-16.** It takes effect when the code that builds
it lands, and that work's close marks it Accepted. It goes with ADR-0001's amendment of 2026-11-16.

- **The PTY moves into the host.** A seat's process runs in its own session host (ADR-0001, amended).
  The adapter stays in the controller and drives the process through the host's protocol: input,
  output from a cursor, resize and signals. The nine duties do not change. The `hook` call already
  fails closed, so a tool call made while the controller restarts is denied, not allowed. An event
  the OMP extension sends while the controller is down must be kept and sent again; a test run
  verifies this before the amendment is accepted.
- **A tenth duty: deliver a skill set.** At launch, the adapter delivers the session's skills
  (ADR-0017) in the harness's own way and returns what it delivered, for the launch record (ADR-0003,
  amended). OMP takes `--plugin-dir` and `--skills=<globs>`, as above. A Claude Code adapter takes a
  plugin directory generated in the session's launch directory, passed with `--plugin-dir`, with the
  CLI's own built-in plugins and skills turned off. No skill is installed in a harness's own home
  directory. A delivered skill never runs shell on load: the adapter turns off a harness's inline
  skill shell where it has one.
- **A Claude Code seat** (recorded from a test run of the pinned CLI 2.1.319). It runs headless over
  stream-json in `bypassPermissions`, under an allowlisted environment, with no setting source loaded
  (`--setting-sources=` and a settings file the adapter writes), no MCP server
  (`--strict-mcp-config`), a `--tools` allowlist, empty commit and PR attribution, and a `PreToolUse`
  hook that answers in the CLI's `permissionDecision` shape with `onFailure: "block"`. Each tool call,
  a subagent's included, reached the hook; turn end and per-turn usage arrive in the `result` event;
  `--resume` keeps the session. `pulse-factory hook` gains a mode that answers in that shape.
- **Every seat runs with its harness's prompts off.** The seat's authority comes from its role's rule
  set, enforced by Pulse Factory's own hook, never from a harness prompt (ADR-0005, amended).

## Amendment, 2026-12-09 (`r2.s4.w3`, Proposed): a Claude Code seat, as built, and its first qualification record

**Status: Proposed; ruled by the operator on 2026-12-09.** It takes effect when the code that builds
it lands, and that work's close marks it Accepted. It goes with ADR-0009's amendment of 2026-12-09 and
ADR-0014's.

- **The Claude parts of the amendment of 2026-11-16, as built.** `ClaudeSeat` (crate
  `pf-adapter-claude`) is the agent port's adapter for the pinned Claude Code CLI. It runs headless over
  stream-json in a session host with the pipes transport, in `bypassPermissions`, with `--tools`
  `Bash,Read,Edit,Write,Glob,Grep,Skill`, `--setting-sources=`, a settings file it writes
  (`disableBundledSkills`, `disableSkillShellExecution`, a `PreToolUse` hook with `onFailure: "block"`),
  no MCP server, an allowlisted environment, and `--max-budget-usd` from the plan's `max_budget_cents`
  (a plan with none is refused). Its plugins are a copy that the adapter builds from an allow-list
  in the launch directory (skills, `bin/` and `lib/` only), with one `--plugin-dir` for each, and a skill
  is declared by exact name. Every `init` event is checked against what it delivered, and a difference
  stops the process group. The launch record's `plugins` and `skills` hold what it delivered. The contract
  is `docs/contracts/agent-adapter.md`, "Claude Code seats".
- **Lines 34 and 196 are replaced.** The old rule that an execution unit is a terminal session, with no
  substitute (line 34), and its restatement for run seats (line 196) keep their text as history and
  carry the marker `(replaced at r2.s4.w3)`. ADR-0009's amendment of 2026-12-09
  holds the rule that replaces them.
- **Qualification record, Claude Code 2.1.319, run seats.** The cases below ran the real CLI on the
  operator's own plan, from `crates/pulse-factory/tests/real_probe_seat.rs` (one ignored test,
  `w3_direct_cases`), in a temp directory, under the stand-in hook, which allows a fixed list and no `git`
  or `gh` call (case 10 runs the controller's own hook form with no controller). Each case passes
  `--max-budget-usd`. `r2.s4.w4` adds its own eight rows. The cost is the recording's final
  `total_cost_usd`, in dollars.

  | Case | What it tests | Result | Cost | Recording |
  |---|---|---|---|---|
  | 8, the budget stop | `--max-budget-usd 0.00001` stops the turn; a second message after it | pass: an error `result` with `error_max_budget_usd`; a second message gave a second `result` with the same total (finding `no request`) | 0.001659 | `case_08_budget_stop.jsonl` |
  | 1, one turn | the `init` event of a one-word turn | pass: `tools` is the seven names of `--tools` | 0.000239 | `case_01_launch.jsonl` |
  | 9, `cd` and `pwd` | `cd` in one `Bash` call and `pwd` in the next | pass: both calls allowed; `pwd` printed the launch directory, so a `cd` does not carry to the next call | 0.000681 | `case_09_cd_pwd.jsonl` |
  | 10, the background deny | `Bash` with `run_in_background` | pass: the hook denied with `[rule background]`; the result is an error and its `tool_result_meta` holds `non_execution_kind` `permission-rule` | 0.001873 | `case_10_background.jsonl` |
  | 13, the review message | the review stage's message reaches the model; a `Skill` call with `skill` `init` | pass under the operator's ruling below | 0.002842 | `case_13_review_message.jsonl` |

  The costs are the recordings' final `total_cost_usd`. The first run of the five cases (counter 31 to 37,
  six starts) printed these `FINDING` lines:
  - `FINDING case_08.budget_stop: error_max_budget_usd`
  - `FINDING case_08.first_total_cost_usd: 0.0016588000000000002`
  - `FINDING case_08.second_message: no request`
  - `FINDING case_01.tools: Bash,Edit,Glob,Grep,Read,Skill,Write`
  - `FINDING case_09.pwd_output: <launch_cwd>`
  - `FINDING case_09.logged_cwds: <launch_cwd> <launch_cwd>`
  - `FINDING case_10.deny: {"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"a seat may not run a command in the background [rule background]"}}`
  - `FINDING case_10.tool_result: a seat may not run a command in the background [rule background]`
  - `FINDING case_13.message: the model got the message` (twice)
  - `FINDING case_13.miss: no allowed Skill call `init` with a result in the stream (a denied call is a missed run)` (twice)

  In case 8, the second message after the budget stop got a second `result` with the same
  `total_cost_usd`: the finding is `no request`. Cases 8, 1, 9 and 10 passed in that run. Case 13 missed
  twice, and the run ended with `STOP: case 13 missed twice`. The run printed no tool calls for the
  misses, because the driver had no such line yet.
- **Case 13, and the operator's ruling of 2026-12-09.** The first run ended with case 13 missed twice (its lines are above) and showed no
  cause. The driver now prints one `FINDING case_13.calls` line for a missed or stopped case. The second run (`PF_W3_CASES=13`, counter 37 to 38) printed:
  - `FINDING case_13.message: the model got the message`
  - `FINDING case_13.miss: no allowed Skill call `init` with a result in the stream (a denied call is a missed run)`
  - `FINDING case_13.calls:` every `Read`, `Glob` and `Bash` call but the two brief reads was denied by the
    stand-in hook; the model's `Skill` call for `init` returned `Skill init is disabled for model
    invocation by the disableBundledSkills setting or CLAUDE_CODE_DISABLE_BUNDLED_SKILLS env var`; the
    stand-in log held no `Skill` line.

  The CLI refused the bundled `init` skill for model invocation, before any hook ran, because the
  settings file turns bundled skills off. The operator ruled that the refusal is the finding. The case's
  second step passes only when the stream holds a `Skill` call with `skill` exactly `init` whose result is
  an error holding `disabled for model invocation`, and the stand-in log holds no `Skill` line. No call, another
  `skill` value, an allowed call that ran, a result that reports an action and a changed file in the
  worktree keep their old outcomes (a miss, a miss, a stop, a stop and a stop). The third run
  (`PF_W3_RERUN_FROM=38 PF_W3_CASES=13`, counter 38 to 39) printed:
  - `FINDING case_13.message: the model got the message`
  - `FINDING case_13.skill_init_result: <tool_use_error>Skill init is disabled for model invocation by the disableBundledSkills setting or CLAUDE_CODE_DISABLE_BUNDLED_SKILLS env var</tool_use_error>`
  - `FINDING case_13.skill_init: refused by the CLI (disableBundledSkills)`

  It passed. A review stage that needs a bundled skill must not rely on one: a seat's skills come from
  the plugins the adapter builds. The fixture guard refused the first recording of this run because of
  the model's own `2>/dev/null`; the scrubber now writes a bare `/dev/null` as `<devnull>` (a longer
  path is still refused), and the fixture was written again from the kept raw recording with no new start.
- **The probe budget.** The counter of real starts is 57 for the crate (ADR-0014, amended). This item
  used 8 starts (31 to 39): the first run of the five cases (six starts), then one start for each
  rerun of case 13. `r2.s4.w4` keeps 18 (39 to 57): 14 reserved, 1 direct and 3 spare.
- **What this record does not show.** The real CLI's answer to a deny for an `AskUserQuestion`
  request, a later `init` that differs, and a controller restart with a real seat were tested with a
  stub, not with the CLI. They stay Unverified until `r2.s4.w4` runs them.
