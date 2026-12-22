#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
n=0 fail=0
ok() { n=$((n + 1)); }
bad() { n=$((n + 1)); fail=$((fail + 1)); echo "FAIL: $*" >&2; }
is() { local name=$1; shift; if "$@"; then ok; else bad "$name"; fi; }
has() { if grep -Fq -- "$2" "$1"; then ok; else bad "$3"; fi; }
exact() { if grep -Fxq -- "$2" "$1"; then ok; else bad "$3"; fi; }

mkdir "$tmp/bin"
cat >"$tmp/bin/hc" <<'SH'
#!/usr/bin/env bash
printf 'CALL' >>"$STUB_HC_LOG"
printf ' <%s>' "$@" >>"$STUB_HC_LOG"
printf '\n' >>"$STUB_HC_LOG"
case $1 in
  run) echo '{"address":"t9"}' ;;
  send)
    if [[ -n ${STUB_HC_STARTING:-} && $(cat "$STUB_HC_STARTING") -gt 0 ]]; then
      echo $(($(cat "$STUB_HC_STARTING") - 1)) >"$STUB_HC_STARTING"
      echo 'unavailable: t9 is still starting: its output has not settled' >&2
      exit 1
    fi
    if [[ -n ${STUB_HC_NOSTART:-} ]]; then echo '{"started":false}'; else echo '{"started":true}'; fi ;;
  wait) echo '{"wait":"exit"}' ;;
esac
SH
cat >"$tmp/bin/sleep" <<'SH'
#!/usr/bin/env bash
if [[ ${1:-} == 0.2 ]]; then exit 0; fi
if [[ ${1:-} == 1 ]]; then exit 0; fi
/usr/bin/sleep "$@"
SH
# each client records how it was exec'd: argv, its role-home variable and its pid
for client in claude codex grok agy opencode command-code freehand copilot; do
  cat >"$tmp/bin/$client" <<'SH'
