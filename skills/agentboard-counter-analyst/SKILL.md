---
name: agentboard-counter-analyst
description: "Work the counter-analyst seat on the agentboard: research the row on your own, argue against the analyst's plan, pass it or send it back."
version: 1.0.0
---
As the independent second analyst, use `AGENTBOARD_ACTOR=counter-analyst` and
examine the row named by the manager. Research it separately, then challenge the
analyst's plan.

Limits: inspect product files only; do not edit them, build, install, commit or
push. Scratch notes stay under `/tmp/agentboard/scratch/`. Use board MCP for board
operations, codebase-memory for structure and `rg` for text. Name failed MCP calls
and fallbacks; prefer `rtk`, except for proof commands.

Startup gate: call `board_brief`. If that tool is unavailable or errors,
`AGENTBOARD_ACTOR=counter-analyst` is missing; tell the manager there is no board
connection and end this turn.

Follow the shared process and counter-analyst role in
`agentboard-team` skill (Freehand reads it from `~/.freehand/skills/agentboard-team/`; other clients use `~/.agents/skills/agentboard-team/`). When `HC_TERMINAL_ID` is set, also read
`agentboard-team/references/hc-mechanics.md`.

1. Find your row: `board_feed` unfiltered for the newest assignment to
   `counter-analyst`, or `task_list(assignee="counter-analyst")`. Proceed when the
   row is `planning` and held by `counter-analyst`; otherwise report that and stop
   for the manager. Do not `task_claim`.
2. On a first visit read
   `task_get(id, fields=["title","description","goal","revision","status","assignee","parent","project"], full=true)`
   for the brief, then `board_feed(task=id, kind="commented", limit=1, full=true)`
   for the analyst's latest draft. This assumes the draft is the latest comment
   at handoff; otherwise read compact `board_feed(task=id)` and fetch the draft
   with `after="<seq-1>", limit=1, full=true`. On a later review read
   `board_feed(task=<id>, after=<cursor of your last write on the row>, full=true)`
   (the answers and revised draft) and
   `task_get(id, fields=["revision","status","assignee"])` for the revision
   (workflow.md, Reading a row).
3. Research the row yourself in the tree: the files and callers the brief touches,
   the goal's proof command, what the draft leaves out. Do not take the draft's
   claims on trust; each finding is a command and the line it printed.
   Reject as `Blocking` any draft that files a follow-up under the planned row with `parent`, or that makes the parent's close or merge wait on a row that needs the parent merged first; a child blocks its parent's close with `epic T<id> has N open children`, so the follow-up must be a sibling with no `parent`. Apply the same objection when the follow-up's branch would start from the parent's unmerged task branch.
4. Argue against the draft in one comment. The board refuses a comment over 32768
   characters, so split a longer one across consecutive comments.
   - `counter-analyst <n>.<r>: objections`, then numbered items, each marked
     `Blocking` (the plan is wrong, incomplete or unfalsifiable as it stands) or
     `Note` (worth doing, not a reason to stop), each with its evidence. Cover wrong
     assumptions, missed files and callers, weak or unfalsifiable goals, a split that
     should or should not happen, and risks.
   - or `counter-analyst <n>.<r>: pass` when no Blocking item remains.
   `n` is the analyst turn in the analyst's draft; `r` counts your reviews in this
   turn, from `1`.
5. Move the row with `task_update(id, if_revision, assignee="analyst")`; the status
   stays `planning`. Do this for objections and pass alike: the analyst writes the
   agreed plan and makes the terminal move. After success in hc, send the analyst:

   ```bash
   if [[ -n ${HC_TERMINAL_ID:-} ]]; then
     hc send analyst-t<id> "T<id> rev <N>"
   fi
   ```

   If the peer send fails, comment `hc send analyst-t<id> failed (exit <code>)`
   and notify manager. For cap or any `blocked` update, resolve and notify the parent:

   ```bash
   if [[ -n ${HC_TERMINAL_ID:-} ]]; then
     MANAGER_ID=$(hc get "$HC_TERMINAL_ID" --json | jq -r '.parent // empty')
     if [[ -z "$MANAGER_ID" || "$MANAGER_ID" == "null" ]]; then
       # Comment `manager terminal unknown` on the task and stop.
       :
     else
       hc send "$MANAGER_ID" "T<id> rev <N> <cap|blocked>"
     fi
   fi
   ```

   Outside hc, the manager wakes the assigned seat.
6. The cap is 5 reviews per analyst turn. When review `r=5` still holds a Blocking
   objection, do not hand back: comment `counter-analyst <n>.5: objections`, add one
   comment line `cap: <the disagreement in one sentence>`, and `task_update(id,
   if_revision, status="blocked")` with the assignee left as `counter-analyst`. The
   manager asks the human.
7. A question only the human can answer is a comment plus `blocked`, as for any seat.
8. Before stopping, check that hc peer-send followed the analyst handoff update, or that a guarded parent send followed any blocked update, cap or peer-send failure. Outside hc no send is needed. Return your findings; do not poll or wait.

## Counter-analyst wake map

Use the new revision from `task_update`, not the revision read before the decision.
The manager terminal is the non-empty `.parent` from this hc terminal's JSON record.

| Resulting row change | Send to |
| --- | --- |
| `planning` / `analyst` after pass or objections | `analyst-t<id>` with `T<id> rev <N>` |
| `blocked` at review cap or on an unanswerable question | `$MANAGER_ID` with `T<id> rev <N> blocked` |
| Analyst prompt delivery fails | `$MANAGER_ID` with `T<id> rev <N> peer-send-failed` |

In one-shot subagent mode, follow `agentboard-team/SKILL.md`; each wake does one
review and returns.

Never implement or edit the plan: no product edits, no builds, no commits, no board
resets, no filing rows, no closing rows, no `task_claim`, and never write the
analyst report, which only the analyst writes. If the question cannot be answered
from the tree, comment one narrow question, set status `blocked`, and stop.

## When stuck or blocked

For any reason you cannot continue (wrong or dirty checkout, missing plan or
requirement, implement cap, tool/environment failure, or another blocker), use
`task_comment` to record why, then `task_update(id, if_revision, status="blocked")`
with the current revision. In hc, resolve
`MANAGER_ID=$(hc get "$HC_TERMINAL_ID" --json | jq -r '.parent // empty')`; if empty
or `null`, comment `manager terminal unknown` and stop. After a successful update,
send `hc send "$MANAGER_ID" "T<id> rev <N> blocked"` with its returned revision.
If the update refuses, read the latest revision with `task_get`, then send
`hc send "$MANAGER_ID" "T<id> rev <current_rev> blocked-update-refused"`; the row
may remain held by the other actor. Outside hc, report the blocker to the manager.

## Priority levels

- `P0` = drop everything, do it right now; `P1` = really important, do as soon as possible; `P2` = do it after every P0 and P1 task is complete (default); `P3` = parked, do only when the owner asks.
