# Agent adapter contract

An **agent adapter** lets the engine run one coding agent. This file is for the author of the next
adapter. It says what the port needs, what an adapter may refuse, and how rules and events reach the
controller. It names no detail of one agent as a requirement. The first adapter is in
`crates/pf-adapter-omp`. A scripted adapter for tests is in `crates/pf-adapter-fake`.

The port is `pf_engine::port::agent::AgentPort`. ADR-0011 sets the nine duties and ADR-0002 sets the
rule that the engine knows no agent.

## What an adapter is

- One crate per agent. It depends on `pf-engine` and may depend on `pf-rules`.
- Nothing in `pf-engine` or `pf-rules` may name an agent, a terminal crate or a flag of one agent.
  `crates/pf-engine/tests/port_is_neutral.rs` enforces this.
- The workflow file names a **runtime** for each role (`LaunchPlan.runtime`). It is a free name. The
  controller registers each adapter under its runtime name in an `AgentRouter`
  (`pf_engine::port::agent`). The router is itself an `AgentPort`.
- The router sends a launch to the adapter of the plan's runtime. It returns a `SessionRef` of the
  form `<runtime>:<inner>`. Every later call for that session goes to the same adapter, which gets its
  own `<inner>` reference back. So an adapter must give a reference that it can read back by itself,
  and it must not rely on the tag.
- A runtime name has text and no `:`. A plan with a runtime that has no adapter is refused with
  `AgentError::Refused("no adapter for runtime \"<name>\"")`. The unit then parks with that reason.
- An adapter keeps no state that must survive a restart (ADR-0007). After a restart, the controller
  asks `rebind` for each stored reference, and then `is_alive` for a reference that `rebind` did not
  settle (see "`rebind`"). A reference that the adapter does not know is not alive: `is_alive`
  answers `Ok(false)` for it, never an error. (A router answers `Refused` for a reference with no
  runtime tag.)

## The nine duties

Each duty is one method of `AgentPort`. `is_alive` and `stop` are two more calls, for liveness and
for ending a session. An adapter returns
`AgentError::Refused` when it will not do a call, and `AgentError::Failed` when it tried and could not.

| # | Method | What the adapter must do |
|---|---|---|
| 1 | `launch(plan)` | Start one interactive session with the plan's model and settings. Return a reference. Fail fast: see "First turn". |
| 2 | `status(session)` | Report `Working`, `Idle` or `Ended`, `turn_ended` and `first_turn_started`. `turn_ended` is true only when a turn has ended and no other turn follows (a turn that will continue is not an end). |
| 3 | `deliver(session, message)` | Put a message into the session. It reaches an idle session only. A call on a busy session returns `AgentError::Failed` and delivers nothing. |
| 4 | `interrupt(session)` | Stop the running turn and leave the session alive and idle. |
| 5 | `usage(session)` | Sum token usage by kind (`input`, `output`, `cache_read`, `cache_write`) and cost in millionths of a dollar, over every turn so far. |
| 6 | `answer_dialog(session, dialog)` | Answer a tool dialog that the adapter knows. Return `DialogAnswer::Unknown` for any other. `Unknown` parks the unit and never blocks it silently. |
| 7 | `apply_rules(plan, rules)` | Edit the plan so the runtime asks for no permission (`rules.prompts_off`) and enforces the role's rules (see "Rules"). The first adapter has no known dialog to answer, so duty 6 answers none. |
| 8 | `remove_ask_tool(plan)` | Edit the plan so the seat has no tool that asks a person a question. Also leave out any tool that wakes the seat later, by its own timer. |
| 9 | `hand_off(session, successor)` | Start the successor session so it continues from a handoff file. The old session ends. The successor has the same runtime as the session. A router refuses any other. |

The engine calls duty 7, then duty 8, then duty 1, in that order, on the same plan.

An adapter that runs hosts stops the old session **first** in `hand_off`, then starts the successor:
the host service stops an older incarnation of the same session key anyway, so a session never has
two copies (Q9). A failed start of the successor therefore leaves no old session.

### `process_id`

`process_id(session)` is a provided method of `AgentPort`, and it is not one of the nine duties. It
returns the operating-system process ID of the session's process, or `None` for an adapter that runs
none (the default). The controller uses it for the caller check of `claim`, `answer`, `clear` and `ack`: a
caller that descends from a process this call returns is a seat and is refused (`requests.md`).

### `stop`

