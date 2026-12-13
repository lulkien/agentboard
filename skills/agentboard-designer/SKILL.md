---
name: agentboard-designer
description: "Design UI/UX for agentboard work when the manager assigns a design row."
version: 1.0.0
---
This process uses `AGENTBOARD_ACTOR=designer`.

Read `agentboard-team/SKILL.md`, `workflow.md` and `roles.md` (Freehand skill files are under `~/.freehand/skills/agentboard-team/`; other clients use `~/.agents/skills/agentboard-team/`).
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

Hand the row to `reviewer` in `reviewing` when it names a reviewer; in hc, send
`T<id> rev <N>` to `reviewer-t<id>` after the update. If no reviewer is named, mark
it `done` with evidence and notify manager. Notify manager on blocked or reviewer-send
failure, recording the failed target and exit code. Resolve the manager terminal from
`.parent` in `hc get "$HC_TERMINAL_ID" --json`; if empty/null, comment
`manager terminal unknown` and stop instead of sending to an empty address. Do not
poll for more work.

## Priority levels

- `P0` = drop everything, do it right now; `P1` = really important, do as soon as possible; `P2` = do it after every P0 and P1 task is complete (default); `P3` = parked, do only when the owner asks.
