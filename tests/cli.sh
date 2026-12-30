#!/usr/bin/env bash
# CLI surface for the LMDB board. Every section uses a scratch board: no server,
# no live state, no shared state between sections.
set -u
B=${AGENTBOARD_TEST_BIN:-$PWD/target/debug/agentboard}
[ -x "$B" ] || { echo "FAIL: no binary at $B; cargo build first"; exit 1; }
S=$(mktemp -d "${TMPDIR:-/tmp}/agentboard-cli.XXXXXX")
trap 'rm -rf "$S"' EXIT
export AGENTBOARD_ACTOR=manager
export AGENTBOARD_PROJECT=0
unset AGENTBOARD_MAP_SIZE_MB
n=0
pass=0 fail=0
ok() { n=$((n + 1)); pass=$((pass + 1)); }
bad() { n=$((n + 1)); fail=$((fail + 1)); echo "FAIL: $*"; }
check() { local name=$1 want=$2 got=$3; [[ "$got" == "$want" ]] && ok || bad "$name: want '$want' got '$got'"; }
has() { local name=$1 needle=$2 hay=$3; [[ "$hay" == *"$needle"* ]] && ok || bad "$name: missing '$needle' in '$hay'"; }
lacks() { local name=$1 needle=$2 hay=$3; [[ "$hay" != *"$needle"* ]] && ok || bad "$name: unexpected '$needle' in '$hay'"; }
fresh() { AGENTBOARD_DB="$S/board-$1"; export AGENTBOARD_DB; }

# --- daemon CLI skeleton (the HTTP behaviour is proved by tests/daemon.py) -----
out=$("$B" daemon --help 2>&1); code=$?
check "daemon --help exits 0" 0 "$code"
has "daemon help names the default address" "127.0.0.1:8765" "$out"
out=$("$B" </dev/null 2>&1); code=$?
check "bare command shows help and exits usage" 2 "$code"
has "bare command prints usage" "Usage: agentboard" "$out"
out=$("$B" serve 2>&1); code=$?
check "removed serve command exits usage" 2 "$code"
has "removed serve names the invalid subcommand" "unrecognized subcommand 'serve'" "$out"
out=$("$B" daemon 0.0.0.0:0 --db "$S/daemon-board" 2>&1); code=$?
check "daemon refuses 0.0.0.0 without the flag" 1 "$code"
has "daemon 0.0.0.0 refusal names the flag" "--allow-non-loopback" "$out"
out=$("$B" daemon [::]:0 --db "$S/daemon-board" 2>&1); code=$?
check "daemon refuses [::] without the flag" 1 "$code"
has "daemon [::] refusal names the flag" "--allow-non-loopback" "$out"
out=$("$B" daemon 127.0.0.1:0 --allow-mcp-ip 0.0.0.0 --db "$S/daemon-board" 2>&1); code=$?
check "daemon refuses --allow-mcp-ip 0.0.0.0" 1 "$code"
has "daemon --allow-mcp-ip 0.0.0.0 names unspecified" "unspecified" "$out"
out=$("$B" daemon 127.0.0.1:0 --allow-mcp-ip :: --db "$S/daemon-board" 2>&1); code=$?
check "daemon refuses --allow-mcp-ip ::" 1 "$code"
has "daemon --allow-mcp-ip :: names unspecified" "unspecified" "$out"
out=$("$B" daemon 127.0.0.1:0 --allow-mcp-ip not-an-ip --db "$S/daemon-board" 2>&1); code=$?
check "daemon rejects invalid --allow-mcp-ip" 2 "$code"
out=$("$B" daemon 192.168.1.50:0 --db "$S/daemon-board" 2>&1); code=$?
check "daemon refuses a non-loopback bind without the flag" 1 "$code"
has "daemon refusal names the flag" "--allow-non-loopback" "$out"

# --- path and add ----------------------------------------------------------
fresh a
out=$("$B" path) || bad "path exit"
check "path prints the resolved board" "$AGENTBOARD_DB" "$out"
mkdir -p "$S/no-home"
out=$(cd "$S/no-home" && env -u HOME -u XDG_STATE_HOME -u AGENTBOARD_DB "$B" ls 2>&1); code=$?
check "missing HOME refuses board default" 1 "$code"
has "missing HOME names HOME" "HOME" "$out"
[ ! -e "$S/no-home/.local/state/agentboard/lmdb" ] && ok || bad "missing HOME created a board directory"
out=$("$B" add "first task" --description "context here" --goal "done when green" --priority P2)
has "add prints ok" "ok" "$out"
has "add prints the record" "T1 todo" "$out"
has "add prints a cursor" "cursor 1" "$out"
"$B" add "second task" --priority P1 >/dev/null
out=$("$B" ls)
has "ls totals" "total 2" "$out"
check "lowest priority first" "T2" "$(printf '%s\n' "$out" | head -1 | cut -d' ' -f1)"
has "ls prints a cursor" "cursor " "$out"
out=$("$B" ls --status todo --limit 1)
has "status filter keeps the row" "T2" "$out"
check "limit one row" 1 "$(printf '%s\n' "$out" | rtk rg -c '^T[0-9]+ ')"
out=$("$B" ls --status done)
check "explicit done filter lists nothing" "no tasks" "$(printf '%s\n' "$out" | head -1)"

# --- values that start with a dash are values -----------------------------
fresh b
out=$("$B" add "- dash title" --description "- dash body") || bad "hyphen title exit"
has "hyphen title stored" "- dash title" "$("$B" ls)"
has "hyphen description stored" "- dash body" "$("$B" get 1)"

# --- refusals name what is wrong ------------------------------------------
fresh c
out=$(AGENTBOARD_ACTOR= "$B" add "no actor" 2>&1); code=$?
check "actor refusal exit" 1 "$code"
has "actor refusal names the fix" "AGENTBOARD_ACTOR" "$out"
out=$("$B" add "bad status" --status queued 2>&1); code=$?
check "unknown status exit" 1 "$code"
has "unknown status names the value" 'unknown task status: "queued"' "$out"
out=$("$B" add "unknown assignee" --assignee researcher 2>&1); code=$?
check "unknown assignee exit" 1 "$code"
has "unknown assignee text" "unknown assignee" "$out"
has "unknown assignee advice is adapter-neutral" 'use new_actor / --new-actor to register the target' "$out"
out=$("$B" add "stranger" --assignee researcher --new-actor)
has "new actor registers the name" "researcher" "$out"

# --- truncation, full text, comments -------------------------------------
fresh d
long=$(printf 'x%.0s' {1..400})
"$B" add "long body" --description "$long" --goal "short goal" >/dev/null
out=$("$B" get 1)
has "compact description is truncated" "…" "$out"
lacks "compact description hides the tail" "$long" "$out"
out=$("$B" get 1 --full)
has "full description is complete" "$long" "$out"
out=$("$B" comment 1 --body "starting now")
has "comment ack" "cursor 2" "$out"
out=$("$B" get 1)
has "a comment leaves the revision" "revision 1" "$out"
out=$("$B" comment 1 --body "-dash body")
has "hyphen comment body accepted" "ok" "$out"
out=$("$B" --actor " bad name" update 1 --if-revision 99 --comment hi 2>&1); code=$?
check "comment-only update refuses an invalid actor" 1 "$code"
out=$("$B" agents)
lacks "invalid actor never joins the roster" "bad name" "$out"

