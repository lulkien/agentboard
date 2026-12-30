#!/usr/bin/env bash
# ./install.py against isolated homes (cargo and skills are stubs; nothing is built): skills, launcher links, one
# global agentboard MCP entry per client, and old role homes named as leftovers, never touched.
set -u
cd "$(dirname "$0")/.."
repo=$(pwd)
launcher=$repo/seats/agentboard-manager
unit=$repo/seats/systemd/agentboard.service
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# Every real client CLI writes under the temp $HOME, never a home the caller runs in.
unset CLAUDE_CONFIG_DIR GROK_HOME CODEX_HOME
real_codex=$(command -v codex || true)
real_claude=$(command -v claude || true)
real_grok=$(command -v grok || true)
real_agy=$(command -v agy || true)
real_opencode=$(command -v opencode || true)
real_command_code=$(command -v command-code || true)
real_copilot=$(command -v copilot || true)
real_freehand=$(command -v freehand || true)
n=0 fail=0
ok() { n=$((n + 1)); }
bad() { n=$((n + 1)); fail=$((fail + 1)); echo "FAIL: $*" >&2; }
is() { local name=$1; shift; if "$@"; then ok; else bad "$name"; fi; }
has() { local name=$1 needle=$2 file=$3; if grep -qF -- "$needle" "$file"; then ok; else bad "$name: missing '$needle' in $(cat "$file")"; fi; }

cases=0
newhome() { # newhome: a clean HOME
  cases=$((cases + 1))
  home=$tmp/h$cases
  mkdir -p "$home"
}
inst() { # inst [args]: run the installer; stdout in $tmp/out, stderr in $tmp/err
  HOME="$home" PATH="$tmp/bin:$PATH" ./install.py "$@" >"$tmp/out" 2>"$tmp/err"
}

# Client stubs ignore `mcp` calls (logging them), except in the one case that sets
# real_<cli>, where each stub hands the call to the real binary. The variable name
# for a hyphenated client replaces the hyphen with an underscore.
mkdir -p "$tmp/bin"
for cli in claude codex grok agy opencode command-code copilot freehand; do
  var="real_${cli//-/_}"
  cat >"$tmp/bin/$cli" <<SH
#!/usr/bin/env bash
var=$var
[ -n "\${!var:-}" ] && exec "\${!var}" "\$@"
if [ "\${STUB_MCP_STATEFUL:-}" = 1 ]; then exec "\$STUB_MCP_HELPER" "$cli" "\$@"; fi
echo "$cli \$*" >>"\${STUB_MCP_LOG:-/dev/null}"
case "\$2" in
  remove) [ -z "\${STUB_MCP_REMOVE_FAIL:-}" ] || { echo "\$STUB_MCP_REMOVE_FAIL" >&2; exit 1; } ;;
  add|add-json) [ -z "\${STUB_MCP_ADD_FAIL:-}" ] || { echo "\$STUB_MCP_ADD_FAIL" >&2; exit 1; } ;;
esac
exit 0
SH
  chmod 700 "$tmp/bin/$cli"
done
cat >"$tmp/bin/stub-mcp" <<'PYHELPER'
#!/usr/bin/env python3
import json, os, sys, tomllib
cli, args = sys.argv[1], sys.argv[2:]
if len(args) < 2 or args[0] != 'mcp': sys.exit(0)
cmd, a = args[1], args[2:]
home=os.environ['HOME']
paths={'claude':home+'/.claude.json','codex':home+'/.codex/config.toml','grok':home+'/.grok/config.toml','opencode':os.environ.get('XDG_CONFIG_HOME',home+'/.config')+'/opencode/opencode.json','command-code':home+'/.commandcode/mcp.json','agy':home+'/.gemini/config/mcp_config.json','copilot':os.environ.get('COPILOT_HOME',home+'/.copilot')+'/mcp-config.json','freehand':os.environ.get('FREEHAND_HOME',home+'/.freehand')+'/config.json'}
path=paths[cli]
def load():
 try:
  raw=open(path,'rb').read()
  return (tomllib.loads(raw.decode()) if path.endswith('.toml') else json.loads(raw)), raw
 except FileNotFoundError: return {}, b''
def save(data):
 os.makedirs(os.path.dirname(path),exist_ok=True)
 if path.endswith('.toml'):
  lines=[]
  key='mcp_servers'
  for name,entry in data.get(key,{}).items():
   lines.append(f'\n[mcp_servers.{name}]')
   for k,v in entry.items():
    if isinstance(v,dict):
     lines.append(f'\n[mcp_servers.{name}.{k}]')
     for sk,sv in v.items(): lines.append(f'{sk} = {json.dumps(sv)}')
    else: lines.append(f'{k} = {json.dumps(v)}')
  text='\n'.join(lines)+'\n'
 else: text=json.dumps(data,indent=2,sort_keys=True)+'\n'
 open(path,'w').write(text)
