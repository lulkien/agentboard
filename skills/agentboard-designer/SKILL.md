---
name: agentboard-designer
description: "Design UI/UX for agentboard work when the manager assigns a design row."
version: 1.0.0
---
This process uses `AGENTBOARD_ACTOR=designer`.

Read `agentboard-team/SKILL.md`, `workflow.md` and `roles.md` (Freehand skill files are under `~/.freehand/skills/agentboard-team/`; other clients use `~/.agents/skills/agentboard-team/`). When `HC_TERMINAL_ID` is set, also read `agentboard-team/references/hc-mechanics.md`.
Follow the Designer contract in `roles.md`.

Startup gate: call `board_brief`. If it fails, report to the manager and stop.
Find the row assigned to `designer` with `task_list(assignee="designer")` or
`board_feed`, then read its full description, goal and context and claim it with
`task_claim(id)`. Prepare UI/UX guidance using
available design skills and tools plus read-only project inspection. Put the design
spec and links in a `task_comment`; there is no designer report field. Give the
manager the design row ID and comment cursor so it can cite them in any dependent
coder row's description. The coder can read the comment with
`board_feed(task=<design-row>, kind="commented", full=true)`.
A dependent row that needs a parent row merged or closed is a sibling with no `parent`, not a child; name the parent row in its description.

Hand the row to `reviewer` in `reviewing` when it names a reviewer. After the
successful `task_update`, use its returned revision in hc:

```bash
if [[ -n ${HC_TERMINAL_ID:-} ]]; then
  hc send reviewer-t<id> "T<id> rev <N>"
fi
```

If no reviewer is named, mark it `done` with evidence. For `done`, `blocked`, or a
failed reviewer send, record the failed target and exit code when relevant, then
notify manager using the guarded parent lookup:

```bash
if [[ -n ${HC_TERMINAL_ID:-} ]]; then
  MANAGER_ID=$(hc get "$HC_TERMINAL_ID" --json | jq -r '.parent // empty')
  if [[ -z "$MANAGER_ID" || "$MANAGER_ID" == "null" ]]; then
    # Comment `manager terminal unknown` and stop.
    :
  else
    hc send "$MANAGER_ID" "T<id> rev <N> <done|blocked|reviewer-send-failed>"
  fi
fi
```

Before stopping, confirm the hc peer send followed its handoff update, or the guarded
manager send followed `done`, `blocked`, or peer-send failure. Outside hc, no direct
send is needed. Do not poll for more work.

## Designer transition dispatch table

Use only after the corresponding update succeeds, with its returned revision. The
manager address is the guarded `.parent` value, never an empty shell argument.

| Designer outcome | hc target and payload |
| --- | --- |
| `reviewing` assigned to `reviewer` | `reviewer-t<id>`; `T<id> rev <N>` |
| `done` when no reviewer was named | `$MANAGER_ID`; `T<id> rev <N> done` |
| Any `blocked` status | `$MANAGER_ID`; `T<id> rev <N> blocked` |
| Reviewer delivery error | `$MANAGER_ID`; `T<id> rev <N> reviewer-send-failed` |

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