# --- long comment text is reachable, and a long title survives --full -----
fresh d2
long_comment=$(printf 'c%.0s' {1..400})
long_title=$(printf 't%.0s' {1..100})
"$B" add "$long_title" >/dev/null
"$B" comment 1 --body "$long_comment" >/dev/null
out=$("$B" feed --kind commented)
lacks "compact feed truncates the comment" "$long_comment" "$out"
has "compact feed marks the cut" "…" "$out"
out=$("$B" feed --kind commented --full)
has "feed --full returns the whole comment" "$long_comment" "$out"
out=$("$B" get 1)
has "compact record truncates the title" "…" "$out"
out=$("$B" get 1 --full)
has "get --full returns the whole title" "$long_title" "$out"
lacks "get --full leaves no marker" "…" "$out"
out=$("$B" get 1 --fields title,assignee)
check "selected get starts with task id" T1 "$(printf '%s\n' "$out" | head -1)"
check "selected get has requested fields only" "title ${long_title:0:71}…
assignee -" "$(printf '%s\n' "$out" | tail -2)"
out=$("$B" get 1 --fields nope 2>&1); code=$?
check "unknown get field exit" 1 "$code"
has "unknown get field names field" 'unknown task field "nope"' "$out"
check "empty selected fields preserve default record" "$("$B" get 1)" "$("$B" get 1 --fields '')"
# --- delta-only task comment reads ---------------------------------------
fresh comment_reads
"$B" add "comment row" >/dev/null
"$B" comment 1 --body first >/dev/null
"$B" comment 1 --body "$(printf 'x%.0s' {1..400})" >/dev/null
out=$("$B" get 1 --tail-comments 1)
has "get tail comments selects newest" "commented T1" "$out"
lacks "get tail comments excludes older comment" "| first" "$out"
has "get tail comments prints cursor" "comments_cursor " "$out"
lacks "compact task comments truncate" "$(printf 'x%.0s' {1..400})" "$out"
out=$("$B" get 1 --comments-after 2 --fields revision,status)
has "comments after cursor selects new comment" "commented" "$out"
lacks "comments after excludes pre-cursor comment" "| first" "$out"
check "comments after works with selected fields" T1 "$(printf '%s\n' "$out" | head -1)"
out=$("$B" get 1 --tail-comments 1 --full)
has "full task comments preserve body" "$(printf 'x%.0s' {1..400})" "$out"
out=$("$B" get 1 --tail-comments 0)
has "zero tail reports older comments" "older true" "$out"
out=$("$B" get 1 --comments-after invalid 2>&1); code=$?
check "invalid comments cursor exits one" 1 "$code"
out=$("$B" get 1 --comments-after foreign-board:1 2>&1); code=$?
check "foreign comments cursor exits one" 1 "$code"
has "foreign comments cursor names mismatch" "different board" "$out"

indented=$'line one\n    line two'
"$B" add "indented body" --description "$indented" >/dev/null
out=$("$B" get 2 --full)
has "full text keeps inner whitespace" "line two" "$out"
check "full text keeps the indented line intact" 1 "$(printf '%s\n' "$out" | rtk rg -c '^    line two$')"

# --- seat reports: append, replace, file input, full read only -----------
fresh r
"$B" add "report row" >/dev/null
"$B" update 1 --if-revision 1 --coder-report $'## Coder report 01\nbuilt' >/dev/null
out=$("$B" get 1)
lacks "compact record hides the coder report" "## Coder report 01" "$out"
out=$("$B" get 1 --full)
has "full record shows the coder report" "## Coder report 01" "$out"
out=$("$B" update 1 --if-revision 2 --coder-report $'## Coder report 02\nfixed')
has "report update moves the revision" "revision 3" "$out"
out=$("$B" get 1 --full)
has "a second report keeps the first" "## Coder report 01" "$out"
has "a second report appends a section marker" "---" "$out"
has "a second report is present" "## Coder report 02" "$out"
"$B" update 1 --if-revision 3 --coder-report "short" --replace-report >/dev/null
out=$("$B" get 1 --full)
lacks "replace drops the old sections" "## Coder report 01" "$out"
has "replace stores the new body" "coder_report short" "$out"
out=$("$B" get 1 --fields coder_report --full)
check "selected report starts with task id" T1 "$(printf '%s\n' "$out" | head -1)"
check "selected report returns stored bytes only" $'T1\ncoder_report short' "$out"
printf '## Reviewer report 01\nverdict' > "$S/review-report.md"
"$B" update 1 --if-revision 4 --reviewer-report-file "$S/review-report.md" >/dev/null
out=$("$B" get 1 --full)
has "report file is read" "## Reviewer report 01" "$out"
out=$("$B" update 1 --if-revision 5 --analyst-report "text" --analyst-report-file "$S/review-report.md" 2>&1); code=$?
check "report text and file conflict exit" 1 "$code"
has "report text and file conflict text" "not both" "$out"
printf '## Coder report 03\nfrom stdin' | "$B" update 1 --if-revision 5 --coder-report-file - >/dev/null
out=$("$B" get 1 --full)
has "report stdin is read" "## Coder report 03" "$out"
out=$("$B" update 1 --if-revision 6 --analyst-report " " 2>&1); code=$?
check "empty report append exit" 1 "$code"
has "empty report append text" "report body must be nonempty when appending" "$out"

# --- bounded free text writes -------------------------------------------
fresh limits
at_limit=$(python3 -c 'print("界" * 32768, end="")')
over_limit=$(python3 -c 'print("d" * 32769, end="")')
python3 -c 'print("d" * 32769, end="")' > "$S/over-limit"
"$B" add "at limit" --description "$at_limit" >/dev/null
out=$("$B" add "over limit" --description "$over_limit" 2>&1); code=$?
check "oversized description exits 1" 1 "$code"
has "oversized description names field size and limit" "description is 32769 characters; the limit is 32768" "$out"
out=$("$B" add "over limit goal" --goal "$over_limit" 2>&1); code=$?
check "oversized goal exits 1" 1 "$code"
has "oversized goal names field size and limit" "goal is 32769 characters; the limit is 32768" "$out"
out=$("$B" comment 1 --body-file "$S/over-limit" 2>&1); code=$?
check "oversized comment exits 1" 1 "$code"
has "oversized comment names size and limit" "comment is 32769 characters; the limit is 32768" "$out"
python3 -c 'print("r" * 200000, end="")' > "$S/report"
"$B" update 1 --if-revision 1 --coder-report-file "$S/report" >/dev/null
append_to_limit=$(python3 -c 'print("y" * 62137, end="")')
"$B" update 1 --if-revision 2 --coder-report "$append_to_limit" >/dev/null
out=$("$B" update 1 --if-revision 3 --coder-report "x" 2>&1); code=$?
check "report total over limit exits 1" 1 "$code"
has "report refusal names field and limit" "coder_report is 262152 characters; the limit is 262144" "$out"

# --- a negative priority is a value, and history is reachable -------------
fresh d3
"$B" add "urgent" --priority P0 >/dev/null
has "P0 priority stored" "prio P0" "$("$B" ls)"
"$B" add "later" --priority P2 >/dev/null
out=$("$B" feed --after 0)
first=$(printf '%s\n' "$out" | head -1)
has "after 0 starts at the oldest event" "created" "$first"
check "after 0 replays both creations" 2 "$(printf '%s\n' "$out" | rtk rg -c ' created  T')"
out=$("$B" update 1 --if-revision 1 --assignee reviewer --clear-assignee 2>&1); code=$?
check "assignee and clear-assignee conflict exit" 1 "$code"
has "assignee and clear-assignee conflict text" "not both" "$out"

# --- workflow statuses: planning, legacy input names ---------------------
fresh p
"$B" add "staged" >/dev/null
out=$("$B" update 1 --if-revision 1 --status planning --assignee analyst --new-actor 2>&1); code=$?
check "planning with a holder exit" 0 "$code"
has "planning prints its own name" "T1 planning" "$out"
out=$("$B" update 1 --if-revision 2 --status review --actor analyst 2>&1); code=$?
check "legacy review input exit" 0 "$code"
has "legacy review input prints reviewing" "T1 reviewing" "$out"
out=$("$B" update 1 --if-revision 3 --status in_progress --actor analyst 2>&1); code=$?
has "legacy in_progress input prints implementing" "T1 implementing" "$out"
"$B" add "planning needs a holder" >/dev/null
out=$("$B" update 2 --if-revision 1 --status planning 2>&1); code=$?
check "planning without an assignee exit" 1 "$code"
has "planning without an assignee text" "planning requires an assignee" "$out"