def target(d):
 if cli in ('opencode',): return d.setdefault('mcp',{}).setdefault('servers',{})
 key='mcp_servers' if cli in ('codex','grok','freehand') else 'mcpServers'
 return d.setdefault(key,{})
d,raw=load(); servers=target(d)
if cmd=='remove':
 name=next((x for x in a if not x.startswith('-')), 'agentboard')
 if name not in servers:
  print(f'No MCP server named "{name}" in user scope' if cli=='claude' else f'Error: MCP server "{name}" not found',file=sys.stderr);sys.exit(1)
 del servers[name];save(d);sys.exit(0)
if cmd not in ('add','add-json'): sys.exit(0)
if cli=='claude':
 name=a[-2]; entry=json.loads(a[-1])
elif cli=='command-code': name=a[-2]; entry=json.loads(a[-1])
elif cli=='codex':
 name=a[0]; entry={'url':a[a.index('--url')+1]}
 if '--bearer-token-env-var' in a: entry['bearer_token_env_var']=a[a.index('--bearer-token-env-var')+1]
elif cli=='grok':
 name=a[a.index('--transport')+2]; entry={'url':a[a.index('--transport')+3], 'headers':{'Authorization':a[a.index('-H')+1].replace('Authorization: ','')}}
elif cli=='opencode':
 name=a[-1]; entry={'url':a[a.index('--url')+1], 'headers':{'Authorization':a[a.index('--header')+1].replace('Authorization=','')}}
elif cli=='agy': name=a[0]; entry={'command':a[1], 'args':a[2:]}
elif cli=='copilot': name=a[0]; entry={'command':a[a.index('--')+1], 'args':a[a.index('--')+2:]}
else:
 name=a[0]
 if '--url' in a: entry={'url':a[a.index('--url')+1], 'headers':{'Authorization':a[a.index('--header')+1].replace('Authorization=','')}}
 else: entry={'command':a[a.index('--')+1], 'args':[]}
servers[name]=entry
save(d)
PYHELPER
chmod 700 "$tmp/bin/stub-mcp"
export STUB_MCP_HELPER="$tmp/bin/stub-mcp"
cat >"$tmp/bin/fake-claude" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$STUB_REAL_LOG"
SH
chmod 700 "$tmp/bin/fake-claude"
export STUB_REAL_LOG="$tmp/real-mcp.log" real_claude="$tmp/bin/fake-claude" STUB_MCP_STATEFUL=1
"$tmp/bin/claude" mcp add-json -s user probe '{"type":"http"}'
is "real client delegation precedes stateful stub" grep -qF 'mcp add-json -s user probe {"type":"http"}' "$STUB_REAL_LOG"
unset real_claude STUB_MCP_STATEFUL
# bunx is the preferred skills runner stub: it logs its arguments and tracking flag.
cat >"$tmp/bin/bunx" <<'SH'
#!/usr/bin/env bash
printf 'bunx %s | DO_NOT_TRACK=%s\n' "$*" "${DO_NOT_TRACK:-}" >>"$STUB_SKILLS_LOG"
echo "stub skills output"
exit "${STUB_SKILLS_EXIT:-0}"
SH
chmod 700 "$tmp/bin/bunx"
# cargo is always this stub: it logs its argv and exits $STUB_CARGO_EXIT (default 0).
cat >"$tmp/bin/cargo" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$STUB_CARGO_LOG"
exit "${STUB_CARGO_EXIT:-0}"
SH
chmod 700 "$tmp/bin/cargo"
export STUB_CARGO_LOG="$tmp/cargo.log"
export STUB_SKILLS_LOG="$tmp/skills.log"

# --- retired files are gone ---------------------------------------------------
is "per-seat cards and profiles are deleted" bash -c '! ls seats/claude seats/codex >/dev/null 2>&1'
is "role-home code is deleted from the installer" bash -c '! grep -qE "CODEX_SEAT_MARK|CLAUDE_SEAT_MARK|GROK_HOME_ROOT" install.py'

# --- fresh full install: skills, launcher, unit, and the exact global commands ---
newhome
: >"$tmp/mcp.log"
STUB_MCP_LOG="$tmp/mcp.log" inst --skip-binary; code=$?
is "fresh install exit" test "$code" -eq 0
is "manager launcher linked" test "$(readlink "$home/.local/bin/agentboard-manager")" = "$launcher"
is "orchestrator launcher linked" test "$(readlink "$home/.local/bin/agentboard-orchestrator")" = "$repo/seats/agentboard-orchestrator"
is "user unit linked" test "$(readlink "$home/.config/systemd/user/agentboard.service")" = "$unit"
has "unit restarts on failure" 'Restart=on-failure' "$home/.config/systemd/user/agentboard.service"
has "unit prevents exit one restart" 'RestartPreventExitStatus=1' "$home/.config/systemd/user/agentboard.service"
for s in analyst counter-analyst coder designer researcher manager reviewer team; do
  is "skill agentboard-$s exists" test -f "$repo/skills/agentboard-$s/SKILL.md"
  is "skill agentboard-$s frontmatter matches" grep -qE "^name: agentboard-$s$" "$repo/skills/agentboard-$s/SKILL.md"
  is "skill agentboard-$s is not manually linked" test ! -e "$home/.agents/skills/agentboard-$s"
