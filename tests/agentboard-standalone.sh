#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
n=0 fail=0
ok() { n=$((n + 1)); }
bad() { n=$((n + 1)); fail=$((fail + 1)); echo "FAIL: $*" >&2; }
is() { local label=$1; shift; if "$@"; then ok; else bad "$label"; fi; }
mkdir "$tmp/bin"
cat >"$tmp/bin/client" <<'SH'
#!/usr/bin/env bash
printf 'EXEC %s <%s> ACTOR=%s\n' "${0##*/}" "$*" "${AGENTBOARD_ACTOR:-}" >>"$CLIENT_LOG"
SH
chmod +x "$tmp/bin/client"
for c in claude codex grok agy opencode command-code freehand; do ln -s client "$tmp/bin/$c"; done
for v in $(compgen -e HC_); do unset "$v"; done
unset HERDR_ENV HERDR_PANE_ID HERDR_TAB_ID
export PATH="$tmp/bin:$PATH" CLIENT_LOG="$tmp/client.log"
repo=$PWD
for kind in claude codex grok agy opencode command-code freehand; do
  : >"$CLIENT_LOG"
  if "$repo/seats/agentboard-standalone" "$kind" >"$tmp/out" 2>"$tmp/err"; then ok; else bad "$kind plain-shell launch"; fi
  is "$kind runs as manager" grep -Fq "EXEC $kind " "$CLIENT_LOG"
  is "$kind actor is manager" grep -Fq 'ACTOR=manager' "$CLIENT_LOG"
  if [[ $kind == grok || $kind == freehand ]]; then is "$kind explains manual prompt" grep -Fq 'type: /agentboard-standalone' "$tmp/err"; fi
done
"$repo/seats/agentboard-standalone" codex -- 'hello there' >/dev/null 2>&1
is 'codex receives skill prompt' grep -Fq 'agentboard-standalone hello there' "$CLIENT_LOG"
if "$repo/seats/agentboard-standalone" invalid >/dev/null 2>&1; then bad 'invalid client accepted'; else ok; fi
if "$repo/seats/agentboard-standalone" codex hello >/dev/null 2>&1; then bad 'prompt without separator accepted'; else ok; fi
for kind in grok freehand; do
  if "$repo/seats/agentboard-standalone" "$kind" -- $'first\nsecond' >"$tmp/out" 2>"$tmp/err"; then
    bad "$kind accepted newline prompt"
  else
    ok
  fi
  is "$kind newline refusal is explicit" grep -Fq "prompt for $kind cannot contain newlines" "$tmp/err"
done
"$repo/seats/agentboard-standalone" --help >"$tmp/help" 2>&1
is 'help states plain-shell and hc availability' grep -Fq 'Command Code and Freehand work in plain shell and hc' "$tmp/help"
if "$repo/seats/agentboard-standalone" --help >/dev/null 2>&1; then ok; else bad 'help failed'; fi
# hc runs in its current terminal with the manager actor.
cat >"$tmp/bin/hc" <<'SH'
#!/usr/bin/env bash
echo "HC $*" >>"$HC_LOG"
SH
chmod +x "$tmp/bin/hc"
export HC_LOG="$tmp/hc.log" HC_TERMINAL_ID=t77
: >"$HC_LOG"
: >"$CLIENT_LOG"
"$repo/seats/agentboard-standalone" claude >/dev/null 2>&1
is 'hc launches client as manager' grep -Fq 'ACTOR=manager' "$CLIENT_LOG"
is 'hc does not start another terminal' bash -c '! grep -q "HC run" "$1"' _ "$HC_LOG"
unset HC_LOG HC_TERMINAL_ID
for v in $(compgen -e HC_); do unset "$v"; done
# herdr renames this tab and schedules the client with the standalone name.
cat >"$tmp/bin/herdr" <<'SH'
#!/usr/bin/env bash
echo "HERDR $*" >>"$HERDR_LOG"
if [[ $1 == pane && $2 == process-info ]]; then
  echo '{"result":{"process_info":{"foreground_process_group_id":4,"shell_pid":4}}}'
fi
SH
chmod +x "$tmp/bin/herdr"
export HERDR_LOG="$tmp/herdr.log" HERDR_ENV=1 HERDR_PANE_ID=p1 HERDR_TAB_ID=t1
"$repo/seats/agentboard-standalone" claude >/dev/null 2>&1
for _ in {1..50}; do grep -q 'agent start standalone' "$HERDR_LOG" && break; sleep 0.02; done
is 'herdr renames tab standalone' grep -Fq 'tab rename t1 standalone' "$HERDR_LOG"
is 'herdr starts standalone agent' grep -Fq 'agent start standalone --kind claude' "$HERDR_LOG"
if "$repo/seats/agentboard-standalone" freehand >/dev/null 2>&1; then bad 'herdr accepts freehand'; else ok; fi
unset HERDR_ENV HERDR_PANE_ID HERDR_TAB_ID HERDR_LOG
printf '%s/%s passed (standalone launcher)\n' "$((n-fail))" "$n"
((fail == 0))