# --- revision guard and a forced take-over -------------------------------
fresh e
"$B" add "guarded" >/dev/null
out=$("$B" update 1 --if-revision 1 --status implementing --assignee analyst --new-actor)
has "update moves status" "implementing" "$out"
out=$("$B" update 1 --if-revision 1 --title "stale" 2>&1); code=$?
check "stale revision exit" 1 "$code"
has "stale revision names both numbers" "stale task revision 1" "$out"
out=$("$B" update 1 --if-revision 2 --title "stolen" 2>&1); code=$?
check "foreign holder exit" 1 "$code"
has "foreign holder names the holder" "held by analyst" "$out"
out=$("$B" update 1 --if-revision 2 --title "forced" --force 2>&1); code=$?
check "force without reason exit" 1 "$code"
has "force without reason text" "reason" "$out"
out=$("$B" update 1 --if-revision 2 --title "forced" --force --reason quota)
has "forced update bumps the revision" "revision 3" "$out"

# --- claim: lowest priority, then no work, then a held task ---------------
fresh f
"$B" add "low" --priority P2 >/dev/null
"$B" add "high" --priority P1 >/dev/null
out=$("$B" claim)
has "claim takes the highest priority" "high" "$out"
has "claim moves it to implementing" "implementing" "$out"
out=$("$B" claim)
has "second claim takes the next one" "low" "$out"
out=$("$B" claim); code=$?
check "no work exit" 3 "$code"
check "no work text" "no ready tasks" "$out"
out=$(AGENTBOARD_ACTOR=counter-analyst "$B" claim 1 2>&1); code=$?
check "claim of a held task exit" 1 "$code"
has "claim refusal names the holder" "held by manager" "$out"

# --- feed: filters, cursors, foreign boards ------------------------------
fresh g
"$B" add "feed task" >/dev/null
"$B" update 1 --if-revision 1 --assignee analyst --new-actor >/dev/null
out=$("$B" feed --kind created)
has "kind filter finds the creation" "created" "$out"
out=$("$B" feed --recipient analyst)
has "recipient filter finds the handoff" "-> analyst" "$out"
cursor=$(printf '%s\n' "$out" | rtk rg '^cursor ' | sed 's/^cursor //')
out=$("$B" feed --after "$cursor")
check "resumed feed has no events" "" "$(printf '%s\n' "$out" | rtk rg '^[0-9]+ ' || true)"
out=$("$B" feed --after "counter-analyst-board:1" 2>&1); code=$?
check "foreign cursor exit" 1 "$code"
has "foreign cursor text" "different board" "$out"
out=$("$B" feed --limit 1 --kind created --after "0:0" 2>&1); code=$?
check "cursor from ancounter-analyst instance exit" 1 "$code"

# --- claim rules and comment-only updates --------------------------------
fresh i
"$B" add "own todo" --assignee manager --new-actor >/dev/null
"$B" add "review row" --status reviewing >/dev/null
"$B" add "blocked row" --status blocked --assignee manager >/dev/null
out=$("$B" claim 1)
has "claiming your assigned todo starts the work" "implementing" "$out"
has "claiming your assigned todo bumps the revision" "revision 2" "$out"
out=$("$B" claim 1)
has "claiming a held implementing row is idempotent" "revision 2" "$out"
out=$("$B" claim); code=$?
check "id-less claim skips review and blocked rows" 3 "$code"
out=$("$B" claim 2)
has "an explicit claim takes a review row" "reviewing" "$out"
out=$("$B" claim 3 2>&1); code=$?
check "blocked is never claimable" 1 "$code"
has "blocked refusal names the status" "blocked cannot be claimed" "$out"
out=$("$B" update 3 --if-revision 1 --comment "a note without a field change")
has "comment-only update succeeds" "ok" "$out"
has "comment-only update leaves the revision" "revision 1" "$out"
has "comment-only update lands as a comment" "a note without a field change" "$("$B" feed --kind commented)"
out=$(AGENTBOARD_ACTOR=counter-analyst "$B" update 3 --if-revision 1 --comment "still notes")
has "a foreign holder can still comment" "ok" "$out"
out=$("$B" update 3 --if-revision 1 --comment hi --force --reason x 2>&1); code=$?
check "comment-only discarded force/reason exit" 1 "$code"
has "comment-only refusal names discarded options" "force, reason or new_actor" "$out"
out=$("$B" update 3 --if-revision 1 --comment hi --new-actor 2>&1); code=$?
check "comment-only discarded new-actor exit" 1 "$code"
has "comment-only new-actor refusal names option" "new_actor" "$out"
out=$("$B" update 3 --if-revision 1 2>&1); code=$?
check "no field and no comment exit" 1 "$code"
has "no field and no comment text" "task update has no field changes" "$out"
out=$("$B" feed --wait 1)
has "a no-cursor wait answers a page" "cursor " "$out"
check "a no-cursor wait returns no events" 0 "$(printf '%s\n' "$out" | grep -cE '^[0-9]+ ' || true)"
out=$(AGENTBOARD_ACTOR=reviewer "$B" update 3 --if-revision 1 --title "reviewer on a blocked row" 2>&1); code=$?
check "protected status still needs force" 1 "$code"
has "protected status refusal" "held by" "$out"

# --- brief, agents, reset ------------------------------------------------
fresh h
"$B" add "brief task" >/dev/null
out=$("$B" brief)
has "brief reports map usage" "map used " "$out"
check "brief map usage is second-to-last" "map used" "$(printf '%s\n' "$out" | tail -2 | head -1 | cut -d' ' -f1-2)"
brief_used=$(printf '%s\n' "$out" | sed -n 's/^map used [0-9]*\.[0-9]% (\([0-9]*\) of [0-9]* bytes)$/\1/p')
brief_size=$(printf '%s\n' "$out" | sed -n 's/^map used [0-9]*\.[0-9]% ([0-9]* of \([0-9]*\) bytes)$/\1/p')
check "brief used bytes positive" true "$(test "${brief_used:-0}" -gt 0 && echo true || echo false)"
check "brief size is default map" 1073741824 "$brief_size"
has "brief counts todo" "todo 1" "$out"
out=$("$B" agents)
has "agents lists the manager" "manager" "$out"
out=$("$B" reset 2>&1); code=$?
check "reset without yes exit" 1 "$code"
has "reset without yes text" "pass --yes" "$out"
out=$("$B" reset --yes)
has "reset succeeded" "new board instance" "$out"
out=$("$B" ls)
has "reset leaves an empty board" "total 0" "$out"

# --- derived epics and atomic close refusals -----------------------------
fresh epic
"$B" add "umbrella" --priority P2 >/dev/null
"$B" add "open child" --parent 1 --status implementing --assignee manager >/dev/null
"$B" add "done child" --parent 1 --status done >/dev/null
"$B" add "dropped child" --parent 1 --status canceled >/dev/null
"$B" add "ordinary active" --status reviewing --priority P0 >/dev/null
out=$(AGENTBOARD_ACTOR= "$B" epic 1); code=$?
check "epic needs no actor" 0 "$code"
check "epic has four lines" 4 "$(printf '%s\n' "$out" | wc -l | tr -d ' ')"
check "epic compact row" "$("$B" ls --all | rtk rg '^T1 ')" "$(printf '%s\n' "$out" | head -1)"
check "epic status counts" "todo 0  planning 0  implementing 1  blocked 0  reviewing 0  done 1  canceled 1" "$(printf '%s\n' "$out" | sed -n '2p')"
check "epic progress" "done 1/3" "$(printf '%s\n' "$out" | sed -n '3p')"
has "epic total and snapshot cursor" "total 3 cursor " "$out"
out=$("$B" epic 2 2>&1); code=$?
check "leaf epic exit" 1 "$code"
check "leaf epic text" "agentboard: task T2 is not an epic; an epic is a task with children" "$out"
out=$("$B" epic 999 2>&1); code=$?
check "missing epic exit" 1 "$code"
check "missing epic text" "agentboard: task T999 does not exist" "$out"
for status in done canceled; do
    out=$("$B" update 1 --if-revision 1 --status "$status" 2>&1); code=$?
    check "epic $status refusal exit" 1 "$code"
    check "epic $status refusal text" "agentboard: epic T1 has 1 open children; close or drop them first" "$out"