done
has "skills CLI receives all deduplicated agents and tracking opt-out" "bunx skills@1.9.0 add $repo -g -a codex claude-code universal antigravity opencode command-code -s * -y | DO_NOT_TRACK=1" "$tmp/skills.log"
has "skills CLI success summary" "skills: bunx skills@1.9.0 add $repo -a codex claude-code universal antigravity opencode command-code" "$tmp/out"
has "codex add argv" "codex mcp add agentboard --url http://127.0.0.1:8765/mcp --bearer-token-env-var AGENTBOARD_ACTOR" "$tmp/mcp.log"
has "claude remove argv" "claude mcp remove -s user agentboard" "$tmp/mcp.log"
has "claude add argv" 'claude mcp add-json -s user agentboard {"type": "http", "url": "http://127.0.0.1:8765/mcp", "headers": {"Authorization": "Bearer ${AGENTBOARD_ACTOR}"}}' "$tmp/mcp.log"
has "grok add argv" 'grok mcp add -s user --transport http agentboard http://127.0.0.1:8765/mcp -H Authorization: Bearer ${AGENTBOARD_ACTOR}' "$tmp/mcp.log"
has "command-code add argv" 'command-code mcp add-json -s user agentboard {"transport": "http", "url": "http://127.0.0.1:8765/mcp", "headers": {"Authorization": "Bearer ${AGENTBOARD_ACTOR}"}}' "$tmp/mcp.log"
has "agy remove argv" "agy mcp remove agentboard" "$tmp/mcp.log"
has "agy add argv names the binary" "agy mcp add agentboard $home/.cargo/bin/agentboard mcp-stdio" "$tmp/mcp.log"
has "copilot remove argv" "copilot mcp remove agentboard" "$tmp/mcp.log"
has "copilot add argv names the binary" "copilot mcp add agentboard -- $home/.cargo/bin/agentboard mcp-stdio" "$tmp/mcp.log"
has "freehand add argv uses actor header substitution" 'freehand mcp add agentboard --url http://127.0.0.1:8765/mcp --header Authorization=Bearer ${AGENTBOARD_ACTOR}' "$tmp/mcp.log"
is "freehand is registered with no removal step" bash -c '! grep -q "freehand mcp remove" "$1"' _ "$tmp/mcp.log"
has "opencode add argv uses actor header substitution" 'opencode mcp add --global --url http://127.0.0.1:8765/mcp --header Authorization=Bearer {env:AGENTBOARD_ACTOR} agentboard' "$tmp/mcp.log"
is "skills CLI owns skill installation" test ! -e "$home/.gemini/config/skills" -a ! -e "$home/.claude/skills"
is "no role home is created" test ! -e "$home/.local/share/agentboard"
is "fresh install names no leftovers" bash -c '! grep -q "^note: leftover" "$1"' _ "$tmp/out"
has "done line" "done: agentboard installed" "$tmp/out"

# --- old role homes, legacy homes and cards: named as leftovers, byte-identical ---
newhome
seats=$home/.local/share/agentboard/seats
for seat in analyst coder manager reviewer; do
  for cli in codex claude grok; do
    mkdir -p "$seats/$seat/$cli"
    printf 'session of %s %s\n' "$seat" "$cli" >"$seats/$seat/$cli/session.log"
    printf 'credential\n' >"$seats/$seat/$cli/auth.json"
  done
