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
if [[ ${0##*/} == copilot ]]; then
  { printf 'ARGV'; printf ' <%s>' "$@"; printf '\n'
    printf 'ENV COPILOT_ALLOW_ALL=%s COPILOT_HOME=%s\n' "${COPILOT_ALLOW_ALL:-}" "${COPILOT_HOME:-}"; } >>"$CLIENT_LOG"
fi
SH
chmod +x "$tmp/bin/client"
for c in claude codex grok agy opencode command-code freehand copilot; do ln -s client "$tmp/bin/$c"; done
for v in $(compgen -e HC_); do unset "$v"; done
export PATH="$tmp/bin:$PATH" CLIENT_LOG="$tmp/client.log"
repo=$PWD
# HERDR_ENV alone is ignored: standalone still launches directly in this shell.
: >"$CLIENT_LOG"
if (export HERDR_ENV=1 HERDR_PANE_ID=pane-7 HERDR_TAB_ID=tab-3; "$repo/seats/agentboard-standalone" claude) >"$tmp/out" 2>"$tmp/err"; then
  ok
else
  bad 'HERDR_ENV-only standalone did not use plain shell'
fi
is 'HERDR_ENV-only standalone launches client directly' grep -Fq 'EXEC claude ' "$CLIENT_LOG"
for kind in claude codex grok agy opencode command-code freehand copilot; do
  : >"$CLIENT_LOG"
  if "$repo/seats/agentboard-standalone" "$kind" >"$tmp/out" 2>"$tmp/err"; then ok; else bad "$kind plain-shell launch"; fi
  is "$kind runs as manager" grep -Fq "EXEC $kind " "$CLIENT_LOG"
  is "$kind actor is manager" grep -Fq 'ACTOR=manager' "$CLIENT_LOG"
  if [[ $kind == grok || $kind == freehand ]]; then is "$kind explains manual prompt" grep -Fq 'type: /agentboard-standalone' "$tmp/err"; fi
done
# copilot: exact argv (permission bypass, interactive entry prompt, no pinned model), cwd trust, own home kept
export COPILOT_HOME=/inherited/copilot
exact_line() { if grep -Fxq -- "$2" "$1"; then ok; else bad "$3"; fi; }
: >"$CLIENT_LOG"; "$repo/seats/agentboard-standalone" copilot >/dev/null 2>&1
exact_line "$CLIENT_LOG" 'ARGV <--yolo> <-i> </agentboard-standalone>' 'copilot exact argv'
exact_line "$CLIENT_LOG" 'ENV COPILOT_ALLOW_ALL=true COPILOT_HOME=/inherited/copilot' 'copilot trusts cwd and keeps its own COPILOT_HOME'
is 'copilot pins no model or effort' bash -c '! grep -Eq -- "--model|--reasoning-effort" "$1"' _ "$CLIENT_LOG"
: >"$CLIENT_LOG"; "$repo/seats/agentboard-standalone" copilot -- focus on T9 >/dev/null 2>&1
exact_line "$CLIENT_LOG" 'ARGV <--yolo> <-i> </agentboard-standalone focus on T9>' 'copilot prompt joins into the entry'
: >"$CLIENT_LOG"; "$repo/seats/agentboard-standalone" copilot -- '-dash --flag' >/dev/null 2>&1
exact_line "$CLIENT_LOG" 'ARGV <--yolo> <-i> </agentboard-standalone -dash --flag>' 'copilot hyphen-leading prompt stays text'
: >"$CLIENT_LOG"; "$repo/seats/agentboard-standalone" copilot -- $'first\nsecond' >/dev/null 2>&1
is 'copilot newline prompt reaches -i intact' bash -c 'diff <(sed -n "3,4p" "$1") <(printf "%s\n%s\n" "ARGV <--yolo> <-i> </agentboard-standalone first" "second>") >/dev/null' _ "$CLIENT_LOG"
unset COPILOT_HOME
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
echo "$((n - fail))/$n passed (standalone launcher)"
[[ $fail -eq 0 ]]