done
out=$("$B" brief)
check "brief epic first" T1 "$(printf '%s\n' "$out" | head -1 | cut -d' ' -f1)"
has "brief epic progress" "done 1/3" "$(printf '%s\n' "$out" | head -1)"
check "brief ordinary active second" T5 "$(printf '%s\n' "$out" | sed -n '2p' | cut -d' ' -f1)"
lacks "brief hides child rows" "T2 " "$out"
check "brief counts last" "todo 1  planning 0  implementing 1  blocked 0  reviewing 1  done 1  canceled 1" "$(printf '%s\n' "$out" | tail -1)"
brief_before=$(printf '%s\n' "$out" | sed -n 's/^map used [0-9]*\.[0-9]% (\([0-9]*\) of [0-9]* bytes)$/\1/p')
large_description=$(python3 -c 'print("x" * 30000)')
for i in $(seq 1 20); do "$B" add "large $i" --description "$large_description" >/dev/null; done
out=$("$B" brief)
brief_after=$(printf '%s\n' "$out" | sed -n 's/^map used [0-9]*\.[0-9]% (\([0-9]*\) of [0-9]* bytes)$/\1/p')
check "brief map usage grows after large writes" true "$(test "${brief_after:-0}" -gt "${brief_before:-0}" && echo true || echo false)"
"$B" update 2 --if-revision 1 --status canceled >/dev/null
out=$("$B" update 1 --if-revision 1 --status done); code=$?
check "all terminal epic closes" 0 "$code"
has "closed epic record" "T1 done" "$out"
out=$("$B" brief)
lacks "brief hides fully closed terminal epic" "T1 done" "$out"
out=$("$B" brief --all)
has "brief all shows fully closed terminal epic" "T1 done" "$out"

# --- terminal parents refuse new attachments, manager reopens and retries ---
for status in done canceled; do
    fresh "parent-$status"
    "$B" --db "$AGENTBOARD_DB" add parent --status "$status" >/dev/null
    "$B" --db "$AGENTBOARD_DB" add move >/dev/null
    before=$("$B" --db "$AGENTBOARD_DB" ls --all)
    for verb in add update; do
        if [ "$verb" = add ]; then
            out=$("$B" --db "$AGENTBOARD_DB" add new --parent 1 2>"$S/refusal"); code=$?
        else
            out=$("$B" --db "$AGENTBOARD_DB" update 2 --if-revision 1 --parent 1 2>"$S/refusal"); code=$?
        fi
        check "$status $verb exit" 1 "$code"
        check "$status $verb stdout" "" "$out"
        check "$status $verb exact refusal" "agentboard: parent T1 is $status; reopen it before adding children" "$(cat "$S/refusal")"
        check "$status $verb unchanged" "$before" "$("$B" --db "$AGENTBOARD_DB" ls --all)"
        has "$status parent revision unchanged" "revision 1" "$("$B" --db "$AGENTBOARD_DB" get 1)"
        has "$status child revision unchanged" "revision 1" "$("$B" --db "$AGENTBOARD_DB" get 2)"
    done
    "$B" --db "$AGENTBOARD_DB" update 1 --if-revision 1 --status todo >/dev/null
    out=$("$B" --db "$AGENTBOARD_DB" add new --parent 1); code=$?
    check "$status reopened add exit" 0 "$code"
    has "$status reopened add parent" "parent T1" "$out"
    out=$("$B" --db "$AGENTBOARD_DB" update 2 --if-revision 1 --parent 1); code=$?
    check "$status reopened reparent exit" 0 "$code"
    has "$status reopened reparent parent" "parent T1" "$out"
done

# --- a closed task refuses an owner change; reopening and assigning is one write ---
for status in done canceled; do
    fresh "closed-$status"
    "$B" add held --status "$status" --assignee analyst --new-actor >/dev/null
    want="agentboard: $status task cannot change assignee; reopen it with an open status in the same update"
    before=$("$B" ls --all; "$B" get 1; "$B" feed --after 0)
    for args in "--assignee coder --new-actor" "--clear-assignee" "--assignee coder --new-actor --force --reason quota"; do
        # shellcheck disable=SC2086
        out=$("$B" update 1 --if-revision 1 $args 2>"$S/refusal"); code=$?
        check "$status owner change ($args) exit" 1 "$code"
        check "$status owner change ($args) stdout" "" "$out"
        check "$status owner change ($args) refusal" "$want" "$(cat "$S/refusal")"
        check "$status owner change ($args) unchanged" "$before" "$("$B" ls --all; "$B" get 1; "$B" feed --after 0)"
    done
    out=$("$B" update 1 --if-revision 1 --title renamed); code=$?
    check "$status closed edit exit" 0 "$code"
    out=$("$B" update 1 --if-revision 2 --status todo --assignee coder --new-actor); code=$?
    check "$status reopen and assign exit" 0 "$code"
    has "$status reopen and assign record" "T1 todo" "$out"
    out=$("$B" claim 1 --actor coder); code=$?
    check "$status claim after reopen exit" 0 "$code"
    has "$status claim after reopen status" "T1 implementing" "$out"
done
fresh closing
"$B" add working --status implementing --assignee analyst --new-actor >/dev/null
out=$(AGENTBOARD_ACTOR=analyst "$B" update 1 --if-revision 1 --status done --assignee coder --new-actor 2>&1); code=$?
check "close and hand over exit" 1 "$code"
has "close and hand over text" "done task cannot change assignee" "$out"

# --- a closed child reopens only after its closed parent, top-down ---------
for status in done canceled; do
    fresh "reopen-$status"
    "$B" add parent >/dev/null
    "$B" add child --parent 1 --status done >/dev/null
    "$B" update 1 --if-revision 1 --status "$status" >/dev/null
    before=$("$B" ls --all; "$B" get 1; "$B" get 2; "$B" feed --after 0)
    # Assign-only trips the owner rule first; reopen-and-assign trips the parent rule.
    out=$("$B" update 2 --if-revision 1 --assignee coder --new-actor 2>"$S/refusal"); code=$?
    check "$status closed pair assign-only exit" 1 "$code"
    check "$status closed pair assign-only refusal" "agentboard: done task cannot change assignee; reopen it with an open status in the same update" "$(cat "$S/refusal")"
    for flags in "" "--force --reason override"; do
        # shellcheck disable=SC2086
        out=$("$B" update 2 --if-revision 1 --status todo --assignee coder --new-actor --comment "must not land" $flags 2>"$S/refusal"); code=$?
        check "$status reopen under closed parent exit" 1 "$code"
        check "$status reopen under closed parent stdout" "" "$out"
        check "$status reopen under closed parent refusal" "agentboard: parent T1 is $status; reopen it before reopening T2" "$(cat "$S/refusal")"
        check "$status reopen under closed parent unchanged" "$before" "$("$B" ls --all; "$B" get 1; "$B" get 2; "$B" feed --after 0)"
    done
    out=$("$B" update 2 --if-revision 1 --status canceled); code=$?
    check "$status done to canceled under closed parent exit" 0 "$code"
    "$B" update 1 --if-revision 2 --status todo >/dev/null
    out=$("$B" update 2 --if-revision 2 --status todo --assignee coder --new-actor); code=$?
    check "$status parent first then child exit" 0 "$code"
    out=$("$B" claim 2 --actor coder); code=$?
    check "$status claim reopened child exit" 0 "$code"
    has "$status claim reopened child status" "T2 implementing" "$out"
done

# --- wait: a typed verdict about the rows you name -------------------------
fresh wait
"$B" add "already done" --status done >/dev/null
"$B" add "moves during the wait" >/dev/null
out=$("$B" wait 1); code=$?
check "wait on a wanted row exit" 0 "$code"
has "wait answers matched" "matched: 1 of 1 watched in done,canceled" "$out"
has "wait prints the watched row" "T1 done" "$out"
has "wait labels an earlier event as last" "  last: 1 " "$out"
has "wait prints a cursor" "cursor " "$out"
check "wait ends with the attention line" "[ATTENTION] wait task is done, please check result" "$(printf '%s\n' "$out" | tail -1)"
check "wait orders the wanted statuses by the board" "matched: 1 of 1 watched in reviewing,done" "$("$B" wait 1 --status done,reviewing | head -1)"
check "wait is a read and appends nothing" 2 "$("$B" feed --after 0 | grep -c ' created  T')"
(
    sleep 0.5
    "$B" update 2 --if-revision 1 --status done >/dev/null
) &
writer=$!
out=$("$B" wait 2 --timeout 5); code=$?
wait "$writer"
check "wait on a row ancounter-analyst process moves exit" 0 "$code"
has "wait sees the move" "matched: 1 of 1 watched in done,canceled" "$out"
has "wait shows the moved row's new status" "T2 done" "$out"
has "wait prints the event that moved it" "updated  T2" "$out"
lacks "wait does not claim causality for a moved row" "last:" "$out"