done
mkdir -p "$home/.codex" "$home/.claude" "$home/.local/bin" "$home/.freehand/skills" "$home/.agents/skills/agentboard-librarian"
ln -s "$repo/seats/codex/coder.config.toml" "$home/.codex/coder.config.toml"
printf '{"agentboardGenerated":"x"}\n' >"$home/.claude/coder-mcp.json"
ln -s "$repo/seats/start-agentboard-manager" "$home/.local/bin/start-agentboard-manager"
ln -s /nonexistent/agentboard-librarian "$home/.freehand/skills/agentboard-librarian"
printf 'legacy\n' >"$home/.agents/skills/agentboard-librarian/SKILL.md"
before=$(cd "$home/.local/share/agentboard" && find . -type f -print0 | sort -z | xargs -0 cksum | cksum)
list_before=$(cd "$home/.local/share/agentboard" && find . | sort)
for run in first second; do
  inst --skip-binary; code=$?
  is "$run run with old homes exits 0" test "$code" -eq 0
  is "$run run leaves every home byte-identical" test "$(cd "$home/.local/share/agentboard" && find . -type f -print0 | sort -z | xargs -0 cksum | cksum)" = "$before"
  is "$run run adds nothing under the seats directory" test "$(cd "$home/.local/share/agentboard" && find . | sort)" = "$list_before"
  for seat in analyst coder manager reviewer; do
    for cli in codex claude grok; do
      has "$run run names $seat $cli home" "note: leftover from an older installer, no longer used; delete it by hand: $seats/$seat/$cli" "$tmp/out"
    done
  done
  has "$run run names the old Codex profile link" "delete it by hand: $home/.codex/coder.config.toml" "$tmp/out"
  has "$run run names the old Claude card" "delete it by hand: $home/.claude/coder-mcp.json" "$tmp/out"
  has "$run run names the old launcher link" "delete it by hand: $home/.local/bin/start-agentboard-manager" "$tmp/out"
  has "$run run names the dangling Freehand legacy skill link" "delete it by hand: $home/.freehand/skills/agentboard-librarian" "$tmp/out"
  has "$run run names the legacy agents skill dir" "delete it by hand: $home/.agents/skills/agentboard-librarian" "$tmp/out"
done
is "old Codex profile link kept" test -L "$home/.codex/coder.config.toml"
is "dangling Freehand legacy skill link kept" test -L "$home/.freehand/skills/agentboard-librarian"
is "legacy agents skill dir kept" test -f "$home/.agents/skills/agentboard-librarian/SKILL.md"

# --- manager launcher and user unit follow the foreign-link rules ---------------
newhome
mkdir -p "$home/.local/bin"
ln -s /old/checkout/agentboard-manager "$home/.local/bin/agentboard-manager"
inst --skip-binary; code=$?
is "foreign launcher link refused" test "$code" -eq 1
has "foreign launcher link diagnosed" 'foreign link:' "$tmp/err"
is "foreign launcher link preserved" test "$(readlink "$home/.local/bin/agentboard-manager")" = /old/checkout/agentboard-manager
is "foreign launcher refusal links no unit" test ! -e "$home/.config/systemd/user/agentboard.service"
inst --skip-binary --force
is "force replaces launcher link" test "$(readlink "$home/.local/bin/agentboard-manager")" = "$launcher"
newhome
mkdir -p "$home/.local/bin"
ln -s /old/checkout/agentboard-orchestrator "$home/.local/bin/agentboard-orchestrator"
inst --skip-binary; code=$?
is "foreign orchestrator link refused" test "$code" -eq 1
is "foreign orchestrator link preserved" test "$(readlink "$home/.local/bin/agentboard-orchestrator")" = /old/checkout/agentboard-orchestrator
inst --skip-binary --force
is "force replaces orchestrator link" test "$(readlink "$home/.local/bin/agentboard-orchestrator")" = "$repo/seats/agentboard-orchestrator"
newhome
mkdir -p "$home/.config/systemd/user"
ln -s /old/checkout/agentboard.service "$home/.config/systemd/user/agentboard.service"
inst --skip-binary; code=$?
is "foreign unit link refused" test "$code" -eq 1
has "foreign unit link diagnosed" 'foreign link:' "$tmp/err"
is "foreign unit refusal registers nothing" test ! -e "$home/.agents"
inst --skip-binary --force
is "force replaces unit link" test "$(readlink "$home/.config/systemd/user/agentboard.service")" = "$unit"

# --- skills CLI: each selected client maps to the planned agent target -------------
declare -A skill_target=( [codex]=codex [claude]=claude-code [grok]=universal [agy]=antigravity [opencode]=opencode [command-code]=command-code [copilot]=universal )
for agent in codex grok claude agy opencode command-code copilot; do
  newhome
  : >"$tmp/skills.log"
  inst --agent "$agent" --skip-binary; code=$?
  is "--agent $agent install succeeds" test "$code" -eq 0
  has "--agent $agent selects the planned skills target" "bunx skills@1.9.0 add $repo -g -a ${skill_target[$agent]} -s * -y | DO_NOT_TRACK=1" "$tmp/skills.log"
  is "--agent $agent creates no manual skill links" test ! -e "$home/.agents/skills" -a ! -e "$home/.claude/skills" -a ! -e "$home/.gemini/config/skills"
  is "--agent $agent leaves launcher and unit alone" test ! -e "$home/.local/bin/agentboard-manager" -a ! -e "$home/.local/bin/agentboard-orchestrator" -a ! -e "$home/.config/systemd/user/agentboard.service"
done

