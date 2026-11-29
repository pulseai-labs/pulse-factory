#!/usr/bin/env bash
# d38: the Orchestrator settles a halt below the line, from the app. The Projects, chat and Needs you pages in
# headless Chromium, through the test bridge, against the real controller, API and engine on the paper package
# `paper-settle` (d35's): the page gives the clear grant from the grant line, arms the run from a start card,
# sees a stall settled below the line by the child of the Orchestrator's chat, answers the question above the
# line in one press, and ends the grant. The page is the paired device `D-1`.
#
#   PF_BIN=target/debug/pulse-factory PF_REPLAY_BIN=target/debug/pf-claude-replay PF_UI_DIR=apps/ui/dist \
#     scripts/demo/ui-orchestrator-settles.sh
#
# `PF_BIN` and `PF_REPLAY_BIN` are built binaries (defaults `pulse-factory` and `pf-claude-replay` on PATH).
# `PF_BRIDGE_BIN` is the built `pf-client-bridge` and `PF_HOST_BIN` the built `pf-host` (each defaults to the one
# next to `PF_BIN`, else on PATH). `PF_UI_DIR` is the built bundle (default
# `${PF_SHARE_DIR:-$HOME/.local/share/pulse-factory}/ui`). `PAPER_SRC` names a copy of `scripts/demo/paper-settle`
# to run instead. This script builds nothing. It runs `npm ci` in apps/ only when apps/node_modules is missing, and
# it downloads no browser: Chromium 1248 must be in the Playwright cache. It fails, never skips, when a tool, a
# binary, the bundle, the package or that browser is missing.
#
# It uses `start-env.sh` (with `PF_WAKE_SETTLE=1`) and `lib/hosts.sh` as d35 does, and changes neither. It starts a
# controller with `--api-listen 127.0.0.1:0` in a temp state directory, with its HOME and PF_SHARE_DIR in the temp
# directory, and the bridge. It calls no GitHub, starts no real `claude`, spends nothing, and reaches nothing beyond
# 127.0.0.1 and the bare repo of the paper forge. The pairing code goes to the test through the environment and is
# never printed. Everything lives in one temp directory, which the script removes on exit after it stops the bridge,
# the controller and its hosts.
#
# The stall takes about two minutes: the paper implementer of `item-1` gives no turn on its first two launches, and the
# stage's stall limit is one minute (the floor). So the limit of the script is 200 s. When `item-1` reaches its verify
# stage with no stall request, the script fails at once and names the missing stall.
#
# The steps (each prints `step <n>: ...`):
#   1. start the controller and the bridge; add the project P-1 from the CLI; start the Orchestrator session S-1 from
#      the CLI (wrapper launch 1 proposes the start card); the page pairs with the code it reads from the environment;
#   2. Projects: the line of P-1 reads "Off"; "What it allows" opens with the bound; Give the grant makes
#      `confirm_code` then `grant_clear`; the line reads "On since <time> · given from <device>";
#   3. S-1's chat: the start card shows no toggle (the grant is live); one press on Start workflow arms the run;
#   4. the script ends S-1 and starts S-2 from the CLI (wrapper launch 2), as d35's step 3 does;
#   5. Needs you: the question of item-2 is above the line; after two stalls the stall is woken and settled by the
#      child below S-2, and Done today shows its settled row, with no act button;
#   6. the question is answered in one press (type go, Send: `confirm_code` then `answer`);
#   7. Projects: End the grant (`confirm_code` then `grant_revoke`) shows "Ending…" and then "Off"; the child's second
#      settle is refused (`holds no live clear grant`);
#   8. the server's side: controller.ledger, the run ledger and api.ledger hold the grant's lines; no token, pairing
#      code or confirm code is in a ledger, the controller's stderr or the bridge's log (the spec checks the page).
# It exits non-zero on any failed check and prints `ui-orchestrator-settles: ok` at the end.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
PF_BIN="${PF_BIN:-pulse-factory}"
PF_REPLAY_BIN="${PF_REPLAY_BIN:-pf-claude-replay}"
PF_UI_DIR="${PF_UI_DIR:-${PF_SHARE_DIR:-$HOME/.local/share/pulse-factory}/ui}"
PAPER_SRC="${PAPER_SRC:-$here/paper-settle}"
browsers="${PLAYWRIGHT_BROWSERS_PATH:-$HOME/.cache/ms-playwright}"
limit_seconds=200