fresh wait-timeout
"$B" add "stays open" >/dev/null
"$B" add "already done" --status done >/dev/null
out=$("$B" wait 1 --timeout 1); code=$?
check "wait timeout exit" 3 "$code"
has "wait timeout text" "timeout: 0 of 1 watched in done,canceled after " "$out"
has "wait timeout still lists the row" "T1 todo" "$out"
has "wait timeout still prints a cursor" "cursor " "$out"
check "wait timeout ends with the timeout notice" "[ATTENTION] wait timed out, nothing matched; re-arm or check the board" "$(printf '%s\n' "$out" | tail -1)"
lacks "wait timeout has no matched notice" "[ATTENTION] wait task is done, please check result" "$out"
lacks "wait timeout has no last line" "last:" "$out"
has "wait timeout counts wanted rows" "timeout: 1 of 2 watched in done,canceled" "$("$B" wait 1 2 --timeout 1 | head -1)"

fresh wait-refusals
"$B" add "only row" >/dev/null
out=$("$B" wait 1 --status queued 2>&1); code=$?
check "wait unknown status exit" 1 "$code"
check "wait unknown status text" 'agentboard: unknown task status: "queued"' "$out"
out=$("$B" wait 999 2>&1); code=$?
check "wait missing task exit" 1 "$code"
check "wait missing task text" "agentboard: task T999 does not exist" "$out"
lacks "wait refusal prints no attention line" "[ATTENTION]" "$out"
out=$("$B" wait 1 --epic 2>&1); code=$?
check "wait epic on a leaf exit" 1 "$code"
check "wait epic on a leaf text" "agentboard: task T1 is not an epic; an epic is a task with children" "$out"
out=$("$B" wait 1 --status "" 2>&1); code=$?
check "wait empty status exit" 1 "$code"
has "wait empty status text" "wait: --status needs at least one of todo, planning, implementing, blocked, reviewing, done, canceled" "$out"
out=$("$B" wait 2>&1); code=$?
check "wait without ids exit" 2 "$code"

fresh wait-cap
"$B" add "want todo" >/dev/null
out=$("$B" wait 1 --status todo --timeout 1800); code=$?
check "wait accepts the 1800 second cap" 0 "$code"
has "wait at the cap matches an existing row" "matched: 1 of 1 watched in todo" "$out"
for value in 1801 0; do
    out=$("$B" wait 1 --status todo --timeout "$value" 2>&1); code=$?
    check "wait --timeout $value exit" 2 "$code"
    has "wait --timeout $value range" "1..=1800" "$out"
done
out=$("$B" feed --wait 1801 2>&1); code=$?
check "feed --wait 1801 exit" 2 "$code"
has "feed --wait 1801 range" "1..=1800" "$out"

fresh wait-epic
"$B" add "umbrella" >/dev/null
"$B" add "child one" --parent 1 --status implementing --assignee manager >/dev/null
"$B" add "child two" --parent 1 --status implementing --assignee manager >/dev/null
(
    sleep 0.5
    "$B" update 2 --if-revision 1 --status done >/dev/null
    sleep 0.5
    "$B" update 3 --if-revision 1 --status done >/dev/null
) &
writer=$!
out=$("$B" wait 1 --epic --timeout 5); code=$?
wait "$writer"
check "epic wait exit" 0 "$code"
has "epic wait watches the children" "matched: 2 of 2 watched in done,canceled" "$out"
has "epic wait shows the first child's move" "updated  T2" "$out"
has "epic wait needed the last child" "updated  T3" "$out"
lacks "epic wait hides the umbrella row itself" "T1 todo" "$out"

# --- wait --assignee: a handoff wakes the waiter with status unchanged ------
handoff_row() {
    fresh "$1"
    "$B" add "handoff row" --status implementing --assignee analyst --new-actor >/dev/null
}
handoff_later() {
    (
        sleep 0.5
        AGENTBOARD_ACTOR=analyst "$B" update 1 --if-revision 1 --assignee coder --new-actor >/dev/null
    ) &
    writer=$!
}
handoff_row wait-assignee
handoff_later
out=$("$B" wait 1 --status reviewing,done,blocked --assignee --timeout 5); code=$?
wait "$writer"
check "wait assignee on a handoff exit" 0 "$code"
check "wait assignee first line names the handoff" "matched: 0 of 1 watched in blocked,reviewing,done; handoff T1 to coder" "$(printf '%s\n' "$out" | head -1)"
has "wait assignee leaves status alone" "T1 implementing" "$out"
check "wait assignee handoff ends with the matched notice" "[ATTENTION] wait task is done, please check result" "$(printf '%s\n' "$out" | tail -1)"
has "wait assignee prints the update event" "updated  T1" "$out"