# copilot: skills through the skills CLI (universal target, shared with grok), one shim entry, a rerun replaces it
newhome
: >"$tmp/skills.log"; : >"$tmp/mcp.log"
STUB_MCP_LOG="$tmp/mcp.log" inst --agent copilot --skip-binary; code=$?
is "--agent copilot install succeeds" test "$code" -eq 0
has "--agent copilot selects the universal skills target" "bunx skills@1.9.0 add $repo -g -a universal -s * -y | DO_NOT_TRACK=1" "$tmp/skills.log"
has "--agent copilot removes then adds the binary entry" "copilot mcp add agentboard -- $home/.cargo/bin/agentboard mcp-stdio" "$tmp/mcp.log"
is "--agent copilot leaves launcher and unit alone" test ! -e "$home/.local/bin/agentboard-manager" -a ! -e "$home/.local/bin/agentboard-orchestrator" -a ! -e "$home/.config/systemd/user/agentboard.service"
# Freehand gets native skill links plus one header entry, and `add` replaces it
newhome
: >"$tmp/skills.log"; : >"$tmp/mcp.log"
STUB_MCP_LOG="$tmp/mcp.log" inst --agent freehand --skip-binary; code=$?
is "--agent freehand install succeeds" test "$code" -eq 0
is "--agent freehand runs no skills CLI" test ! -s "$tmp/skills.log"
for skill in agentboard-team agentboard-analyst agentboard-counter-analyst agentboard-coder agentboard-reviewer agentboard-designer agentboard-researcher agentboard-manager agentboard-orchestrator; do
  is "--agent freehand links $skill" test "$(readlink "$home/.freehand/skills/$skill")" = "$repo/skills/$skill"
done
has "--agent freehand registers the actor header entry" 'freehand mcp add agentboard --url http://127.0.0.1:8765/mcp --header Authorization=Bearer ${AGENTBOARD_ACTOR}' "$tmp/mcp.log"
is "--agent freehand leaves launcher and unit alone" test ! -e "$home/.local/bin/agentboard-manager" -a ! -e "$home/.local/bin/agentboard-orchestrator" -a ! -e "$home/.config/systemd/user/agentboard.service"

# npx is the fallback when bunx is absent; no runner fails before cargo or writes.
newhome
mkdir -p "$tmp/npxonly"
cat >"$tmp/npxonly/npx" <<'SH'
#!/usr/bin/env bash
printf 'npx %s | DO_NOT_TRACK=%s\n' "$*" "${DO_NOT_TRACK:-}" >>"$STUB_SKILLS_LOG"
exit 0
SH
chmod 700 "$tmp/npxonly/npx"
: >"$tmp/skills.log"
HOME="$home" PATH="$tmp/npxonly:/usr/bin:/bin" STUB_SKILLS_LOG="$tmp/skills.log" ./install.py --agent grok --skip-binary >"$tmp/out" 2>"$tmp/err"; code=$?
is "npx fallback succeeds" test "$code" -eq 0
has "npx fallback uses non-interactive pinned package" "npx -y skills@1.9.0 add $repo -g -a universal -s * -y | DO_NOT_TRACK=1" "$tmp/skills.log"
newhome
mkdir -p "$tmp/noskills"
ln -s "$(command -v python3)" "$tmp/noskills/python3"
: >"$STUB_CARGO_LOG"
HOME="$home" PATH="$tmp/noskills" ./install.py --agent grok >"$tmp/out" 2>"$tmp/err"; code=$?
is "missing skills runner refuses before cargo and writes" test "$code" -eq 1 -a ! -s "$STUB_CARGO_LOG" -a ! -e "$home/.agents" -a ! -e "$home/.local/bin/agentboard-manager"
has "missing skills runner explains requirement" "neither bunx nor npx found on PATH" "$tmp/err"
newhome
STUB_SKILLS_EXIT=1 inst --agent grok --skip-binary; code=$?
is "failing skills CLI exits 1" test "$code" -eq 1
has "failing skills CLI output is forwarded" "stub skills output" "$tmp/err"
newhome
: >"$tmp/skills.log"
HOME="$home" PATH="$tmp/npxonly:/usr/bin:/bin" STUB_SKILLS_LOG="$tmp/skills.log" ./install.py --agent copilot --skip-binary >"$tmp/out" 2>"$tmp/err"; code=$?
is "copilot skills use the npx fallback when bunx is missing" test "$code" -eq 0
has "copilot npx fallback targets universal" "npx -y skills@1.9.0 add $repo -g -a universal -s * -y | DO_NOT_TRACK=1" "$tmp/skills.log"
newhome
: >"$STUB_CARGO_LOG"
HOME="$home" PATH="$tmp/noskills" ./install.py --agent copilot >"$tmp/out" 2>"$tmp/err"; code=$?
is "copilot without a skills runner refuses before cargo and writes" test "$code" -eq 1 -a ! -s "$STUB_CARGO_LOG" -a ! -e "$home/.local/bin/agentboard-manager"
has "copilot without a skills runner explains requirement" "neither bunx nor npx found on PATH" "$tmp/err"