fail() { echo "ui-orchestrator-settles: FAIL: $*" >&2; exit 1; }
check() { [ "$1" = "$2" ] || fail "$3: wanted '$2', got '$1'"; }

for tool in jq node npm git curl grep sed head tail cut mktemp sleep seq tee sort wc; do command -v "$tool" >/dev/null || fail "$tool is not on PATH"; done
[ "$(node -p 'process.versions.node.split(".")[0]')" -ge 22 ] || fail "Node 22 or later is needed"
abs() {
  local p
  p="$(command -v "$1" || true)"
  [ -n "$p" ] && [ -x "$p" ] || fail "$1 is not an executable"
  case "$p" in /*) printf '%s' "$p" ;; *) printf '%s' "$PWD/$p" ;; esac
}
pf_bin="$(abs "$PF_BIN")"
replay_bin="$(abs "$PF_REPLAY_BIN")"
pf_dir="$(cd "$(dirname "$pf_bin")" && pwd)"

# A sibling binary: the named override, else the one next to PF_BIN, else the one on PATH.
sibling() {
  local var="$1" name="$2" override="$3" found=""
  if [ -n "$override" ]; then
    found="$(command -v "$override" || true)"
    [ -n "$found" ] && [ -x "$found" ] || fail "$var=$override is not an executable (the $name binary)"
  elif [ -x "$pf_dir/$name" ]; then
    found="$pf_dir/$name"
  else
    found="$(command -v "$name" || true)"
    [ -n "$found" ] || fail "no $name binary: set $var, or put $name next to PF_BIN or on PATH"
  fi
  case "$found" in /*) ;; *) found="$PWD/$found" ;; esac
  printf '%s' "$found"
}
bridge_bin="$(sibling PF_BRIDGE_BIN pf-client-bridge "${PF_BRIDGE_BIN:-}")"
host_bin="$(sibling PF_HOST_BIN pf-host "${PF_HOST_BIN:-}")"
# The controller starts a seat's host from the directory of its own binary, else from PATH.
[ "$(dirname "$host_bin")" = "$pf_dir" ] || export PATH="$(dirname "$host_bin"):$PATH"

[ -f "$PF_UI_DIR/index.html" ] || fail "PF_UI_DIR=$PF_UI_DIR has no index.html: the bundle must be built first (this script builds nothing)"
[ -d "$PAPER_SRC/workflow" ] || fail "no paper workflow at $PAPER_SRC"
[ -x "$here/start-env.sh" ] || fail "no start-env.sh next to this script"
[ -f "$root/apps/ui/e2e/orchestrator-settles.spec.ts" ] || fail "no journey at apps/ui/e2e/orchestrator-settles.spec.ts"
[ -d "$browsers/chromium-1248" ] || fail "Chromium 1248 is not in the Playwright cache ($browsers/chromium-1248): it is the browser of @playwright/test 1.64.1, and this script downloads none"

if [ ! -d "$root/apps/node_modules" ]; then
  PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm --prefix "$root/apps" ci --no-audit --no-fund
fi
# The budget is measured after `npm ci`.
started=$(date +%s)

tmp="$(mktemp -d)"
controller_pid=""
bridge_pid=""
journey_pid=""
. "$here/lib/hosts.sh"
cleanup() {
  for pid in "$journey_pid" "$bridge_pid" "$controller_pid"; do
    if [ -n "$pid" ]; then
      kill "$pid" 2>/dev/null || true
      for _ in $(seq 1 100); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
      kill -9 "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  stop_hosts
  rm -rf "$tmp"
}
trap cleanup EXIT

within_limit() {
  [ $(( $(date +%s) - started )) -lt "$limit_seconds" ] \
    || fail "the demo did not finish within $limit_seconds s (waiting for: $1)"
}

unset PF_SEAT_TOKEN PULSE_FACTORY_CHAT
export HOME="$tmp/home" PF_STATE_DIR="$tmp/state" PF_SHARE_DIR="$tmp/share"
# Git must not read the host's configuration, hooks or credentials.
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0
mkdir -p "$HOME" "$PF_SHARE_DIR"
stderr_file="$tmp/controller.stderr"
api_ledger="$PF_STATE_DIR/api.ledger"
controller_ledger="$PF_STATE_DIR/controller.ledger"
chat_ledger="$PF_STATE_DIR/chat.ledger"

# ------------------------------------------------------------------------ the paper env and the chat's wrapper
# Launch 1 of the wrapper proposes the start; launch 2 and later wait for the wake and settle from below the chat.
export PF_BIN="$pf_bin" PF_REPLAY_BIN="$replay_bin" PAPER_SRC PF_WAKE_SETTLE=1
"$here/start-env.sh" "$tmp/start" > "$tmp/start-env.out" 2>&1 || fail "start-env.sh failed: $(cat "$tmp/start-env.out")"
start="$tmp/start"
run_ledger="$start/ledger.md"
chat_dir="$start/chat"

# ------------------------------------------------------------------------------------------- 1 the controller
PF_CHAT_CLAUDE_BIN="$start/claude-wrapper" PF_SERVER_NAME=d38-server \
  "$pf_bin" controller --tick-ms 100 --api-listen 127.0.0.1:0 > "$tmp/controller.log" 2> "$stderr_file" &
controller_pid=$!
waited=0
until [ "$("$pf_bin" api status --json 2>/dev/null | jq -r '.state // empty' 2>/dev/null || true)" = "listening" ]; do
  kill -0 "$controller_pid" 2>/dev/null || fail "the controller exited: $(head -c 400 "$stderr_file")"
  waited=$((waited + 1))
  [ "$waited" -lt 200 ] || fail "the API was not listening after 10 s"
  sleep 0.05
done
listen="$("$pf_bin" api status --json | jq -r '.listen')"
case "$listen" in 127.0.0.1:*) ;; *) fail "the API listens on $listen, not on 127.0.0.1" ;; esac

# The pairing code is a secret: it goes to the test through the environment and is never printed.
code="$("$pf_bin" device pair --json | jq -r '.code')"
[ -n "$code" ] && [ "$code" != "null" ] || fail "device pair made no code"

"$bridge_bin" --ui "$PF_UI_DIR" --state "$tmp/bridge" > "$tmp/bridge.log" 2>&1 &
bridge_pid=$!
bridge_url=""
waited=0
until [ -n "$bridge_url" ]; do
  kill -0 "$bridge_pid" 2>/dev/null || fail "the bridge exited: $(head -c 400 "$tmp/bridge.log")"
  bridge_url="$(sed -n 's/^listening \(http:\/\/127\.0\.0\.1:[0-9]*\)$/\1/p' "$tmp/bridge.log" | head -n 1)"
  waited=$((waited + 1))
  [ "$waited" -lt 100 ] || fail "the bridge printed no listening line in 10 s"
  sleep 0.1
done

# The project and the Orchestrator session S-1, from the CLI. Its operator message makes launch 1 propose the card.
mkdir -p "$tmp/work/alpha"
git -C "$tmp/work/alpha" init -q -b main
git -C "$tmp/work/alpha" -c user.name=demo -c user.email=demo@example.invalid commit -q --allow-empty -m demo
project="$("$pf_bin" project add "$tmp/work/alpha" --name alpha --json | jq -r '.project.id')"
check "$project" P-1 "step 1: the project"
check "$("$pf_bin" session start --project "$project" --json | jq -r '.session.id')" S-1 "step 1: the first session"
"$pf_bin" session send S-1 "start the spine s1 of this project" >/dev/null || fail "step 1: session send was refused"
echo "step 1: controller up on $listen, the bridge at $bridge_url, project $project added, the Orchestrator session S-1 started (launch 1 of the chat wrapper proposes the card)"

# Step 4 of the journey: S-1 ends and S-2 starts (the newest live session takes the wake). The page runs this file.
switch="$tmp/switch.sh"
cat > "$switch" <<EOF
#!/bin/sh
set -eu
export PF_STATE_DIR="$PF_STATE_DIR" PF_SHARE_DIR="$PF_SHARE_DIR" HOME="$HOME"
"$pf_bin" session end S-1 > /dev/null
"$pf_bin" session start --project "$project" --json > "$tmp/s2.json"
i=0
until [ "\$(cat "$chat_dir/launches" 2>/dev/null || echo 0)" = 2 ]; do
  i=\$((i + 1))
  [ \$i -lt 600 ] || exit 1
  sleep 0.1
done
EOF
chmod +x "$switch"

export PF_BRIDGE_URL="$bridge_url" PF_CODE="$code" PF_BRIDGE_STATE="$tmp/bridge" PF_E2E_OUT="$tmp/playwright-output"
export PF_D38_SWITCH="$switch" PF_D38_CHAT="$chat_dir"
export PLAYWRIGHT_BROWSERS_PATH="$browsers"

# ----------------------------------------------------------------------------------------------- the journey
# The spec prints the `step <n>:` lines 2 to 7 and 8 (its own side). While it runs, this script watches the stall: an item
# that goes on to its verify stage with no stall request never stalled, so it fails at once and names it.
out="$tmp/playwright.out"
npm --prefix "$root/apps" run e2e --workspace ui -- e2e/orchestrator-settles.spec.ts > "$out" 2>&1 &
journey_pid=$!
stalled() { "$pf_bin" requests --all --json 2>/dev/null | jq -e '[.requests[] | select(.unit == "item-1" and .cause == "stalled")] | length > 0' >/dev/null 2>&1; }
while kill -0 "$journey_pid" 2>/dev/null; do
  if grep -qF "launch of stage verify for unit item-1 admitted" "$run_ledger" 2>/dev/null && ! stalled; then
    cat "$out" >&2
    fail "the stall never parked: item-1 went on to verify with no stall request below the line"
  fi
  within_limit "the journey"
  sleep 0.2
done
journey_rc=0
wait "$journey_pid" || journey_rc=$?
journey_pid=""
cat "$out"
[ "$journey_rc" -eq 0 ] || fail "the Playwright journey e2e/orchestrator-settles.spec.ts failed (exit $journey_rc)"
grep -q '1 passed' "$out" || fail "the journey did not report '1 passed'"
if grep -qi 'skipped' "$out"; then fail "the journey skipped a test"; fi
within_limit "the journey"

# --------------------------------------------------------------------------------------------- 8 the server's side
[ -f "$api_ledger" ] || fail "no api.ledger"
[ -f "$controller_ledger" ] || fail "no controller.ledger"
check "$(grep -cE ' confirm_code D-1 project=P-1 verb=grant_(clear|revoke) ' "$controller_ledger" || true)" 2 "step 8: the grant's confirm_code lines of controller.ledger"
grep -qE ' confirm_code D-1 project=P-1 verb=grant_clear generation=1 ' "$controller_ledger" || fail "step 8: no confirm_code line for grant_clear"
grep -qE ' confirm_code D-1 project=P-1 verb=grant_revoke generation=1 ' "$controller_ledger" || fail "step 8: no confirm_code line for grant_revoke"
grep -qE ' grant_clear P-1 agent=orchestrator generation=1 by=D-1 command=' "$controller_ledger" || fail "step 8: no grant_clear line by D-1 in controller.ledger"
grep -qE ' grant_revoke P-1 generation=1 by=D-1 command=' "$controller_ledger" || fail "step 8: no grant_revoke line by D-1 in controller.ledger"
read -r stall_id stall_rev < "$chat_dir/stall-request" || fail "step 8: the child wrote no stall-request file"
grep -qF "settle $stall_id@$stall_rev by grant P-1#1 session S-2: act=clear" "$run_ledger" \
  || fail "step 8: the run ledger holds no 'settle $stall_id@$stall_rev by grant P-1#1 session S-2: act=clear'"
check "$(grep -cE 'verb=grant_clear device=D-1 .*outcome=ok' "$api_ledger" || true)" 1 "step 8: the ok lines of api.ledger for grant_clear"
check "$(grep -cE 'verb=grant_revoke device=D-1 .*outcome=ok' "$api_ledger" || true)" 1 "step 8: the ok lines of api.ledger for grant_revoke"
token="$(jq -r '.token' "$tmp/bridge/device.json")"
printf '%s' "$token" | grep -qE '^[0-9a-f]{64}$' || fail "step 8: the bridge's device file holds no 64-hex token"
for file in "$api_ledger" "$controller_ledger" "$chat_ledger" "$run_ledger" "$stderr_file" "$tmp/bridge.log"; do
  [ -f "$file" ] || continue
  for secret in "$token" "$code"; do
    if grep -qF -- "$secret" "$file"; then fail "step 8: a device token or a pairing code is in $(basename "$file")"; fi
  done
  if grep -qE 'pfc1-[0-9a-f]{32}' "$file"; then fail "step 8: a confirm code is in $(basename "$file")"; fi
done
echo "step 8: controller.ledger, the run ledger and api.ledger hold the grant's lines (two confirm_code, grant_clear and grant_revoke by D-1, the settle under grant P-1#1); no token, pairing code or confirm code is in a ledger, the controller's stderr or the bridge's log"

echo "ui-orchestrator-settles: ok ($(( $(date +%s) - started )) s)"