#!/usr/bin/env bash
{
  printf 'EXEC %s' "${0##*/}"; printf ' <%s>' "$@"; printf '\n'
  printf 'HOMES AGENTBOARD_ACTOR=%s CODEX_HOME=%s CLAUDE_CONFIG_DIR=%s GROK_HOME=%s\n' \
    "${AGENTBOARD_ACTOR:-}" "${CODEX_HOME:-}" "${CLAUDE_CONFIG_DIR:-}" "${GROK_HOME:-}"
  if [[ ${0##*/} == copilot ]]; then
    printf 'ENV COPILOT_ALLOW_ALL=%s COPILOT_HOME=%s\n' "${COPILOT_ALLOW_ALL:-}" "${COPILOT_HOME:-}"
  fi
  if [[ ${0##*/} == opencode ]]; then
    printf 'OPEN CONFIG=%s DIR=%s CONTENT=%s\n' "${OPENCODE_CONFIG:-}" "${OPENCODE_CONFIG_DIR:-}" "${OPENCODE_CONFIG_CONTENT:-}"
  fi
  printf 'PID %s\n' "$$"
} >>"$CLIENT_LOG"
SH
done
chmod +x "$tmp/bin/"*
export PATH="$tmp/bin:$PATH" HC_TERMINAL_ID=t4 STUB_HC_LOG="$tmp/hc.log" CLIENT_LOG="$tmp/client.log" XDG_RUNTIME_DIR="$tmp"
# inherited role homes must not reach the client: the launcher drops them
export CODEX_HOME=/inherited/codex CLAUDE_CONFIG_DIR=/inherited/claude GROK_HOME=/inherited/grok
export COPILOT_HOME=/inherited/copilot
export OPENCODE_CONFIG=/inherited/opencode.json OPENCODE_CONFIG_DIR=/inherited/opencode OPENCODE_CONFIG_CONTENT='{"model":"inherited/model"}'
unset AGENTBOARD_ACTOR
no_hc() { local v; for v in $(compgen -e HC_); do unset "$v"; done; }
export HOME="$tmp/home"
repo=$(pwd)

# hc: the launcher execs the client in this terminal (HC_TERMINAL_ID=t4) and never
# runs a new hc terminal; Grok gets its entry prompt from a helper.
wait_for() { # wait_for <file> <fixed text>: poll for a background helper's line
  for _ in {1..150}; do grep -qF -- "$2" "$1" 2>/dev/null && return 0; /usr/bin/sleep 0.02; done
  return 1
}
run_kind() {
  local kind=$1 expected=$2
  : >"$STUB_HC_LOG"; : >"$CLIENT_LOG"; : >"$XDG_RUNTIME_DIR/agentboard-manager-start.log"
  if "$repo/seats/agentboard-manager" "$kind" >"$tmp/out" 2>"$tmp/err"; then ok; else bad "$kind launcher succeeds"; fi
  exact "$CLIENT_LOG" "$expected" "$kind runs in this terminal with its entry argv"
  exact "$CLIENT_LOG" 'HOMES AGENTBOARD_ACTOR=manager CODEX_HOME= CLAUDE_CONFIG_DIR= GROK_HOME=' "$kind gets the manager actor and no home variable"
  is "$kind starts no new hc terminal" bash -c '! grep -Fq "CALL <run>" "$1"' _ "$STUB_HC_LOG"
  is "$kind prints nothing" test ! -s "$tmp/out"
  if [[ $kind == grok || $kind == freehand ]]; then
    wait_for "$STUB_HC_LOG" 'CALL <send> <--wait> <t4> </agentboard-manager>' || true
    exact "$STUB_HC_LOG" 'CALL <wait> <t4> <--timeout> <30>' "$kind helper waits for this terminal"
    exact "$STUB_HC_LOG" 'CALL <send> <--wait> <t4> </agentboard-manager>' "$kind helper types the entry prompt here"
    is "$kind helper waits before sending" bash -c 'w=$(grep -nF "CALL <wait>" "$1" | cut -d: -f1 | head -1); s=$(grep -nF "CALL <send>" "$1" | cut -d: -f1 | head -1); [[ -n $w && -n $s && $w -lt $s ]]' _ "$STUB_HC_LOG"
  else
    /usr/bin/sleep 0.1
    is "$kind sends nothing" bash -c '! grep -Fq "CALL <send>" "$1"' _ "$STUB_HC_LOG"
    is "$kind waits for nothing" bash -c '! grep -Fq "CALL <wait>" "$1"' _ "$STUB_HC_LOG"
  fi
}
run_kind claude 'EXEC claude <--model> <claude-sonnet-5-6> <--effort> <medium> <--dangerously-skip-permissions> </agentboard-manager>'
run_kind codex 'EXEC codex <--no-daemon> <--model> <gpt-6-sol> <-c> <model_reasoning_effort=medium> <--dangerously-bypass-approvals-and-sandbox> <$agentboard-manager>'
run_kind grok 'EXEC grok <--trust> <--always-approve>'
run_kind agy 'EXEC agy <--dangerously-skip-permissions> <--model> <gemini-4-hydrogen-medium> <-i> </agentboard-manager>'
: >"$CLIENT_LOG"
AGENTBOARD_AGY_MODEL=gemini-pro-orchestrator-neon "$repo/seats/agentboard-manager" agy >"$tmp/out" 2>"$tmp/err"
exact "$CLIENT_LOG" 'EXEC agy <--dangerously-skip-permissions> <--model> <gemini-pro-orchestrator-neon> <-i> </agentboard-manager>' 'AGENTBOARD_AGY_MODEL overrides manager agy model'
: >"$CLIENT_LOG"
AGENTBOARD_AGY_MODEL="" "$repo/seats/agentboard-manager" agy >"$tmp/out" 2>"$tmp/err"
exact "$CLIENT_LOG" 'EXEC agy <--dangerously-skip-permissions> <--model> <gemini-4-hydrogen-medium> <-i> </agentboard-manager>' 'empty AGENTBOARD_AGY_MODEL keeps manager default'
run_kind command-code 'EXEC command-code <--skip-onboarding> <--trust> <--dangerously-skip-permissions> </agentboard-manager>'
run_kind freehand 'EXEC freehand <>'
run_kind copilot 'EXEC copilot <--yolo> <-i> </agentboard-manager>'
exact "$CLIENT_LOG" 'ENV COPILOT_ALLOW_ALL=true COPILOT_HOME=/inherited/copilot' 'copilot gets cwd trust and keeps its own COPILOT_HOME'
is 'copilot pins no model or effort' bash -c '! grep -E -- "--model|--reasoning-effort" "$1" | grep -q copilot' _ "$CLIENT_LOG"
run_kind opencode 'EXEC opencode <--standalone> <--auto> <--prompt> <Use skill agentboard-manager. Read the board and manage the manager workflow.>'
exact "$CLIENT_LOG" 'OPEN CONFIG= DIR= CONTENT={"model":"opencode/deepseek-v4.1-flash-free"}' 'opencode gets isolated manager config and model'
# exec replaces the launcher: the client is the process the shell started
: >"$CLIENT_LOG"
bash -c 'echo "LAUNCHER $$" >>"$CLIENT_LOG"; exec "$1" codex' _ "$repo/seats/agentboard-manager" >/dev/null 2>&1
is 'client replaces the launcher process (exec, same pid)' bash -c 'l=$(sed -n "s/^LAUNCHER //p" "$1"); c=$(sed -n "s/^PID //p" "$1"); [[ -n $l && $l == "$c" ]]' _ "$CLIENT_LOG"

# the prompt helper retries "still starting", gives up after ten sends, and logs
cwlog=$XDG_RUNTIME_DIR/agentboard-manager-start.log
for kind in grok freehand; do
  echo 2 >"$tmp/starting"
  : >"$STUB_HC_LOG"; : >"$cwlog"
  (export STUB_HC_STARTING="$tmp/starting"; "$repo/seats/agentboard-manager" "$kind") >/dev/null 2>&1
  wait_for "$STUB_HC_LOG" '{"started":true}' || true
  /usr/bin/sleep 0.2
  is "$kind helper sent three times after two still-starting answers" test "$(grep -Fc 'CALL <send>' "$STUB_HC_LOG")" -eq 3
  is "$kind landed prompt logs no failure" bash -c '! grep -q "did not land" "$1"' _ "$cwlog"
  echo 99 >"$tmp/starting"
  : >"$STUB_HC_LOG"; : >"$cwlog"
  (export STUB_HC_STARTING="$tmp/starting"; "$repo/seats/agentboard-manager" "$kind") >/dev/null 2>&1
  wait_for "$cwlog" 'did not land' || true
  is "$kind helper gives up after ten sends" test "$(grep -Fc 'CALL <send>' "$STUB_HC_LOG")" -eq 10
  has "$cwlog" 'entry prompt did not land in t4; type /agentboard-manager there' "$kind unlanded prompt is logged with what to do"
  echo 0 >"$tmp/starting"
  : >"$STUB_HC_LOG"; : >"$cwlog"
  (export STUB_HC_STARTING="$tmp/starting" STUB_HC_NOSTART=1; "$repo/seats/agentboard-manager" "$kind") >/dev/null 2>&1
  wait_for "$cwlog" 'did not land' || true
  has "$cwlog" 'did not land' "$kind started:false is logged as not landed"
  is "$kind started:false is not resent" test "$(grep -Fc 'CALL <send>' "$STUB_HC_LOG")" -eq 1
done

run_neither() {
  : >"$STUB_HC_LOG"
  if (no_hc; "$repo/seats/agentboard-manager" claude) >"$tmp/out" 2>"$tmp/neither"; then
    bad 'neither environment unexpectedly succeeded'
  else
    is 'neither environment exits 1' test "$?" -eq 1
  fi
  has "$tmp/neither" 'run it inside hc (any HC_* variable set)' 'neither environment says why'
  is 'neither environment starts nothing in hc' bash -c '! grep -Fq "CALL <run>" "$1"' _ "$STUB_HC_LOG"
}
run_neither

# HERDR_ENV alone is not a supported manager environment.
cat >"$tmp/bin/herdr" <<'SH'
#!/usr/bin/env bash
echo "HERDR $*" >>"$HERDR_LOG"
SH
chmod +x "$tmp/bin/herdr"
export HERDR_LOG="$tmp/herdr.log"
: >"$HERDR_LOG"; : >"$CLIENT_LOG"; : >"$STUB_HC_LOG"
if (no_hc; export HERDR_ENV=1 HERDR_PANE_ID=pane-7 HERDR_TAB_ID=tab-3; "$repo/seats/agentboard-manager" claude) >"$tmp/out" 2>"$tmp/herdr-only"; then
  bad 'HERDR_ENV-only manager unexpectedly launched'
else
  is 'HERDR_ENV-only manager exits 1' test "$?" -eq 1
fi
has "$tmp/herdr-only" 'run it inside hc (any HC_* variable set)' 'HERDR_ENV-only manager reports hc requirement'
is 'HERDR_ENV-only manager starts no client or hc/herdr process' test ! -s "$CLIENT_LOG" -a ! -s "$STUB_HC_LOG" -a ! -s "$HERDR_LOG"
unset HERDR_LOG

# any HC_* variable selects hc, but hc needs HC_TERMINAL_ID to know which terminal
: >"$STUB_HC_LOG"; : >"$CLIENT_LOG"
if (no_hc; export HC_OTHER=1; "$repo/seats/agentboard-manager" claude) >"$tmp/out" 2>"$tmp/err"; then bad 'hc without HC_TERMINAL_ID unexpectedly launched'; else ok; fi
has "$tmp/err" 'HC_TERMINAL_ID is required inside hc' 'hc without a terminal id says why'
is 'hc without a terminal id starts nothing' test ! -s "$CLIENT_LOG" -a ! -s "$STUB_HC_LOG"

run_missing_hc() {
  mkdir "$tmp/nohc"
  ln -s "$(command -v bash)" "$tmp/nohc/bash"
  ln -s "$(command -v jq)" "$tmp/nohc/jq"
  if PATH="$tmp/nohc" "$repo/seats/agentboard-manager" claude >"$tmp/out" 2>"$tmp/no-hc"; then
    bad 'missing hc unexpectedly succeeded'
  else
    is 'missing hc exits 1' test "$?" -eq 1
  fi
  has "$tmp/no-hc" 'required command not found: hc' 'missing hc is reported'
}
run_missing_hc

if "$repo/seats/agentboard-manager" >"$tmp/out" 2>"$tmp/no-kind"; then bad 'no kind unexpectedly succeeded'; else
  is 'no kind exits 1' test "$?" -eq 1
fi
has "$tmp/no-kind" 'usage: agentboard-manager {codex|grok|claude|agy|opencode|command-code|freehand|copilot}' 'no kind reports usage'
is 'unknown kind exits 1' bash -c '"$1" invalid >/dev/null 2>&1; [[ $? -eq 1 ]]' _ "$repo/seats/agentboard-manager"
if "$repo/seats/agentboard-manager" invalid >"$tmp/out" 2>"$tmp/usage"; then bad 'unknown kind unexpectedly succeeded'; else ok; fi
has "$tmp/usage" 'usage: agentboard-manager {codex|grok|claude|agy|opencode|command-code|freehand|copilot}' 'unknown kind reports usage'

for flag in -h --help; do
  : >"$STUB_HC_LOG"
  if "$repo/seats/agentboard-manager" "$flag" >"$tmp/help" 2>"$tmp/err"; then ok; else bad "$flag exits non-zero"; fi
  has "$tmp/help" 'usage: agentboard-manager {codex|grok|claude|agy|opencode|command-code|freehand|copilot}' "$flag prints usage on stdout"
  is "$flag starts nothing" test ! -s "$STUB_HC_LOG"
done

run_kind_prompt() {
  local kind=$1 expected=$2
  : >"$STUB_HC_LOG"; : >"$CLIENT_LOG"
  if "$repo/seats/agentboard-manager" "$kind" -- "focus on T467" >"$tmp/out" 2>"$tmp/err"; then ok; else bad "$kind prompt launcher succeeds"; fi
  exact "$CLIENT_LOG" "$expected" "$kind receives combined initial prompt"
  is "$kind does not run hc" bash -c '! grep -Fq "CALL <run>" "$1"' _ "$STUB_HC_LOG"
  is "$kind prints nothing" test ! -s "$tmp/out"
  if [[ $kind == grok || $kind == freehand ]]; then
    wait_for "$STUB_HC_LOG" 'focus on T467' || true
    exact "$STUB_HC_LOG" 'CALL <wait> <t4> <--timeout> <30>' "$kind helper waits for terminal"
    exact "$STUB_HC_LOG" 'CALL <send> <--wait> <t4> </agentboard-manager focus on T467>' "$kind sends combined prompt"
    is "$kind waits before sending prompt" bash -c 'w=$(grep -nF "CALL <wait>" "$1" | cut -d: -f1 | head -1); s=$(grep -nF "CALL <send>" "$1" | cut -d: -f1 | head -1); [[ -n $w && -n $s && $w -lt $s ]]' _ "$STUB_HC_LOG"
  else
    /usr/bin/sleep 0.1
    is "$kind uses no send helper" bash -c '! grep -Fq "CALL <send>" "$1"' _ "$STUB_HC_LOG"
    is "$kind uses no wait helper" bash -c '! grep -Fq "CALL <wait>" "$1"' _ "$STUB_HC_LOG"
  fi
}
run_kind_prompt claude 'EXEC claude <--model> <claude-sonnet-5-6> <--effort> <medium> <--dangerously-skip-permissions> </agentboard-manager focus on T467>'
run_kind_prompt codex 'EXEC codex <--no-daemon> <--model> <gpt-6-sol> <-c> <model_reasoning_effort=medium> <--dangerously-bypass-approvals-and-sandbox> <$agentboard-manager focus on T467>'
run_kind_prompt grok 'EXEC grok <--trust> <--always-approve>'
run_kind_prompt agy 'EXEC agy <--dangerously-skip-permissions> <--model> <gemini-4-hydrogen-medium> <-i> </agentboard-manager focus on T467>'
run_kind_prompt command-code 'EXEC command-code <--skip-onboarding> <--trust> <--dangerously-skip-permissions> </agentboard-manager focus on T467>'
run_kind_prompt freehand 'EXEC freehand <>'
run_kind_prompt copilot 'EXEC copilot <--yolo> <-i> </agentboard-manager focus on T467>'
run_kind_prompt opencode 'EXEC opencode <--standalone> <--auto> <--prompt> <Use skill agentboard-manager. focus on T467>'


if "$repo/seats/agentboard-manager" agy -- focus on T467 >"$tmp/out" 2>"$tmp/err"; then ok; else bad 'unquoted prompt succeeds'; fi
exact "$CLIENT_LOG" 'EXEC agy <--dangerously-skip-permissions> <--model> <gemini-4-hydrogen-medium> <-i> </agentboard-manager focus on T467>' 'unquoted words join with spaces'
if "$repo/seats/agentboard-manager" agy -- '-dash --flag' >"$tmp/out" 2>"$tmp/err"; then ok; else bad 'hyphen-leading prompt succeeds'; fi
exact "$CLIENT_LOG" 'EXEC agy <--dangerously-skip-permissions> <--model> <gemini-4-hydrogen-medium> <-i> </agentboard-manager -dash --flag>' 'hyphen-leading prompt remains text'
if "$repo/seats/agentboard-manager" copilot -- '-dash --flag' >"$tmp/out" 2>"$tmp/err"; then ok; else bad 'copilot hyphen-leading prompt succeeds'; fi
exact "$CLIENT_LOG" 'EXEC copilot <--yolo> <-i> </agentboard-manager -dash --flag>' 'copilot hyphen-leading prompt remains text'
cnl=$'a\nb'
: >"$CLIENT_LOG"
if "$repo/seats/agentboard-manager" copilot -- "$cnl" >"$tmp/out" 2>"$tmp/err"; then ok; else bad 'copilot newline prompt succeeds'; fi
is 'copilot newline prompt reaches -i intact in one argument' bash -c 'diff <(sed -n "1,2p" "$1") <(printf "%s\n%s\n" "EXEC copilot <--yolo> <-i> </agentboard-manager a" "b>") >/dev/null' _ "$CLIENT_LOG"
special=$(printf 'check "a" %s $NOEXP\nline2' "'b'")
if "$repo/seats/agentboard-manager" claude -- "$special" >"$tmp/out" 2>"$tmp/err"; then ok; else bad 'quoted prompt with newline succeeds'; fi
is 'quotes, dollar sign and newline remain literal in one argument' bash -c 'grep -Fq -- "$2" "$1"' _ "$CLIENT_LOG" "$special"

run_bad_args() {
  local label=$1; shift
  : >"$CLIENT_LOG"; : >"$STUB_HC_LOG"
  if "$repo/seats/agentboard-manager" "$@" >"$tmp/out" 2>"$tmp/err"; then bad "$label unexpectedly succeeds"; else ok; fi
  has "$tmp/err" '[-- <prompt>]' "$label prints usage"
  is "$label starts no client" test ! -s "$CLIENT_LOG" -a ! -s "$STUB_HC_LOG"
}
run_bad_args 'extra kind argument' claude extra
run_bad_args 'missing prompt' claude --
run_bad_args 'empty prompt' claude -- ''
run_bad_args 'whitespace prompt' claude -- '   '
for args in '-h extra' '-- foo'; do
  if "$repo/seats/agentboard-manager" $args >"$tmp/out" 2>"$tmp/err"; then bad "$args unexpectedly succeeds"; else ok; fi
  has "$tmp/err" '[-- <prompt>]' "$args prints usage"
done
for kind in grok freehand; do
  : >"$STUB_HC_LOG"; : >"$CLIENT_LOG"
  if "$repo/seats/agentboard-manager" "$kind" -- $'a\nb' >"$tmp/out" 2>"$tmp/err"; then bad "$kind newline prompt unexpectedly succeeds"; else ok; fi
  has "$tmp/err" 'cannot contain newlines' "$kind newline prompt is rejected"
  is "$kind newline prompt starts nothing" test ! -s "$CLIENT_LOG" -a ! -s "$STUB_HC_LOG"
done
for flag in -h --help; do
  if "$repo/seats/agentboard-manager" "$flag" >"$tmp/help" 2>"$tmp/err"; then ok; else bad "$flag help exits zero"; fi
  has "$tmp/help" '[-- <prompt>]' "$flag help documents prompt"
done

echo "$((n - fail))/$n passed (manager launcher)"
[[ $fail -eq 0 ]]