# --- the binary: cargo install after preflight, before any registration -----------
newhome
: >"$STUB_CARGO_LOG"
inst --agent grok; code=$?
is "default install builds the binary" test "$code" -eq 0 -a "$(cat "$STUB_CARGO_LOG")" = "install --path $repo --locked"
has "build is announced" "building: cargo install --path $repo --locked" "$tmp/out"
newhome
: >"$STUB_CARGO_LOG"
inst --agent grok --skip-binary; code=$?
is "--skip-binary never runs cargo" test "$code" -eq 0 -a ! -s "$STUB_CARGO_LOG"
newhome
: >"$STUB_CARGO_LOG"; : >"$tmp/mcp.log"
STUB_MCP_LOG="$tmp/mcp.log" STUB_CARGO_EXIT=101 inst; code=$?
is "failed build exits 1" test "$code" -eq 1
has "failed build says nothing else was written" "cargo install failed (exit 101); nothing else was written" "$tmp/err"
is "failed build writes no skill, launcher or MCP entry" test ! -e "$home/.agents" -a ! -e "$home/.local/bin/agentboard-manager" -a ! -s "$tmp/mcp.log"
newhome
mkdir -p "$home/.local/bin"
ln -s /old/checkout/agentboard-manager "$home/.local/bin/agentboard-manager"
: >"$STUB_CARGO_LOG"
inst; code=$?
is "preflight refusal never builds" test "$code" -eq 1 -a ! -s "$STUB_CARGO_LOG"
newhome
mkdir -p "$tmp/nocargo"
mkdir -p "$tmp/skillsonly"
ln -s "$tmp/bin/bunx" "$tmp/skillsonly/bunx"
HOME="$home" PATH="$tmp/nocargo:$tmp/skillsonly:/usr/bin:/bin" ./install.py --agent grok >"$tmp/out" 2>"$tmp/err"; code=$?
is "missing cargo refuses" test "$code" -eq 1 -a ! -e "$home/.agents"
has "missing cargo names the way out" "cargo not found; install Rust or rerun with --skip-binary" "$tmp/err"
newhome
HOME="$home" PATH="$tmp/nocargo:$tmp/skillsonly:/usr/bin:/bin" ./install.py --agent grok --skip-binary >"$tmp/out" 2>"$tmp/err"; code=$?
is "missing grok CLI is a note, not a failure" test "$code" -eq 0
has "missing grok CLI is named" "note: grok not found on PATH" "$tmp/err"

# --- a failing global MCP command fails the install and says why ---------------
newhome
STUB_MCP_ADD_FAIL="grok add exploded" inst --agent grok --skip-binary; code=$?
is "failing mcp add exits 1" test "$code" -eq 1
has "failing mcp add shows the CLI output" "grok add exploded" "$tmp/err"
newhome
: >"$tmp/mcp.log"
STUB_MCP_LOG="$tmp/mcp.log" STUB_MCP_REMOVE_FAIL="remove denied" inst --agent claude --skip-binary; code=$?
is "unexpected claude remove failure exits 1" test "$code" -eq 1
has "claude remove failure shows the CLI output" "remove denied" "$tmp/err"
is "claude add never runs after a failed remove" bash -c '! grep -q add-json "$1"' _ "$tmp/mcp.log"
newhome
STUB_MCP_REMOVE_FAIL='No MCP server named "agentboard" in user scope' inst --agent claude --skip-binary; code=$?
is "claude remove of an absent entry is tolerated" test "$code" -eq 0
newhome
STUB_MCP_REMOVE_FAIL='Error: MCP server "agentboard" not found' inst --agent agy --skip-binary; code=$?
is "agy remove of an absent entry is tolerated" test "$code" -eq 0
newhome
STUB_MCP_REMOVE_FAIL="remove denied" inst --agent agy --skip-binary; code=$?
is "unexpected agy remove failure exits 1" test "$code" -eq 1

# --- one global agentboard MCP entry per client, through the real CLIs -----------
{
  export STUB_MCP_STATEFUL=1 real_codex real_claude real_grok
  newhome
  seed() { HOME="$home" PATH="$tmp/bin:$PATH" "$@" >/dev/null 2>&1; }
  seed claude mcp add-json -s user keep '{"type":"http","url":"http://127.0.0.1:9/keep"}'
  seed codex mcp add keep --url http://127.0.0.1:9/keep
  mkdir -p "$home/.grok"
  printf '[mcp_servers.keep]\nurl = "http://127.0.0.1:9/keep"\n' >"$home/.grok/config.toml"
  global_shape() { # one agentboard entry per client, shaped as stated, keep survives
    HOME="$home" python3 - <<'PY'
import json, os, tomllib
home, url = os.environ["HOME"], "http://127.0.0.1:8765/mcp"
bearer = "Bearer ${AGENTBOARD_ACTOR}"
def cfg(path, toml):
    with open(path, "rb") as f:
        return tomllib.load(f) if toml else json.load(f)
claude = cfg(f"{home}/.claude.json", False)["mcpServers"]
codex = cfg(f"{home}/.codex/config.toml", True)["mcp_servers"]
grok = cfg(f"{home}/.grok/config.toml", True)["mcp_servers"]
for name, servers in (("claude", claude), ("codex", codex), ("grok", grok)):
    assert [k for k in servers if k == "agentboard"] == ["agentboard"], name
    assert "keep" in servers, name
    assert servers["agentboard"]["url"] == url, name
assert claude["agentboard"]["headers"]["Authorization"] == bearer
assert grok["agentboard"]["headers"]["Authorization"] == bearer
assert codex["agentboard"]["bearer_token_env_var"] == "AGENTBOARD_ACTOR"
PY
  }
  for run in first second; do
    inst --skip-binary; code=$?
    is "global MCP $run install exits 0" test "$code" -eq 0
    is "global MCP $run install: one agentboard entry per client, keep survives" global_shape
  done
  unset real_codex real_claude real_grok STUB_MCP_STATEFUL
}