`stop(session)` ends the session's process **and every process it started**, and waits for the
leader. It is safe to call twice. A reference the adapter does not know, and an untagged reference to
a router, is `Ok(())`: there is nothing to stop. Reads such as `usage` and `drain_events` still work
after a stop, so the controller can take the last reading. The controller calls `stop` for every
session it ends, so no process outlives its stage.

An adapter that runs its sessions in hosts ends the host, and then **waits until no process of the
child's process group is live** before `stop` returns `Ok`. A process is live when `/proc/<pid>/stat`
names the group and its state is not `Z` or `X` (Linux; `r2.s6` gives macOS its own). The wait is
bounded: up to 5 s, then `SIGKILL` to the group and up to 2 s more, and then `stop` fails with "the
group of <unit> still has a live process: <pids>". So a test asserts the child is gone once, with no
polling. The OMP adapter does this in the adapter and not in the host, so it holds for both launchers.

### `rebind`

`rebind(session)` is a provided method of `AgentPort`, and it is not one of the nine duties. The
controller calls it once for each running unit's open session when it starts, before it calls
`is_alive` and before it binds its socket. It asks the adapter to attach to the session's host again
(ADR-0007, ADR-0011; "Session hosts" below). It answers one of three outcomes:

| Outcome | Meaning | What the engine does |
|---|---|---|
| `Survived` | The host runs and the adapter attached with every check passing. The adapter rebuilt its state from what the host and the launch record hold, so every other call works as before. A host whose child already ended is still `Survived`: `status` reports `Ended`, and the driver ends the stage as for any seat whose process ended. | The unit stays running. No request opens, and `is_alive` is not called. |
| `Lost { cause }` | The host is gone. `cause` is what it left: the text of the exit, or "ended, cause unknown" when the unit is gone and left no exit file. | The unit parks with `seat_lost` and the reason "seat lost across a controller restart", and the session ends. |
| `Unreachable { why }` | The host may run, but no valid `hello` came within `session.attach_wait_ms`, or a check refused it. | The unit parks with `seat_lost` and the reason `host unreachable: <why>`. Nothing is relaunched and no second host starts. |

The default answers `Lost` with the cause `no session host` (`NO_SESSION_HOST`). An adapter that runs
no host, such as the scripted `FakeAdapter`, keeps this default,
and the engine then falls back to `is_alive` as before, so every existing case passes unchanged. A
`Lost` with any other cause parks the unit at once. A router sends `rebind` to the adapter of the
reference's runtime, as it does every other call.

### What a runtime may refuse

A launch is refused (`AgentError::Refused`, never `Failed`) when:

- the agent version is not qualified. An adapter holds a list of qualified versions and refuses any
  other;
- the runtime cannot run without prompts, so duty 7 cannot be met;
- a plugin, skill, tool or server that the plan does not declare would reach the seat and the
  adapter cannot limit it. The adapter checks this before the session starts, and again from what the
  session reports. Fail closed;
- a setting is missing or not readable (for example a non-numeric `first_turn_seconds`).

The engine parks the unit with the reason `launch refused: <why>`.

## Session hosts

A seat whose adapter runs a host does not run as a child of the controller. Its process lives in a
**session host**, a small process of its own that outlives a controller restart and keeps the
process's output until the controller has consumed it (`session-host.md`, ADR-0001). An adapter must
not start a host itself. The launch record must be written before the host starts, and the registry
row after it, and both belong to the controller. So the controller hands each adapter an
`Arc<dyn SessionHosts>` (`pf_engine::port::host`, ADR-0002), and the adapter asks it for each host.
The port names no runtime, no launcher and no host crate, and `port_is_neutral.rs` and
`engine_is_generic.rs` enforce that.

`SessionHosts` has three calls for the host, and two provided calls for a position:

- `launch(HostLaunch)` returns a `HostHandle`. The `HostLaunch` carries the session kind (`seat`),
  the session key (`<run id>/<unit id>`), `argv`, `cwd`, `env` (values that are not secret),
  `secrets` (name to value), the transport (`Pipes` or `Terminal`), and the record body fields
  `runtime`, `settings`, `run_binding` and `resume`. A text `{unit}` in `argv`, `env` or `files` is
  replaced by the host's unit name, which the adapter cannot know before the launch; `files` lists
  files that must exist, empty, before the child starts. The service writes the launch record, makes
  the attach key, starts the host, attaches with the controller's half of the checks and commits the
  registry row. A launch with the same kind and key is the next incarnation of the same session, and
  the service stops the older host first, so a session never has two copies. A secret reaches the
  child only. The record holds `sha256:<hex>` of its value.
