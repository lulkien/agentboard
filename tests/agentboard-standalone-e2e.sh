#!/usr/bin/env bash
# Offline end-to-end test for the agentboard-standalone workflow on a scratch
# LMDB board and a scratch git repository.
set -u

B=${AGENTBOARD_TEST_BIN:-}
if [[ -z "$B" ]]; then
  if [[ -x "$PWD/target/debug/agentboard" ]]; then
    B="$PWD/target/debug/agentboard"
  elif [[ -x "$PWD/target/release/agentboard" ]]; then
    B="$PWD/target/release/agentboard"
  fi
fi
[ -x "${B:-}" ] || { echo "FAIL: no binary at ${B:-unset}; cargo build first"; exit 1; }

S=$(mktemp -d "${TMPDIR:-/tmp}/agentboard-standalone-e2e.XXXXXX")
trap 'rm -rf "$S"' EXIT

DB="$S/board"
REPO="$S/repo"
unset AGENTBOARD_MAP_SIZE_MB

n=0 pass=0 fail=0
ok() { n=$((n + 1)); pass=$((pass + 1)); }
bad() { n=$((n + 1)); fail=$((fail + 1)); echo "FAIL: $*" >&2; }
check() { local name=$1 want=$2 got=$3; [[ "$got" == "$want" ]] && ok || bad "$name: want '$want' got '$got'"; }
has() { local name=$1 needle=$2 hay=$3; [[ "$hay" == *"$needle"* ]] && ok || bad "$name: missing '$needle' in '$hay'"; }
lacks() { local name=$1 needle=$2 hay=$3; [[ "$hay" != *"$needle"* ]] && ok || bad "$name: unexpected '$needle' in '$hay'"; }

# --- 0. Initialize scratch git repository on master ---
git init -q -b master "$REPO"
git -C "$REPO" config user.name "Test User"
git -C "$REPO" config user.email "test@example.com"
printf 'init\n' >"$REPO/README.md"
git -C "$REPO" add README.md
git -C "$REPO" commit -q -m "Initial commit"

# --- 1. Manager files task in planning assigned to analyst ---
out=$("$B" --db "$DB" --actor manager add "Standalone e2e probe" \
  --project 0 --status planning --assignee analyst --new-actor \
  --description "Working branch: master" \
  --goal "test -f feature.txt" 2>&1); code=$?
check "manager add exits 0" 0 "$code"
has "manager add creates T1 in planning" "T1 planning" "$out"

# --- 2. Analyst comments draft and hands to counter-analyst ---
out=$("$B" --db "$DB" --actor analyst comment 1 --body-file - 2>&1 <<'EOF'
analyst 1.1 draft:
Files: feature.txt
Proof: test -f feature.txt
EOF
); code=$?
check "analyst comment exits 0" 0 "$code"

out=$("$B" --db "$DB" --actor analyst update 1 --if-revision 1 \
  --assignee counter-analyst --new-actor 2>&1); code=$?
check "analyst handoff to counter-analyst exits 0" 0 "$code"
has "T1 assigned to counter-analyst at rev 2" "revision 2" "$out"

# --- 3. Counter-analyst passes draft and hands back to analyst ---
out=$("$B" --db "$DB" --actor counter-analyst comment 1 --body-file - 2>&1 <<'EOF'
counter-analyst 1.1: pass
EOF
); code=$?
check "counter-analyst pass comment exits 0" 0 "$code"

out=$("$B" --db "$DB" --actor counter-analyst update 1 --if-revision 2 \
  --assignee analyst 2>&1); code=$?
check "counter-analyst handoff to analyst exits 0" 0 "$code"
has "T1 returned to analyst at rev 3" "revision 3" "$out"

# --- 4. Analyst records report and hands to implementing/coder ---
out=$("$B" --db "$DB" --actor analyst update 1 --if-revision 3 \
  --status implementing --assignee coder --new-actor \
  --analyst-report-file - 2>&1 <<'EOF'
## Analyst plan 1
Turn: analyst 1

Files: feature.txt
Proof: test -f feature.txt
EOF
); code=$?
check "analyst handoff to coder exits 0" 0 "$code"
has "T1 implementing at rev 4" "revision 4" "$out"

# --- 5. Coder creates task branch, commits once, records report, hands to reviewer ---
git -C "$REPO" switch -q -c task-1-analyst-1-implement-1 master
printf 'hello standalone\n' >"$REPO/feature.txt"
git -C "$REPO" add feature.txt
git -C "$REPO" commit -q -m "T1: add feature"
sha=$(git -C "$REPO" rev-parse --short HEAD)

out=$("$B" --db "$DB" --actor coder update 1 --if-revision 4 \
  --status reviewing --assignee reviewer --new-actor \
  --coder-report-file - 2>&1 <<EOF
## Coder report 1 - add feature
Status: done
Branch: task-1-analyst-1-implement-1, from master
Commit: $sha
Changed: feature.txt
Evidence: test -f feature.txt -> ok
Verified: ran-goal
EOF
); code=$?
check "coder handoff to reviewer exits 0" 0 "$code"
has "T1 reviewing at rev 5" "revision 5" "$out"

# --- 6. Reviewer verifies branch commit, writes report, marks done ---
branch_msg=$(git -C "$REPO" log -1 --pretty=%s task-1-analyst-1-implement-1)
check "task branch head commit matches" "T1: add feature" "$branch_msg"

out=$("$B" --db "$DB" --actor reviewer update 1 --if-revision 5 \
  --status done \
  --reviewer-report-file - 2>&1 <<EOF
## Reviewer report 1 - approved
Status: done
Branch: task-1-analyst-1-implement-1
Commit: $sha
Verified: probed test -f feature.txt -> ok
EOF
); code=$?
check "reviewer close exits 0" 0 "$code"
has "T1 done at rev 6" "T1 done" "$out"

# --- 7. Manager squash-merges into master and deletes task branch ---
git -C "$REPO" switch -q master
git -C "$REPO" merge -q --squash task-1-analyst-1-implement-1
git -C "$REPO" commit -q -m "T1: Standalone e2e probe"
git -C "$REPO" branch -q -D task-1-analyst-1-implement-1

check "master has feature.txt after squash-merge" 0 "$(test -f "$REPO/feature.txt"; echo $?)"
commit_count=$(git -C "$REPO" rev-list --count master)
check "master has 2 commits after squash-merge" "2" "$commit_count"
branches=$(git -C "$REPO" branch --list 'task-1-*')
check "task branch deleted" "" "$branches"

# --- 8. Verify full task record and event feed ---
full_task=$("$B" --db "$DB" --actor manager get 1 --full 2>&1); code=$?
check "get --full exits 0" 0 "$code"
has "full task has analyst report" "## Analyst plan 1" "$full_task"
has "full task has coder report" "## Coder report 1" "$full_task"
has "full task has reviewer report" "## Reviewer report 1" "$full_task"

full_feed=$("$B" --db "$DB" --actor manager feed --task 1 --after 0 --full 2>&1); code=$?
check "feed --full exits 0" 0 "$code"
has "feed has counter-analyst pass" "counter-analyst 1.1: pass" "$full_feed"
lacks "feed has no truncation failure" "FAIL:" "$full_feed"

echo "$pass/$n passed (standalone e2e)"
[[ $fail -eq 0 ]]