# --- opencode: global MCP registration is idempotent through the real CLI ------
{
  export STUB_MCP_STATEFUL=1 real_opencode
  newhome
  seed() { HOME="$home" XDG_CONFIG_HOME="$home/config" PATH="$tmp/bin:$PATH" "$@" >/dev/null 2>&1; }
  seed opencode mcp add --global --url http://127.0.0.1:9/keep --header 'Authorization=Bearer keep' keep
  opencode_shape() {
    XDG_CONFIG_HOME="$home/config" python3 - <<'PY'
import json, os
path = os.path.join(os.environ["XDG_CONFIG_HOME"], "opencode", "opencode.json")
servers = json.load(open(path))["mcp"]["servers"]
assert [k for k in servers if k == "agentboard"] == ["agentboard"]
entry = servers["agentboard"]
assert entry["url"] == "http://127.0.0.1:8765/mcp", entry
assert entry["headers"]["Authorization"] == "Bearer {env:AGENTBOARD_ACTOR}", entry
assert "keep" in servers
PY
  }
  for run in first second; do
    XDG_CONFIG_HOME="$home/config" inst --agent opencode --skip-binary; code=$?
    is "opencode $run install exits 0" test "$code" -eq 0
    is "opencode $run install keeps one agentboard entry and the unrelated entry" opencode_shape
  done
  unset real_opencode STUB_MCP_STATEFUL
}

# --- command-code: global MCP registration is idempotent through the real CLI --
{
  export STUB_MCP_STATEFUL=1 real_command_code
  newhome
  seed() { HOME="$home" PATH="$tmp/bin:$PATH" "$@" >/dev/null 2>&1; }
  seed command-code mcp add-json -s user keep '{"transport":"http","url":"http://127.0.0.1:9/keep"}'
  command_code_shape() {
    HOME="$home" python3 - <<'PY'
import json, os
servers = json.load(open(os.path.join(os.environ["HOME"], ".commandcode", "mcp.json")))["mcpServers"]
assert [k for k in servers if k == "agentboard"] == ["agentboard"]
entry = servers["agentboard"]
assert entry["url"] == "http://127.0.0.1:8765/mcp", entry
assert entry["headers"]["Authorization"] == "Bearer ${AGENTBOARD_ACTOR}", entry
assert "keep" in servers
PY
  }
  for run in first second; do
    inst --agent command-code --skip-binary; code=$?
    is "command-code $run install exits 0" test "$code" -eq 0
    is "command-code $run install keeps one agentboard entry and the unrelated entry" command_code_shape
  done
  unset real_command_code STUB_MCP_STATEFUL
}

# --- agy: one stdio-shim entry, replacing any earlier one, through the real CLI ---
{
  export STUB_MCP_STATEFUL=1 real_agy
  newhome
  shim=$home/.cargo/bin/agentboard
  seed() { HOME="$home" PATH="$tmp/bin:$PATH" "$@" >/dev/null 2>&1; }
  seed agy mcp add keep /bin/true
  seed agy mcp add -t http agentboard http://127.0.0.1:8765/mcp/antigravity
  agy_shape() {
    python3 - "$home/.gemini/config/mcp_config.json" "$shim" <<'PY'
import json, sys
servers = json.load(open(sys.argv[1]))["mcpServers"]
assert [k for k in servers if k == "agentboard"] == ["agentboard"]
entry = servers["agentboard"]
assert entry["command"] == sys.argv[2] and entry.get("args") == ["mcp-stdio"] and "serverUrl" not in entry and "env" not in entry, entry
assert "keep" in servers
PY
  }
  inst --agent agy --skip-binary; code=$?
  is "agy first install exits 0" test "$code" -eq 0
  is "agy first install: one shim entry replaces the serverUrl entry, keep survives" agy_shape
  cp "$home/.gemini/config/mcp_config.json" "$tmp/agy-config-first"
  inst --agent agy --skip-binary; code=$?
  is "agy second install exits 0" test "$code" -eq 0
  is "agy second install: still one shim entry" agy_shape
  is "agy second install leaves the config byte-identical" cmp -s "$tmp/agy-config-first" "$home/.gemini/config/mcp_config.json"
  is "agy install never writes the CLI settings" test ! -e "$home/.gemini/antigravity-cli/settings.json"
  is "agy skills CLI stub creates no manual skill link" test ! -e "$home/.gemini/config/skills/agentboard-analyst"
  unset real_agy STUB_MCP_STATEFUL
}