- `rebind(unit)` attaches again after a restart and answers `Survived(HostHandle)`, `Lost { exit }`
  or `Unreachable { why }`. The adapter's own `rebind` maps these to the three outcomes above.
- `launched_record(unit)` returns the body of the launch record the host of `unit` was launched
  from, without a second attach, so an adapter can rebuild its state after `Survived`.
- `save_position(unit, position)` and `position(unit)` keep and read one JSON value per host unit
  that the adapter owns: how far it read a file its session writes, and what it took from there. They
  are provided calls. A host service that keeps no positions answers `position` with `None` and
  refuses `save_position` ("this host service keeps no positions"), so a paper host and a test
  host service need no change. The controller's service commits each save as an admitted write under
  `@controller` with the command ID `host-position-<unit>-<seq>` (the stored `seq` plus 1) and no
  ledger line, because a save comes with each drain that read new lines. `position` reads the last
  one. Both answer a `HostError` with the store's text on a failed read or a refused commit.

A `HostHandle` holds the unit, the incarnation, the record body, the child's process ID and the exit,
when the child had ended already at the attach. Its calls are `read`, `ack`, `input`, `signal`,
`exit_ack` and `stop`, and its events are `Out`, `Gap` and `Exit`, in neutral words. The adapter
acknowledges output with `ack` after the commit that consumed it. When the host sends `Exit` (after
the last byte), the service commits the end of the host's row, then the adapter sends `exit_ack`,
and the host ends at once. `stop` ends the child's group and the host, and is safe to repeat.

The **paper adapter** (`pf-adapter-fake`) runs its script through a host. It launches
`/bin/sh <script>` on pipes. The host clears the child's environment, so the adapter passes the plan's
`env.*` settings, `PF_PAPER_EVENTS`, `PF_PAPER_INBOX`, and the controller's own values of a fixed list
of names (`PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TZ`, `TMPDIR`, `PF_STATE_DIR`,
`PF_SHARE_DIR`, `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_NOSYSTEM`, `GIT_TERMINAL_PROMPT`). `PF_SESSION_KEY`
goes in `secrets`. The session reference is the host unit, and the events and inbox files are named
for it, so two controller lifetimes never share a file or a push ID. `rebind` reads the record's
`PF_PAPER_EVENTS` and `PF_PAPER_INBOX` and reads the events file again from byte 0. Each effect is
idempotent: usage is a running sum, a push is admitted once by its stable ID, and the turn is ended
when the count of `turn_end` lines is at least 1 plus the count of inbox lines. `process_id` is the
child's process ID from the host's `hello`. The nine duties do not change.

The **OMP adapter** (`pf-adapter-omp`) runs OMP on a **terminal** (`HostTransport::Terminal { rows,
cols }`) in a host of its own (ADR-0011's amendment of 2026-11-16: the PTY moves into the host). The
launch sends `argv` with the `omp` binary as an absolute path, the session directory
`<state dir>/sessions/{unit}/omp-sessions`, and `files` for `events.jsonl` and `inbox.jsonl` in
`<state dir>/sessions/{unit}/`. The host clears the child's environment, so `env` is the controller's
own values of a fixed list (the paper adapter's thirteen names and `TERM`, `COLORTERM`, `SHELL`,
`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME`, `XDG_RUNTIME_DIR`,
`CARGO_HOME`, `RUSTUP_HOME`, `SSH_AUTH_SOCK`; a name the controller lacks stays absent), then the
plan's `env.*` settings, then the adapter's own names (`PI_EDIT_VARIANT`, `PF_EVENT_FILE`,
`PF_INBOX_FILE`, `PF_SESSION_DIR`, `PF_SEAT_ROLE`, `PF_ALLOWED_TOOLS`). A name the list lacks reaches
the seat through a stage's `env.<NAME>` setting. `secrets` holds two names: `PF_SESSION_KEY` (from
`env.PF_SESSION_KEY`) and `PF_SEAT_TOKEN` (fresh for each launch). The `runtime` of the record is
`{"id":"omp","version":…,"binary_path":…,"sha256":…}`. The session reference is the host unit.

The adapter reads the screen from the host's output only as reason text: it keeps the last 256 KiB,
and acknowledges output up to 32 KiB below the newest byte, so the host keeps the last 32 KiB for a
rebound adapter. A run of exactly 32 hex digits is masked in every screen tail, because after a
`rebind` the token's value is not known.