# A handoff that lands between two waits is seen when the next wait carries the
# cursor of the first; without it the new wait starts from "now" and times out.
handoff_row wait-assignee-after
cur=$("$B" wait 1 --status reviewing,done,blocked --assignee --timeout 1 | rg '^cursor ' | head -1)
cur=${cur#cursor }
AGENTBOARD_ACTOR=analyst "$B" update 1 --if-revision 1 --assignee coder --new-actor >/dev/null
out=$("$B" wait 1 --status reviewing,done,blocked --assignee --timeout 1); code=$?
check "wait assignee without --after misses an earlier handoff" 3 "$code"
out=$("$B" wait 1 --status reviewing,done,blocked --assignee --after "$cur" --timeout 1); code=$?
check "wait assignee --after sees an earlier handoff exit" 0 "$code"
has "wait assignee --after names the handoff" "handoff T1 to coder" "$out"

handoff_row wait-assignee-off
handoff_later
out=$("$B" wait 1 --status reviewing,done,blocked --timeout 1); code=$?
wait "$writer"
check "wait without assignee ignores a handoff exit" 3 "$code"
has "wait without assignee times out on status" "timeout: 0 of 1 watched in blocked,reviewing,done" "$out"

handoff_row wait-assignee-counter-analyst
handoff_later
out=$("$B" wait 1 --status reviewing,done,blocked --assignee reviewer --timeout 1); code=$?
wait "$writer"
check "wait assignee for ancounter-analyst seat exit" 3 "$code"
has "wait assignee for ancounter-analyst seat times out" "timeout: 0 of 1 watched" "$out"

handoff_row wait-assignee-named
handoff_later
out=$("$B" wait 1 --status reviewing,done,blocked --assignee coder --timeout 5); code=$?
wait "$writer"
check "wait assignee naming the new owner exit" 0 "$code"
has "wait assignee naming the new owner text" "; handoff T1 to coder" "$out"

handoff_row wait-assignee-flags
out=$("$B" wait 1 --assignee --epic 2>&1); code=$?
check "wait assignee leaves --epic a flag exit" 1 "$code"
check "wait assignee leaves --epic a flag text" "agentboard: task T1 is not an epic; an epic is a task with children" "$out"
out=$("$B" wait 1 --assignee= 2>&1); code=$?
check "wait assignee empty name exit" 1 "$code"
has "wait assignee empty name text" "actor" "$out"

# --- release: one verb returns a dead holder's row to todo -----------------
fresh release
"$B" add "held by a dead seat" >/dev/null
"$B" update 1 --if-revision 1 --status implementing --assignee coder --new-actor >/dev/null
out=$("$B" update 1 --if-revision 2 --release --force --reason "the coder seat hit its quota" \
      --comment "back in the pool for ancounter-analyst seat"); code=$?
check "forced release exit" 0 "$code"
check "forced release starts with ok" "ok" "$(printf '%s\n' "$out" | head -1)"
check "forced release prints the todo record" \
    "T1 todo         prio P2 -          held by a dead seat" "$(printf '%s\n' "$out" | sed -n '2p')"
has "forced release bumps the revision" "revision 3" "$out"
has "forced release prints a cursor" "cursor " "$out"
has "forced release shows the comment in the feed" "back in the pool for ancounter-analyst seat" "$("$B" feed --task 1 --kind updated)"
check "forced release leaves no assignee on the row" "T1 todo         prio P2 -          held by a dead seat" "$("$B" ls | rtk rg '^T1 ')"

"$B" add "holder releases itself" >/dev/null
"$B" update 2 --if-revision 1 --status implementing --assignee coder >/dev/null
out=$(AGENTBOARD_ACTOR=coder "$B" update 2 --if-revision 2 --release); code=$?
check "holder release exit" 0 "$code"
has "holder release returns the row" "T2 todo" "$out"
has "holder release bumps the revision" "revision 3" "$out"

out=$("$B" update 2 --if-revision 3 --release 2>&1); code=$?
check "holder-less release exit" 1 "$code"
check "holder-less release text" "agentboard: task T2 has no holder to release" "$out"

"$B" add "finished" --status done >/dev/null
out=$("$B" update 3 --if-revision 1 --release 2>&1); code=$?
check "done row release exit" 1 "$code"
check "done row release text" "agentboard: task T3 is done; nothing to release" "$out"

"$B" add "still held" >/dev/null
"$B" update 4 --if-revision 1 --status implementing --assignee coder >/dev/null
out=$("$B" update 4 --if-revision 2 --release --status todo 2>&1); code=$?
check "--release with --status exit" 1 "$code"
has "--release with --status text" "choose release or a field change, not both" "$out"
out=$("$B" update 4 --if-revision 2 --release --assignee reviewer 2>&1); code=$?
check "--release with --assignee exit" 1 "$code"
out=$("$B" update 4 --if-revision 2 --release --priority P1 2>&1); code=$?
check "--release with --priority exit" 1 "$code"
check "--release with --priority text" \
    "agentboard: choose release or a field change, not both" "$out"
check "--release with --priority changes nothing" \
    "T4 implementing prio P2 coder      still held" "$("$B" ls | rtk rg '^T4 ')"
out=$("$B" update 4 --if-revision 2 --release --title stolen 2>&1); code=$?
check "--release with --title exit" 1 "$code"
check "--release with --title text" "agentboard: choose release or a field change, not both" "$out"
check "--release with --title changes nothing" \
    "T4 implementing prio P2 coder      still held" "$("$B" ls | rtk rg '^T4 ')"
out=$(AGENTBOARD_ACTOR=counter-analyst "$B" update 4 --if-revision 2 --title "stolen" 2>&1); code=$?
check "foreign write on a live holder exit" 1 "$code"
has "held refusal names both recoverable paths" \
    "held by coder; force with a reason takes it, or release with force and a reason returns it to todo" "$out"
out=$("$B" update 4 --if-revision 2 --release --force 2>&1); code=$?
check "forced release without a reason exit" 1 "$code"
has "forced release without a reason text" "forced update requires a reason" "$out"
out=$("$B" update 4 --if-revision 2 --release --force --reason "the reviewer seat owns this now"); code=$?
check "forced release with a reason and no comment exit" 0 "$code"
has "forced release shows the reason in the feed" \
    "| the reviewer seat owns this now" "$("$B" feed --task 4 --kind updated)"

fresh project-registry
out=$("$B" project add --name "agentboard" --path "$PWD"); code=$?
check "project add exit" 0 "$code"
[[ "$out" =~ ^[0-9]+$ ]] && ok || bad "project add returns numeric id: '$out'"
check "project add id" 1 "$out"
out=$(env -u AGENTBOARD_PROJECT "$B" --db "$AGENTBOARD_DB" add "cwd project row"); code=$?
check "task add from registered cwd exits" 0 "$code"
has "task add from registered cwd uses project" "project 1" "$out"
out=$("$B" project ls); code=$?
check "project ls exit" 0 "$code"
check "built-in standalone project is first" $'0\tstandalone\t' "$(printf '%s\n' "$out" | head -n1)"
has "project ls shows project name" "agentboard" "$out"
has "project ls shows project path" "$PWD" "$out"
out=$("$B" project update 1 --path "$PWD/updated"); code=$?
check "project update exit" 0 "$code"
has "project update returns updated path" "$PWD/updated" "$out"
has "project ls sees updated path" "$PWD/updated" "$("$B" project ls)"

out=$($B add "project one" --project 1); code=$?
check "task add project id" 0 "$code"
has "task record names project id" "project 1" "$out"
out=$($B add "standalone task" --project 0); code=$?
check "task add standalone project exit" 0 "$code"
has "task record names standalone project id" "project 0" "$out"
out=$($B add "unknown project" --project 999 2>&1); code=$?
check "unknown project add exit" 1 "$code"
has "unknown project refusal names id" "unknown project 999" "$out"
out=$($B ls --project 1); code=$?
check "project list filter exit" 0 "$code"
has "project list returns linked task" "project one" "$out"
mkdir -p "$S/unregistered"
out=$(cd "$S/unregistered" && env -u AGENTBOARD_PROJECT "$B" --db "$AGENTBOARD_DB" add "no project" 2>&1); code=$?
check "task add without project exits 1" 1 "$code"
has "task add without project names standalone choice" "project 0" "$out"
out=$(env -u AGENTBOARD_PROJECT "$B" --db "$AGENTBOARD_DB" update 1 --if-revision 1 --clear-project 2>&1); code=$?
check "clear project exits 1" 1 "$code"
has "clear project refusal names standalone choice" "project 0" "$out"

fresh delete-project
out=$("$B" project delete 0 2>&1); code=$?
check "built-in project delete exit" 1 "$code"
check "delete project creates first id" 1 "$("$B" project add --name A --path /a)"
"$B" add open --project 1 >/dev/null
"$B" add closed --project 1 --status done >/dev/null
out=$("$B" project delete 1 2>&1); code=$?
check "delete referenced project exit" 1 "$code"
has "delete referenced project count" "project 1 still has tasks (count 2); move them first" "$out"
has "refused project remains" $'1\tA\t/a' "$("$B" project ls)"
"$B" update 1 --if-revision 1 --project 0 >/dev/null
"$B" update 2 --if-revision 1 --project 0 >/dev/null
out=$("$B" project delete 1); code=$?
check "delete unused project exit" 0 "$code"
check "delete project success text" "deleted project 1" "$out"
check "deleted project absent from registry" "0" "$("$B" project ls | cut -f1)"
out=$("$B" project delete 1 2>&1); code=$?
check "repeat project delete exit" 1 "$code"
has "repeat project delete missing" "project 1 does not exist" "$out"
check "project ids never reused" 2 "$("$B" project add --name B --path /b)"
out=$("$B" add stale --project 1 2>&1); code=$?
check "deleted project cannot be assigned" 1 "$code"
has "deleted project refusal" "unknown project 1" "$out"
out=$("$B" project delete 2); code=$?
check "unused project deletion exit" 0 "$code"
check "unused project deletion text" "deleted project 2" "$out"
out=$("$B" project delete 2x 2>&1); code=$?
check "invalid project id usage" 2 "$code"
out=$("$B" project delete 2>&1); code=$?
check "missing project id usage" 2 "$code"

fresh delete-agent
"$B" add one --assignee reviewer --new-actor >/dev/null
"$B" add two --assignee reviewer --status reviewing >/dev/null
"$B" add closed --assignee reviewer --status done >/dev/null
out=$("$B" agents delete reviewer 2>&1); code=$?
check "open holder deletion exit" 1 "$code"
has "open holder deletion count" 'agent "reviewer" still holds open tasks (count 2); release or reassign them first' "$out"
has "refused agent remains" "reviewer" "$("$B" agents)"
"$B" update 1 --if-revision 1 --clear-assignee >/dev/null
"$B" update 2 --if-revision 1 --clear-assignee --force --reason cleanup >/dev/null
out=$("$B" agents delete reviewer); code=$?
check "agent deletion exit" 0 "$code"
check "agent deletion text" "deleted agent reviewer" "$out"
lacks "deleted agent leaves roster" "reviewer" "$("$B" agents)"
has "closed row retains deleted name" "reviewer" "$("$B" get 3)"
has "assignee index retains closed row" "closed" "$("$B" ls --assignee reviewer --all)"
has "recipient history retains deleted name" "reviewer" "$("$B" feed --recipient reviewer --after 0)"
out=$("$B" update 3 --if-revision 1 --title edited); code=$?
check "closed row edit after agent delete" 0 "$code"
out=$("$B" update 3 --if-revision 2 --status todo 2>&1); code=$?
check "reopen deleted holder exit" 1 "$code"
has "reopen deleted holder refusal" 'unknown assignee "reviewer"' "$out"
out=$("$B" update 3 --if-revision 2 --status todo --new-actor); code=$?
check "reopen with new actor exit" 0 "$code"
has "new actor restored" "reviewer" "$("$B" agents)"
out=$("$B" agents delete ghost 2>&1); code=$?
check "unknown agent delete exit" 1 "$code"
has "unknown agent delete text" 'agent "ghost" does not exist' "$out"
out=$("$B" agents delete 2>&1); code=$?
check "missing agent name usage" 2 "$code"
has "bare agents still lists" "reviewer" "$("$B" agents)"


fresh project-brief
out=$("$B" project add --name A --path "$PWD"); code=$?
check "brief project A registered" 0 "$code"
out=$("$B" project add --name B --path "$S/project-b"); code=$?
check "brief project B registered" 0 "$code"
out=$("$B" add "A open row" --project 1 --status planning --assignee manager); code=$?
check "brief project A row created" 0 "$code"
out=$("$B" add "B open row" --project 2 --status blocked --assignee manager); code=$?
check "brief project B row created" 0 "$code"
out=$(AGENTBOARD_PROJECT=2 "$B" brief --project 1); code=$?
check "explicit brief project wins over environment" 0 "$code"
has "explicit brief includes project A" "A open row" "$out"
lacks "explicit brief excludes project B" "B open row" "$out"
out=$(AGENTBOARD_PROJECT=1 "$B" brief); code=$?
check "brief defaults to environment project" 0 "$code"
has "environment brief includes project A" "A open row" "$out"
lacks "environment brief excludes project B" "B open row" "$out"
out=$(AGENTBOARD_PROJECT=2 "$B" ls); code=$?
check "task list defaults to environment project" 0 "$code"
has "environment list includes project B" "B open row" "$out"
lacks "environment list excludes project A" "A open row" "$out"
out=$(env -u AGENTBOARD_PROJECT "$B" brief); code=$?
check "brief defaults to matching cwd project" 0 "$code"
has "cwd brief includes project A" "A open row" "$out"
lacks "cwd brief excludes project B" "B open row" "$out"
out=$(cd "$S" && env -u AGENTBOARD_PROJECT "$B" --db "$AGENTBOARD_DB" brief); code=$?
check "brief without project resolution uses whole board" 0 "$code"
has "whole-board brief includes project A" "A open row" "$out"
has "whole-board brief includes project B" "B open row" "$out"

# --- D1: descriptions and goals stay out of event payloads ----------------
fresh d1
"$B" add "D1 size event task" >/dev/null
description_a="D1_A_$(printf 'a%.0s' {1..4090})"
description_b="D1_B_$(printf 'b%.0s' {1..4090})"
size_before=$(stat -c %s "$AGENTBOARD_DB/data.mdb")
revision=1
for i in {1..200}; do
  if (( i % 2 )); then value=$description_a; else value=$description_b; fi
  "$B" update 1 --if-revision "$revision" --description "$value" >/dev/null || bad "D1 update $i failed"
  revision=$((revision + 1))
done
size_after=$(stat -c %s "$AGENTBOARD_DB/data.mdb")
growth=$((size_after - size_before))
if (( growth < 1048576 )); then ok; else bad "D1 event payload growth: $growth bytes"; fi
out=$("$B" feed --task 1 --after 0 --limit 500 --full)
lacks "D1 feed omits description A" D1_A_ "$out"
lacks "D1 feed omits description B" D1_B_ "$out"
check "D1 feed includes created plus 200 updates" 201 "$(printf '%s\n' "$out" | rtk rg -c 'T1')"

# --- grow (D3, finding 11) -----------------------------------------------
fresh grow
AGENTBOARD_MAP_SIZE_MB=1 "$B" add seed >/dev/null
big=$(python3 -c 'print("x" * 32768)')
full=0
for i in {1..32}; do
  out=$("$B" add "map filler $i" --description "$big" --goal "$big" 2>&1); code=$?
  if (( code != 0 )); then full=1; break; fi
done
check "small map refuses a write" 1 "$full"
has "map-full advice names grow" "agentboard grow" "$out"
has "map-full advice keeps creation variable" "AGENTBOARD_MAP_SIZE_MB" "$out"
cursor=$("$B" feed | rtk rg '^cursor ' | sed 's/^cursor //')
out=$("$B" grow --map-size-mb 1 2>&1); code=$?
check "equal grow refuses" 1 "$code"
has "equal grow explains size refusal" "not larger" "$out"
out=$("$B" grow --map-size-mb 0 2>&1); code=$?
check "zero grow refuses" 1 "$code"
out=$("$B" --db "$S/no-board" grow --map-size-mb 8 2>&1); code=$?
check "missing board grow refuses" 1 "$code"
has "missing board grow names path" "no board at" "$out"
[ ! -e "$S/no-board/data.mdb" ] && ok || bad "missing-board grow created an LMDB board"
out=$("$B" grow --map-size-mb 8)
has "grow enlarges the map" "from 1 MiB to 8 MiB" "$out"
"$B" add "map filler after grow" --description "$big" --goal "$big" >/dev/null || bad "write after grow failed"
out=$("$B" feed --after "$cursor")
code=$?
check "pre-grow cursor still belongs to the board" 0 "$code"
check "pre-grow cursor sees post-grow event" 1 "$(printf '%s\n' "$out" | rtk rg -c '^[0-9]+ ')"
has "stored row opens with variable unset" "seed" "$("$B" get 1)"
out=$(AGENTBOARD_MAP_SIZE_MB=1 "$B" ls 2>&1); code=$?
check "disagreeing explicit size refuses" 1 "$code"
has "explicit size mismatch remains clear" "mismatch" "$out"
out=$(AGENTBOARD_MAP_SIZE_MB=8 "$B" ls 2>&1); code=$?
check "matching explicit size opens" 0 "$code"

# P0-P3 priority levels, ordering, refusals, and P3 parked claim behavior
prio_db=$(mktemp -d)
export AGENTBOARD_DB="$prio_db"
export AGENTBOARD_ACTOR=manager
for bad in P4 urgent 5 -3; do
  out=$("$B" add "bad prio" --priority "$bad" 2>&1); code=$?
  check "invalid priority $bad exit" 1 "$code"
  has "invalid priority $bad names P0..P3" "P0, P1, P2, P3" "$out"
done
"$B" add "parked task" --priority P3 >/dev/null
out=$(AGENTBOARD_ACTOR=coder "$B" claim 2>&1); code=$?
check "id-less claim skips P3 parked" 3 "$code"
out=$(AGENTBOARD_ACTOR=coder "$B" claim 1 2>&1); code=$?
check "explicit claim takes P3 parked" 0 "$code"
"$B" add "p2 task" --priority P2 >/dev/null
"$B" add "p0 task" --priority P0 >/dev/null
"$B" add "p1 task" --priority P1 >/dev/null
ls_out=$("$B" ls --status todo)
check "P0..P3 order first" "T3" "$(printf '%s\n' "$ls_out" | sed -n '1p' | awk '{print $1}')"
check "P0..P3 order second" "T4" "$(printf '%s\n' "$ls_out" | sed -n '2p' | awk '{print $1}')"
check "P0..P3 order third" "T2" "$(printf '%s\n' "$ls_out" | sed -n '3p' | awk '{print $1}')"
for bad in -1 4; do
  out=$("$B" add "bad prio $bad" --priority "$bad" 2>&1); code=$?
  check "out-of-range priority $bad exit" 1 "$code"
  has "out-of-range priority $bad names 0..3" "0..3" "$out"
done
out=$("$B" add "numeric zero" --priority 0 2>&1); code=$?
check "numeric priority 0 exit" 0 "$code"
has "numeric priority 0 renders P0" "prio P0" "$out"
out=$("$B" add "numeric three" --priority 3 2>&1); code=$?
check "numeric priority 3 exit" 0 "$code"
has "numeric priority 3 renders P3" "prio P3" "$out"
out=$("$B" update 5 --if-revision 1 --priority 3 2>&1); code=$?
check "update priority 3 exit" 0 "$code"
has "update priority 3 renders P3" "prio P3" "$out"
for bad in -1 4; do
  rev=$("$B" get 5 --fields revision | sed -n 's/^revision //p')
  out=$("$B" update 5 --if-revision "$rev" --priority "$bad" 2>&1); code=$?
  check "update out-of-range priority $bad exit" 1 "$code"
  has "update out-of-range priority $bad names 0..3" "0..3" "$out"
done
rm -rf "$prio_db"


canon_db=$(mktemp -d)
for canonical_actor in manager coder reviewer analyst counter-analyst researcher designer; do
  out=$(AGENTBOARD_DB="$canon_db" "$B" --actor "$canonical_actor" add "canonical $canonical_actor" 2>&1); code=$?
  check "canonical actor $canonical_actor exit" "0" "$code"
done
out=$(AGENTBOARD_DB="$canon_db" "$B" --actor analyst-7 add "bad actor" 2>&1); code=$?
check "non-canonical --actor exit" "1" "$code"
has "non-canonical --actor diagnostic" 'unknown actor "analyst-7"; allowed: manager, coder, reviewer, analyst, counter-analyst, researcher, designer' "$out"
out=$(AGENTBOARD_DB="$canon_db" AGENTBOARD_ACTOR=analyst-7 "$B" add "bad env actor" 2>&1); code=$?
check "non-canonical env actor exit" "1" "$code"
has "non-canonical env actor diagnostic" 'unknown actor "analyst-7"; allowed: manager, coder, reviewer, analyst, counter-analyst, researcher, designer' "$out"
out=$(AGENTBOARD_DB="$canon_db" "$B" --actor manager add "bad assignee" --assignee analyst-7 --new-actor 2>&1); code=$?
check "non-canonical --assignee exit" "1" "$code"
has "non-canonical --assignee diagnostic" 'unknown actor "analyst-7"; allowed: manager, coder, reviewer, analyst, counter-analyst, researcher, designer' "$out"
out=$(AGENTBOARD_DB="$canon_db" "$B" ls 2>&1); code=$?
check "read-only ls without actor exit" "0" "$code"
rm -rf "$canon_db"

# --- extended ls query filters, all-projects, sort, and refusals ----------
fresh ls-query
"$B" project add --name alpha-proj --path "$PWD" >/dev/null
"$B" project add --name beta-proj --path "$S/beta-proj" >/dev/null
"$B" add "- dash alpha" --description "csv input" --goal "zero overflow" --priority P2 --project 1 >/dev/null
"$B" add "beta blocked" --description "filter bar" --goal "fast" --status blocked --assignee coder --new-actor --priority P0 --project 2 >/dev/null
"$B" add "gamma done" --description "alpha archive" --status done --priority P1 --project 0 >/dev/null
for i in 4 5 6 7 8 9 10; do
  "$B" add "filler item" --priority P3 --assignee analyst --new-actor --project 0 >/dev/null
done
# Bump T1 updated_at_ms after T2..T10.
"$B" update 1 --if-revision 1 --title "- dash alpha v2" >/dev/null

out=$("$B" ls --all-projects -q "- dash" --all)
has "ls -q hyphen-leading query finds T1" "T1 " "$out"
check "ls -q hyphen-leading total" 1 "$(printf '%s\n' "$out" | sed -n 's/^total \([0-9]*\).*/\1/p')"

out=$("$B" ls --all-projects -q "1" --all)
has "ls exact ID query matches T1" "T1 " "$out"
lacks "ls exact ID query skips T10" "T10 " "$out"

out=$("$B" ls --all-projects --id "T3,999" --id 1)
has "ls --id CSV/repeatable includes terminal T3" "T3 done" "$out"
has "ls --id CSV/repeatable includes T1" "T1 " "$out"
check "ls --id skips missing ID non-corrupt" 2 "$(printf '%s\n' "$out" | sed -n 's/^total \([0-9]*\).*/\1/p')"

out=$("$B" ls --all-projects --status blocked,review,done)
has "ls --status CSV includes blocked" "T2 blocked" "$out"
has "ls --status CSV includes done" "T3 done" "$out"
lacks "ls --status CSV excludes todo" "T1 todo" "$out"

out=$("$B" ls --all-projects --priority P0,1 --priority P1 --all)
has "ls --priority CSV/repeatable includes P0" "T2 " "$out"
has "ls --priority CSV/repeatable includes P1" "T3 " "$out"
lacks "ls --priority excludes P2" "T1 " "$out"

out=$("$B" ls --all-projects --unassigned --all)
has "ls --unassigned includes T1" "T1 " "$out"
has "ls --unassigned includes T3" "T3 " "$out"
lacks "ls --unassigned excludes assigned T2" "T2 " "$out"

# --all-projects ignores AGENTBOARD_PROJECT (even malformed) and cwd.
out=$(AGENTBOARD_PROJECT=notanumber "$B" ls --all-projects --all)
code=$?
check "ls --all-projects ignores malformed AGENTBOARD_PROJECT" 0 "$code"
has "ls --all-projects sees project 1" "T1 " "$out"
has "ls --all-projects sees project 2" "T2 " "$out"
has "ls --all-projects sees standalone" "T3 " "$out"

out=$("$B" ls --all-projects --id 1,2,3 --sort oldest)
check "ls --sort oldest order" "T1 T2 T3" "$(printf '%s ' $(printf '%s\n' "$out" | sed -n 's/^\(T[0-9]*\) .*/\1/p') | sed 's/ $//')"
out=$("$B" ls --all-projects --id 1,2,3 --sort newest)
check "ls --sort newest order" "T3 T2 T1" "$(printf '%s ' $(printf '%s\n' "$out" | sed -n 's/^\(T[0-9]*\) .*/\1/p') | sed 's/ $//')"
out=$("$B" ls --all-projects --id 1,2,3 --sort updated)
check "ls --sort updated puts T1 first" "T1" "$(printf '%s\n' "$out" | sed -n '1p' | awk '{print $1}')"

for bad in "0" "-1" "" "abc" "1,"; do
  out=$("$B" ls --id "$bad" 2>&1); code=$?
  check "ls --id '$bad' exits 1" 1 "$code"
done
for bad in "-3" "p0" "4" ""; do
  out=$("$B" ls --priority "$bad" 2>&1); code=$?
  check "ls --priority '$bad' exits 1" 1 "$code"
done
out=$("$B" ls --unassigned --assignee coder 2>&1); code=$?
check "ls --unassigned --assignee exits 1" 1 "$code"
has "ls --unassigned --assignee names conflict" "not both" "$out"
out=$("$B" ls --unassigned --assignee "" 2>&1); code=$?
check "ls --unassigned --assignee empty exits 1" 1 "$code"
out=$("$B" ls --all-projects --project 1 2>&1); code=$?
check "ls --all-projects --project exits 1" 1 "$code"
has "ls --all-projects --project names conflict" "not both" "$out"
out=$("$B" ls --sort bogus 2>&1); code=$?
check "ls --sort bogus exits 1" 1 "$code"
has "ls --sort bogus names options" "priority, newest, oldest or updated" "$out"

echo "$pass/$n passed (cli, lmdb)"
[ "$fail" -eq 0 ]