# --- copilot: one shim entry, replacing any earlier one, through the real CLI ---
{
  export STUB_MCP_STATEFUL=1 real_copilot
  newhome
  export COPILOT_HOME=$home/.copilot
  shim=$home/.cargo/bin/agentboard
  seed() { HOME="$home" PATH="$tmp/bin:$PATH" "$@" >/dev/null 2>&1; }
  seed copilot mcp add keep -- /bin/true
  seed copilot mcp add --transport http agentboard http://127.0.0.1:8765/mcp
  copilot_shape() {
    python3 - "$COPILOT_HOME/mcp-config.json" "$shim" <<'PY'
import json, sys
servers = json.load(open(sys.argv[1]))["mcpServers"]
assert [k for k in servers if k == "agentboard"] == ["agentboard"]
entry = servers["agentboard"]
assert entry["command"] == sys.argv[2] and entry.get("args") == ["mcp-stdio"], entry
assert "url" not in entry, entry
assert "keep" in servers
PY
  }
  inst --agent copilot --skip-binary; code=$?
  is "copilot first install exits 0" test "$code" -eq 0
  is "copilot first install: one shim entry replaces the http entry, keep survives" copilot_shape
  inst --agent copilot --skip-binary; code=$?
  is "copilot second install exits 0" test "$code" -eq 0
  is "copilot second install: still one shim entry" copilot_shape
  unset COPILOT_HOME real_copilot STUB_MCP_STATEFUL
}

# --- freehand: one header entry, replacing any earlier one, through the real CLI ---
{
  export STUB_MCP_STATEFUL=1 real_freehand
  newhome
  export FREEHAND_HOME=$home/.freehand
  seed() { HOME="$home" PATH="$tmp/bin:$PATH" "$@" >/dev/null 2>&1; }
  seed freehand mcp add keep -- /bin/true
  seed freehand mcp add agentboard --url http://127.0.0.1:9999/mcp
  freehand_shape() {
    python3 - "$FREEHAND_HOME/config.json" <<'INNER'
import json, sys
servers = json.load(open(sys.argv[1]))["mcp_servers"]
assert [k for k in servers if k == "agentboard"] == ["agentboard"]
entry = servers["agentboard"]
assert entry["url"] == "http://127.0.0.1:8765/mcp", entry
assert entry["headers"] == {"Authorization": "Bearer ${AGENTBOARD_ACTOR}"}, entry
assert entry.get("command") is None, entry
assert "keep" in servers
INNER
  }
  inst --agent freehand --skip-binary; code=$?
  is "freehand first install exits 0" test "$code" -eq 0
  is "freehand first install: the actor header entry replaces the seed, keep survives" freehand_shape
  inst --agent freehand --skip-binary; code=$?
  is "freehand second install exits 0" test "$code" -eq 0
  is "freehand second install: still one entry" freehand_shape
  unset FREEHAND_HOME real_freehand STUB_MCP_STATEFUL
}

# --- help and the three-flag surface -----------------------------------------
newhome
for args in -h --help; do
  inst $args; code=$?
  is "$args exits 0" test "$code" -eq 0
  has "$args shows usage" 'usage: install.py [-h] [--agent AGENT[,AGENT...]] [--force] [--skip-binary]' "$tmp/out"
  has "$args lists freehand" 'freehand' "$tmp/out"
  is "$args writes nothing" test ! -e "$home/.agents" -a ! -e "$home/.local/bin"
done
# argparse may wrap the help, so the exact published client set is asserted on the refusal line.
inst --agent nosuchclient; code=$?
is "an unknown --agent client exits usage 2" test "$code" -eq 2
has "--agent refuses with the whole client list" 'expects a comma-list of codex,claude,grok,agy,opencode,command-code,copilot,freehand without duplicates' "$tmp/err"
for flag in --grok-only --skip-grok --bogus; do
  # shellcheck disable=SC2086
  inst $flag; code=$?
  is "removed flag $flag exits usage 2" test "$code" -eq 2 -a ! -e "$home/.agents"
  has "removed flag $flag prints usage" 'usage: install.py [-h] [--agent AGENT[,AGENT...]] [--force] [--skip-binary]' "$tmp/err"
done

echo "$((n - fail))/$n passed (installer)"
[ "$fail" -eq 0 ]