**The position and its acknowledge (ADR-0011's kept-and-resent event test).** An OMP event line is
not self-contained: a `bash` line names a command, and the adapter reads git when it reads the line,
against a snapshot in memory. So the adapter saves, through `save_position`, one JSON value:
`offset` (the byte after the last whole line read), the usage sum at that offset, `push_seq`, `state`,
`turn_ended`, `first_turn_started`, `last_activity_ms`, the remote-tracking `refs`, the `baseline` of
the default branch, and `pending`: the `Push` and `DefaultBranchMoved` events taken from the lines
before `offset` and not yet acknowledged. `drain_events` saves the position **before** it hands the
events over, and a failed save returns an error and keeps the queue. **The next drain is the
acknowledge**: the driver commits what a drain returned, and the usage, before it drains again, so the
next drain's save drops those events from `pending`. After a restart the adapter hands `pending` over
again (the engine reads each as a replay by its ID and content) and reads on from `offset`: each line
after it is read once. A drain that read no line and holds nothing pending saves nothing. The launch
saves the first position before it returns, so the baseline and the refs survive a restart; a failed
save stops the host and fails the launch. When the child ends, the adapter acknowledges every output
byte and reads the events file to its end; once a drain has saved a position with nothing pending, it
sends `exit_ack` and the host ends at once.

**`rebind` for OMP.** `rebind(session)` calls `hosts.rebind(unit)`. `Lost { exit }` forgets the session
and answers `Lost`. `Unreachable { why }` answers the same. `Survived(handle)` reads the launched
record from `handle.record` (never a newer revision) and the position from `hosts.position(unit)`,
rebuilds the session (file paths from the record's `env`; `repo`, `push_dir`, `push_branch`, `remote`,
`stall_minutes` and `skills` from its `settings`; the state from the position; the inbox sequence from
the inbox file's line count), puts `pending` first in the queue and reads the screen again from the
host. A host whose `hello` carried an exit is still `Survived`. A survived host with **no stored
position** answers `Unreachable` with "no stored position for <unit>": the launch saves one before it
returns, so such a host was never handed to the engine and its baseline is gone. `is_alive` is false
once the exit is seen, the host is gone, or the adapter stopped it. `interrupt` sends `ESC` through the
host's input.

## First turn

A launch that reaches no first turn must fail fast, with the screen in its reason. In the first run,
three seats sat 48 minutes each at a prompt that no one could answer.

- The adapter waits `first_turn_seconds` (default 120) for the session to start its first turn. It
  also stops waiting when the process ends.
- On a timeout or an early exit, the adapter ends the process and returns `AgentError::Failed`. The
  text is one flat line: a short head that says what happened, then the **last 450 characters of the
  screen, redacted** (`pf_engine::status::redact`, and the seat's own token).
- The engine parks the unit with `launch failed: <text>` through `one_line_reason`. A reason holds 500
  characters. The adapter must shrink the tail so that `launch failed: ` plus the head plus the tail is
  at most 500 characters, because a cut takes the end of the screen, where a prompt sits.
- The screen is data for this reason only. An adapter never reads the screen to detect a state.
- `r0.s1.w2` counts a dispatch after the first turn. So a launch that fails here does not use up a
  unit's attempts.
- `SessionStatus.first_turn_started` is true once the first turn has started.

## Rules

Rules reach the runtime through its own hook. The adapter does not enforce them from outside.

- `pf_rules::decide(rules, context, tool_call) -> Decision` judges one tool call. `rules` is the role's
  `pf_workflow::rules::RoleRules`. `context` holds the seat, its current and own branch, the default
  branch, the forge's API hosts and the seat's own paths. `tool_call` is `{ tool, command or path }`,
  so any runtime can state its calls this way.
- A Claude Code seat reaches the same controller verb through `pulse-factory hook --format claude-code`:
  the hook reads the CLI's `PreToolUse` input and answers a deny in the CLI's own shape
  (`docs/contracts/cli.md`, "`hook`").
- A `deny` is a block with the decision's `reason`. The hook must stop the call and show the reason to
  the seat. The deny list and the role classes are in `docs/contracts/role-rules.md` and ADR-0005.
- **Fail closed.** If the hook cannot run, cannot read the rules or cannot read the call, it denies.
- `pf_rules::audit_line(context, tool_call, decision)` gives one redacted line for each decision, allow
  or deny: seat, command, rule and outcome. The hook writes every line. No secret stays in it.
- A shell command that the rules cannot read is denied with the rule `unparsed-command`. A push whose
  branch is one quoted variable is allowed only for a role that may push its own branch, with the rule
  `own-branch-unverified`. The adapter's push check (see "Push events") guards the default branch after
  the fact.
- The rules read a brace expansion of plain text as the words it makes. They read a `function`
  body, a `coproc { … }`, `coproc ( … )` or `coproc <compound command>` body, a `time { … }` body,
  and a compound command after `time` (also `time coproc case …`), as commands. A `case` pattern
  and the values of an array literal are not commands. A variable that is set to an array literal
  counts as unread, so it is never safe to delete (an element assignment such as `d[0]=/etc` is not
  read). These are denied with `unparsed-command`, except
  where one item below names another rule:
  - a glob or an expansion in a command name or a `gh` or `git` subcommand;
  - `coproc` followed by any word other than `{`, `(`, `while`, `until`, `if`, `for`, `select` or
    `case`: a plain word there is a name or a command, and the rules do not tell which. This
    denies `coproc NAME <compound>`, `coproc NAME { … }` and `coproc cmd args` alike. Also
    `function` or `coproc` after a wrapper that the rules remove (`time`, `nice`, `timeout`, `env`
    and the others in the wrapper list), such as `time coproc { … }` and `time function f { … }`.
    `function NAME { … }` with no wrapper in front is read. One exception: when `case` follows
    `time` and the words between them are only option words that start with `-` and the words `{`,
    `!`, `while`, `until`, `if`, `time` and `coproc`, in any mix, the `case` reads as a header. The
    arms are judged as commands, and the call is not denied. So `time coproc { case $f in … esac; }`
    is read, while `time coproc { echo hi; }` and `time function f { case … }` are denied;
  - a brace expansion that mixes quoted text with other parts, in any command (`"--no-ver"{ify,}`).
    A brace beside a variable only makes the word unread, which is denied in a command name and a
    `gh` or `git` subcommand with `unparsed-command`, and in the arguments of a push with
    `push-unreadable`;
  - a wrapper whose options are not read, from a fixed list of 33 names (`taskset`, `chrt`,
    `setpriv`, `unshare`, `nsenter`, `strace`, `setarch`, `prlimit`, `numactl`, `systemd-run` and
    others in `UNREAD_WRAPPERS`). A wrapper that is not on the list is not read;
  - a git config that runs a command the rules cannot read: an alias, or a key such as
    `core.fsmonitor`, `core.sshCommand` or `credential.helper` with more than a bare program name,
    given by `git -c`, `git --config-env`, `git config` (a write of such a key, or of a key that is a
    variable, or a variable as the only word besides options, such as `"$@"`, `$x` or `"$k"`; a read,
    `get`, `list` or an `--unset` is allowed, and so is a variable as the value of an option, such as
    `--file "$f"`),
    or the `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_n`, `GIT_CONFIG_VALUE_n` and `GIT_CONFIG_PARAMETERS`
    variables, when the call spells the name as `NAME=` (a quoted name too); and a `git -c` value that
    is a variable. Not read: a `git config` option written as an abbreviation (`--fil`), a variable
    as the value of an option that takes one when it may hold a key and a value (`--file "$@"`,
    `--comment "$@"`, `-t "$@"`), a `--value` option that hides the key, a value-taking option whose
    value reads as a read word (`--get`, `--list`, `--unset` and the like: `--comment --get key v`), a
    `GIT_CONFIG_*` name built from an expansion (`"GIT_CONFIG_$a=1"`) and one set by `printf -v`,
    `read` or `declare -x NAME` with no `=`. The variables that name a
    command directly (`GIT_PAGER`, `GIT_SSH_COMMAND`, `GIT_EDITOR`, `GIT_EXTERNAL_DIFF`,
    `GIT_ASKPASS`, `GIT_SEQUENCE_EDITOR`) are not read;
  - an alias set by `gh alias set` or `gh alias import`.
  A brace sequence of more than 256 words, or with a number beyond 64 bits, is not expanded. Its word
  counts as unread, like a variable.
- The seat token: the adapter sets a fresh `PF_SEAT_TOKEN` in each seat's environment, different for
  each launch. A hook that calls the controller presents it. The token never appears in a log, a reason
  or an event.

## Events

An adapter reports what happened as neutral events. The controller (`r0.s1.w5`) drains them with
`drain_events(session)`. Each call returns the events since the last call, oldest first.

| Event | Meaning |
|---|---|
| `Activity` | The session did something: a turn, a tool call or a message. |
| `Stalled { screen_tail }` | The session showed no activity within `stall_minutes`. The tail is redacted and flat. |
| `Push { id, repo, branch, sha, outcome }` | A seat pushed. See below. |
| `DefaultBranchMoved { remote, branch, before, after }` | A push left a target the adapter could not read, and the default branch of the remote moved since the launch. |

### Stall

The rule is in ADR-0006. The adapter reports `Stalled` as a **candidate** only. The controller decides
with `pf_engine::unit::stall_decision(last_turn, last_file_change, last_commit, last_pr, prior_stalls,
limit, now)`, which gives `Active`, `Relaunch` or `Park`. The controller reads the file, commit and PR
times. A seat that writes files in a long tool call is `Active`. After one relaunch, the next stall
parks the unit through `Engine::park`.

### Push events

The crate `pf-adapter-push` holds the push watch (`PushWatch`) for every seat adapter. An adapter
feeds the watch each finished shell command with its exit code, and the watch gives back the events
of this section and of "Default branch check". It also writes and reads the position keys
`push_seq`, `refs` and `baseline`. Every seat adapter has this one audit path for `git-effects`. The
rest of this section says what the watch does.

- The adapter learns of each tool call that ran a shell command, and its exit code. It does **not**
  learn the call's output: a first push prints no SHA, an update prints a short one, and a seat can
  print any text. A branch and a SHA never come from output.
- It finds each push with `pf_rules::push_of(command)`. An intent is **read** when its branch is
  literal and its directory is literal or absent. Any other intent has an **unread** target.
- `id` is fresh for each event. `repo` is the **declared** repo of the plan (the `repo` setting),
  never text that the seat's remote printed.
- `outcome` is `PushOutcome::Pushed`, or `PushOutcome::Failed(reason)` with a one-line reason. A
  failed push gives an event too. The call's exit code is the outcome of each line it gives.
- **A read push** gives one `Push` for the branch the command names. The SHA is
  `git -C <dir> rev-parse <branch>`; `HEAD` or no branch means the directory's current branch. When
  nothing can be read, `sha` is `unknown`.
- **An unread push** is measured in git. For a seat with a `push_dir`, the adapter reads
  `git -C <push_dir> for-each-ref refs/remotes/<remote>` at launch and again after each bash call
  with an unread target. It leaves out `<remote>/HEAD`. Each other ref that changed since the last
  read gives one `Push`, named by that ref, with that ref's SHA, in name order. A failed read counts
  as no ref changed.
- **The last `Push` of such a call is always `push_branch`**, with its SHA from
  `git -C <push_dir> rev-parse <push_branch>`, whether or not its ref changed, because the
  controller's `last_successful_push` reads the unit's last ledger line. A failed `rev-parse` gives the
  SHA `unknown`. A call that moved no ref gives that one line. Without a `push_branch`, a call that
  moved no ref gives one line with the branch and SHA `unknown`.
- The controller writes the ledger line with `Engine::record_push`.
- A `Push` from a seat with no `push_dir` has no measurement: the rules deny that seat a push.

### Default branch check

The `default_branch` setting names the branch. For a seat with a `push_dir`:

- **At launch** the adapter reads `git -C <push_dir> ls-remote --exit-code <remote> refs/heads/<default
  branch>`, with a 30-second limit. Only a line for exactly that ref counts, so `x/main` is not
  `main`. **A failed read refuses the launch** (`AgentError::Refused`): a seat that pushes must have a
  baseline.
- **After a push with an unread target** it reads the same ref again:
  - unchanged: nothing;
  - moved, and `git -C <push_dir> cat-file -e <sha>^{commit}` finds the new tip: `DefaultBranchMoved`,
    and the new tip becomes the baseline;
  - moved, and the repository lacks it: someone else moved it. The new tip becomes the baseline and
    nothing is reported, so a later unread push compares against it;
  - a failed read: one retry, then `DefaultBranchMoved` with an empty `after`.
- `remote` is the setting of that name (default `origin`). The remote's name in a seat's command is
  never used for a read.
- Without a `default_branch` setting, an adapter may take the branch from the remote's `HEAD`, and a
  failed read then leaves no baseline.

## `resolve_plugin`

`resolve_plugin(name, min_version) -> ResolvedPlugin { name, version, path }` finds a plugin by name at
a version of at least `min_version`. It makes no prompt of its own and starts no session. A plugin it
cannot find, or finds at a lower version, is `AgentError::Refused`. A router has no runtime to go by,
so it asks its adapters in name order and returns the first answer that succeeds.

## Launch dialogs

No launch dialog is known for the first adapter. A dialog that an adapter does find (a trust question,
an update question) must be either answered by duty 6 or named in the adapter's own documentation as
a requirement to meet before a launch. A dialog that is neither is `DialogAnswer::Unknown`, which parks
the unit with the dialog's text. The adapter never leaves a seat at a prompt without a reason that the
controller can show.

## Settings an adapter reads

The plan's `settings` map is rendered by the engine (`docs/contracts/launch-settings.md`). An adapter
reads these keys and ignores the rest:

| Key | Use |
|---|---|
| `cwd` | The seat's working directory. |
| `message` | The first message. |
| `brief` | The brief paths, comma-joined. |
| `env.<NAME>` | One environment variable for the seat. |
| `plugins` | The pinned plugin directories, comma-joined. |
| `skills` | The skill names the seat may use, comma-joined. |
| `first_turn_seconds` | The time for a first turn. Default 120. |
| `stall_minutes` | The time without activity before `Stalled`. Default 20. |
| `push_dir`, `push_branch` | Where to measure a push whose target the rules cannot read. |
| `remote`, `default_branch` | The remote to read, and the branch of it that a push must not move. The controller adds them. |
| `repo` | The declared repo for `Push` events. The workflow file does not admit this key. The controller adds it. |
| `thinking` | An optional reasoning level. The workflow file does not admit this key. The controller adds it. |
| `max_budget_cents` | The Claude Code adapter only. The seat's spend cap in whole cents (1 to 100000), passed as `--max-budget-usd`. A plan with no value is refused: no seat launches without a cap. |
| `run_dir` | The Claude Code adapter only. The run's directory. The adapter writes the seat's launch directory under it. The controller adds it. |

An adapter documents any other key it reads. It does not change the meaning of a key above.

## Claude Code seats

`pf-adapter-claude` serves this port as well as the chat port. `ClaudeSeat` runs a seat as the pinned
Claude Code CLI, headless over stream-json, in a session host with the pipes transport. The nine
duties and the tenth (deliver a skill set) are the same ones OMP has. This section lists what is
different. Qualified CLI version: 2.1.319 (ADR-0011's qualification record).

**The launch.** The adapter checks the plan in this order: `cwd` is a directory, `run_dir`, the model
and `thinking`, `max_budget_cents`, `env.PF_HOOK_CMD`, the environment, the briefs, the first
`message`. Each refusal names the key. It resolves the binary against the pin, writes the launch
directory (`<run_dir>/claude-seats/<unit>/<session uuid>/`), builds the plugins, builds the push
watch, and asks the host service for a `seat` session with `session_key` `<run_id>/<unit_id>`, the
pipes transport and `resume {"kind":"none"}`. It then writes the first message to the child's input as
a stream-json user message, and waits for the `init` event.

**The command line.** `--print --input-format stream-json --output-format stream-json --verbose
--include-hook-events --permission-mode bypassPermissions --model <model> [--effort <level>]
--max-budget-usd <cap> --setting-sources= --settings <launch dir>/settings.json --strict-mcp-config
--mcp-config <launch dir>/mcp.json --plugin-dir <launch dir>/plugins/<name>… --tools
Bash,Read,Edit,Write,Glob,Grep,Skill [--append-system-prompt <briefs>] --session-id <uuid>`. The
`--tools` list holds no ask tool, no subagent tool and no self-wake tool. The briefs are read from the
`brief` paths and passed in the one argument; a brief that is missing, or briefs that pass 100 KiB,
refuse the launch.

**The settings file.** The adapter writes it for each launch. Its fixed values: a `PreToolUse` hook
on every tool with `onFailure: "block"` and a timeout of 135 s (the hook waits at most 120 s for a
controller), `disableBundledSkills`, `disableSkillShellExecution`, `disableClaudeAiConnectors`,
`autoMemoryEnabled: false`, every built-in plugin off in `enabledPlugins`, empty commit and PR
attribution, `skipDangerousModePermissionPrompt`, and `skillOverrides` that turn `design` and
`doctor` off. `--setting-sources=` loads no other settings file. The MCP file lists no server.

**The environment.** The host clears the child's environment, so the adapter builds it: the names of
a fixed list of 24 inherited names (the OMP adapter's list), then each `env.<NAME>` setting whose name
matches `[A-Z0-9_]+` and is not reserved (`PF_HOOK_CMD`, `PF_SESSION_KEY` and `PF_STATE_DIR` pass;
`PF_SESSION_KEY` travels as a secret), then four names only the adapter sets: `DISABLE_AUTOUPDATER`,
`CLAUDE_CODE_ARTIFACT`, `CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR` (a `cd` in one `Bash` call does not
change the working directory of the next) and `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS`. No API key
passes. A stage's `env.*` setting cannot replace the controller's `PF_HOOK_CMD`.

**The init check.** Every `init` event of the session, the first and every later one, is checked
against what the adapter delivered. `tools` equals the seven names; `mcp_servers` is empty; every
`skills` entry is `<plugin>:<skill>` of a delivered skill; `plugins` equal the delivered plugins by
name and version; `claude_code_version` is the pinned version; `permissionMode` is
`bypassPermissions`; `apiKeySource` is `none`. A difference at launch stops the host's process group
and refuses the launch with the field named. A difference later stops the group and ends the session.

**The plugin build.** The adapter does not pass a pinned plugin directory to the CLI. It builds a copy
in the launch directory from an allow-list: `skills/`, `bin/` and `lib/` are copied; `agents/`,
`commands/`, `omp/` and `tests/` are left out; the `SKILL.md` of a skill the stage did not declare is
left out; the new manifest holds the name, the version and a description only. It refuses a plugin
with `mcpServers`, `hooks` or `monitors` in its manifest, a root entry it does not know, a symlink, a
skill with a `hooks` key in its front matter, a declared skill that no plugin holds, and a skill name
with `*` (skills are declared by exact name). The record's `runtime.delivered` lists each plugin
as `{name, version, source, sha256}` (`source` is the pinned directory; `sha256` is the hash of the
built copy by the rule of `pf_workflow::pin`) and each skill as `<plugin>:<skill>`.

**The session.** The adapter has no thread. Each call of the port reads the host's output from its
cursor first, so the controller's ticks drive the reading. A `result` event ends the turn and gives
the turn's usage (`total_cost_usd` in millionths of a dollar). `deliver` writes one user message to
an idle seat, and is `Failed` for a seat that is not idle. `interrupt` writes an interrupt control
request to a working seat and does nothing to an idle one. An error `result` is a turn end too: its
subtype (for example `error_max_budget_usd`, the budget stop) goes to the adapter's log, and the
controller's nudge decides what follows. An inbound `can_use_tool` request, for a tool or for a
question, gets one control response with `behavior` `deny`; any other inbound control request gets
an error response. A seat never allows a prompt. A `rebind` reads on from the acknowledged cursor
with the state, the usage and the push position kept; a gone host is `Lost`. The stall rule, the
450-character redacted tail and the 500-character reason cut are the OMP adapter's.

**Push events.** The adapter feeds each `Bash` call and its result to the push watch of
`pf-adapter-push` (see "Push events" above). The exit code of a call comes from its result: an
interrupted call has none; an `is_error` result gives the number after `Exit code ` at the start of its
text, or `1`; any other result is `0`. A call whose result carries `non_execution_kind` in its
`tool_result_meta` never ran (the hook denied it), so it gives no event.

**What it refuses.** `apply_rules` with prompts on is refused (a seat runs with prompts off).
`resolve_plugin` is refused: a Claude Code seat builds its plugins from the controller's pinned
copies and resolves none by name. `answer_dialog` answers `Unknown`: the CLI shows no launch dialog.

**Known behaviour of the pinned CLI.** With `disableBundledSkills`, the CLI refuses a model call of a
built-in skill (for example `Skill` `init`) with an error result ("disabled for model invocation")
before any hook runs. That refusal is the intended effect of the setting (ADR-0011, qualification
record).

## Before you ship an adapter

1. List the nine duties and, for each, how the runtime does it. Where it cannot, say what the adapter
   refuses.
2. Qualify an agent version by a real session, and record the result in an ADR.
3. Run the real sessions only from marked, ignored tests. Count them. A plain `cargo test` and CI never
   start a paid session.
4. Make the hook fail closed, and test it with a call it must deny.
5. Test the first-turn failure with a silent stub and with a stub that prints a prompt and a token.

## Chat sessions

This contract covers the run seats' port. A chat with an agent runs on a separate port, with its own
adapters and its own contract: `docs/contracts/chat-adapter.md` (ADR-0014). The nine duties above do not
apply to it, and its version rule is the chat contract's "Bump the CLI pin".
