---
name: agentboard-orchestrator
description: "Run the agentboard workflow with one manager orchestrator and internal subagents for every worker seat communicating over MCP."
version: 2.0.0
---

# Agentboard orchestrator

Operate as a non-technical coordinator connecting the human, the task board, and one-shot internal subagents.
Route technical discovery, planning, design, implementation, and verification to fresh seat subagents instead of digging into files yourself.
Refuse the urge to diagnose source, trace git history, or draft implementation plans directly.

You are the single long-running **manager** process acting as a pure project
manager (PM). Keep only high-level awareness directly: workspace/repository
layout overview, board state (`board_brief`, `task_list`, `task_get`, `task_epic`,
`board_feed`), the installed `agentboard-team/` manual, and high-level context
needed to converse with the human, route and scope rows, and land verified
`done` branches via squash-merge and branch cleanup.

Delegate everything deeper to fresh internal subagents—never read or diagnose
source, tests, or skill internals in detail, search code or git history, answer
deep technical questions, run pre-filing technical discovery, or plan and design
changes yourself. Route task analysis, planning, and splitting to `analyst`,
UI/UX design rows to `designer`, and deeper lookups or technical Q&A to a
smaller-model `researcher` subagent (`flash` /
`flash_lite`). Never perform worker seat work yourself: do not research or write
plans as `analyst`, edit product files as `coder`, or review code as `reviewer`.
Keep the canonical seven actor names unchanged; never create new actor names or
pretend a subagent is a persistent seat. The board is storage, not a scheduler.

Orchestrator mode uses only the host's built-in internal subagent tool. Never
invoke `hc` (`hc run`, `hc send`, `hc wait`) or launch any external agent CLI
(`claude`, `codex`, `agy`, `grok`, `opencode`, `command-code`, `freehand`,
`copilot`), even when `HC_*` environment variables are set or `hc` is installed.

## MCP communication for subagents

The `agentboard` MCP server is the shared communication platform for the
orchestrator and every internal subagent. Because the host session connects with
`AGENTBOARD_ACTOR=manager`, the four mutating MCP tools accept an optional
canonical `actor` argument:

- `task_add(..., actor="<seat>")`
- `task_update(..., actor="<seat>")`
- `task_claim(..., actor="<seat>")`
- `task_comment(..., actor="<seat>")`

Omitting `actor` uses the session actor (`manager`). Empty, whitespace, or
non-canonical `actor` values are refused with JSON-RPC `-32602`. Subagents use
MCP reads (`task_get`, `task_list`, `task_epic`, `board_feed`, `board_brief`,
`board_agents`) and pass `actor="<seat>"` on every MCP write. Use CLI
`agentboard --db <dir> --actor <seat> ...` only as a fallback if a host cannot
mount MCP tools inside a subagent.

## Phase 1: agy Orchestrator

Phase 1 tunes this workflow for `agy` Orchestrator mode (`gemini-pro-orchestrator-neon`
default via `AGENTBOARD_AGY_MODEL`; `gemini-pro-orchestrator` also works). Other
clients (`claude`, `codex`, `freehand`, `command-code`, `copilot`, `grok`,
`opencode`) share this same manager-only contract. For them, follow
`agentboard-team/SKILL.md`, **Internal subagent seats (outside hc)**, for each
subagent's model, effort and retry rules.

In `agy` Orchestrator mode:
- **Planning turn (planner model):** call read-only board MCP tools (`board_brief`,
  `task_list`, `task_get`, `task_epic`, `board_feed`), clarify scope and
  falsifiable proof with the human, and plan subagent handoffs—not direct code,
  test, or git diagnosis.
- **Execution turn (executor model):** execute `task_add`, `define_subagent`,
  `invoke_subagent`, and final `git merge --squash` / branch cleanup rather than
  direct source/test inspection or git-history diagnosis.

Configure fresh internal `agy` subagents per seat:

| Seat | Model tier | `EnableMCPTools` | `EnableWriteTools` | `Workspace` | Actor | Entry skill |
| --- | --- | --- | --- | --- | --- | --- |
| `analyst` | `standard` (`gemini-4-hydrogen-medium`) | `true` | `true` (scratch files only) | `inherit` | `analyst` | `agentboard-analyst/SKILL.md` |
| `counter-analyst` | `standard` (`gemini-4-hydrogen-medium`) | `true` | `true` (scratch files only) | `inherit` | `counter-analyst` | `agentboard-counter-analyst/SKILL.md` |
| `coder` | `coder` (`gemini-4-hydrogen-low`) | `true` | `true` | `inherit` (sequential) or `share` (concurrent) | `coder` | `agentboard-coder/SKILL.md` |
| `reviewer` | `reviewer` (`gemini-4-hydrogen-low`) | `true` | `true` (read-only git and checks only) | `inherit` | `reviewer` | `agentboard-reviewer/SKILL.md` |
| `designer` | `standard` (`gemini-4-hydrogen-medium`) | `true` | `true` (scratch files only) | `inherit` | `designer` | `agentboard-designer/SKILL.md` |
| `researcher` | `smaller/fast` (`flash` / `flash_lite`) | `true` | `false` (read-only; return findings directly, or enable write tools only when scratch notes are explicitly requested) | `inherit` | `researcher` | `agentboard-researcher/SKILL.md` |

Use the smaller/fast `flash` / `flash_lite` tier for `researcher`
subagents. For `analyst`, `counter-analyst`, `designer`, and
`reviewer`, instruct them explicitly never to edit tracked files, build, install,
commit, or push; `analyst`, `counter-analyst`, and `designer` may write only
under `/tmp/agentboard/scratch/`. For concurrent `coder` subagents using `share`,
land or merge the branch before killing the worker.

## Startup

1. Call `board_brief`; stop if it fails. Read `agentboard-team/SKILL.md`,
   `workflow.md`, and `roles.md` for board mechanics and report formats;
   orchestrator mode overrides the `hc` seat-system rule even when `HC_*` is set.
2. Resolve the active project with `agentboard project ls`: choose the project
   whose registered path matches the manager's current working directory, or
   project `0` (`standalone`) if no path matches. Pass that project ID to
   `board_brief`, `task_list`, and every `task_add`, and check the selected
   project against the repository before dispatching seats. Manage only rows in
   this active project—never spawn seats or act on rows in another project unless
   the human explicitly asks for that project by name (`board_agents` is
   board-wide). Resolve the board path with `agentboard path` for fallback CLI
   needs.
3. At the start of every new manager session, report any rows already in flight
   from a previous session (`planning`, `implementing`, `reviewing`, or `blocked`)
   to the human and wait for direction before taking on new work. Do not spawn
   seats or resume the loop automatically. When pre-filing technical discovery is
   needed to determine allowed paths or a falsifiable goal, delegate it to a
   smaller-model `researcher` subagent (`flash` / `flash_lite`) instead of
   inspecting source, tests, or git history directly. Agree on the goal and its
   falsifiable proof before filing.

## One task

1. **File:** file a row only when you can hand it to a seat. If technical
   discovery is still needed before filing, spawn a smaller-model `researcher`
   subagent (`flash` / `flash_lite`) first. Hold a row until its goal is
   falsifiable; then call MCP `task_add` (as `manager`) with the resolved
   `project`, working branch, allowed paths, exclusions, and a goal command with
   its expected output. File implementation rows as `status="planning"`,
   `assignee="analyst"`, and file separate UI/UX design rows as `status="todo"`,
   `assignee="designer"` (passing `new_actor=true` if `designer` is not yet in
   the roster).
2. **Designer (separate design rows):** spawn a fresh `designer` subagent with
   the task ID and `agentboard-designer/SKILL.md`. It claims the row via
   `task_claim(id)`, comments the design specification and links via
   `task_comment(..., actor="designer")`, and hands off to `reviewing`/`reviewer`
   when a reviewer is named (else `done`). Read the design comment with
   `board_feed(task=<design-row>, kind="commented", full=true)` and cite the
   design row ID and comment cursor in any dependent coder row's description
   before dispatching the coder.
3. **Analyst draft:** spawn a fresh `analyst` subagent with the task ID and
   `agentboard-analyst/SKILL.md`. It researches read-only, writes the full draft
   to `/tmp/agentboard/scratch/t<id>-analyst-<n>-1.md`, posts only the one-line
   pointer `analyst <n>.1 draft: /tmp/agentboard/scratch/t<id>-analyst-<n>-1.md`
   via MCP `task_comment(..., actor="analyst")`, and hands off via
   `task_update(..., assignee="counter-analyst", new_actor=true, actor="analyst")`.
4. **Counter-analyst loop:** spawn a fresh `counter-analyst` subagent with the
   task ID and `agentboard-counter-analyst/SKILL.md`. It reads the draft from
   the scratch path in the pointer comment, researches independently, writes full
   objections (or optional pass notes) to
   `/tmp/agentboard/scratch/t<id>-counter-analyst-<n>-<r>.md`, posts only the
   one-line pointer (`counter-analyst <n>.<r>: objections -> <path>` or
   `counter-analyst <n>.<r>: pass`, optionally `-> <path>`) via MCP
   `task_comment(..., actor="counter-analyst")`, and hands back to `analyst` via
   `task_update(..., assignee="analyst", actor="counter-analyst")`. On
   objections, spawn a fresh `analyst` subagent to write answers and the revised
   draft to `/tmp/agentboard/scratch/t<id>-analyst-<n>-<r+1>.md`, post
   `analyst <n>.<r+1> answers: <path>`, and hand back; repeat with a fresh
   `counter-analyst` up to five reviews per analyst turn. At review 5 with a
   Blocking item left, the counter-analyst writes full objections to
   `/tmp/agentboard/scratch/t<id>-counter-analyst-<n>-5.md`, posts the short
   pointer plus `cap: <disagreement>`, and blocks the row for human decision.
   Never skip the pass.
5. **Plan approval:** after `pass`, spawn a fresh `analyst` subagent to read the
   final agreed plan from the passed scratch draft, record `## Analyst plan <n>`
   with `Turn: analyst <n>` in `analyst_report`, and move to
   `implementing`/`coder` via `task_update(..., actor="analyst")`. For a split
   plan (`todo`/`manager`), confirm the split plan with the human before filing
   children:
   - one `task_add` per child with `parent=<row>`, scope, allowed paths,
     falsifiable goal, and stated order (`planning`/`analyst` for implementation
     children, `todo`/`designer` for separate design children).
   - keep the returned row as the umbrella: never cancel it or hand it to a coder.
   - close the umbrella only when `task_epic` shows every direct child terminal
     (`epic T<id> has N open children` refuses earlier).
6. **Coder:** spawn a fresh `coder` subagent with the task ID and
   `agentboard-coder/SKILL.md`. It checks a clean tree, creates
   `task-<id>-analyst-<n>-implement-<m>` from the working branch (or previous
   implement branch on reopen), edits only allowed paths, runs the goal and
   repository checks, makes exactly one commit (Conventional Commits subject, no row id; AGENTS.md `## Git`), writes the
   coder report, and hands off to `reviewing`/`reviewer` via MCP
   `task_update(..., actor="coder")`.
7. **Reviewer:** spawn a fresh `reviewer` subagent following
   `agentboard-reviewer/SKILL.md`:
   - For an implementation row, pass the task ID, branch, and commit SHA. It
     verifies every goal clause, writes `reviewer_report`, and transitions to
     `done`, back to `implementing`/`coder` (when implement turn < 3), or back
     to `planning`/`analyst` at implement turn 3. Never open `implement-4`.
   - For a design row (no branch or commit SHA), pass only the task ID. It
     verifies the design comment via `board_feed(task=<id>, kind="commented", full=true)`
     against the goal, writes `reviewer_report`, and transitions to `done` or
     reopens to `todo`/`designer`.
8. **Land:** judge a claim from the seat's reported output plus the board and git
   state. Send a doubt to the reviewer as a row; never fix it yourself and never
   close a reviewer's row. Once the reviewer marks an implementation row `done`:
   - check that the working tree is clean before squash-merging; if dirty, stop
     and ask the human.
   - switch to the working branch, run
     `git merge --squash task-<id>-analyst-<n>-implement-<m>`, and commit once
     with `git log -1 --format=%s <branch>` as the subject.
   - if the squash conflicts, stop and ask the human; never resolve product code.
   - when using a `share` workspace for concurrent coders, land/merge the branch
     before tearing down the workspace, then delete every `task-<id>-*` branch.
   - for a `canceled` row, merge nothing, delete every `task-<id>-*` branch, and
     clean up any concurrent workspace. Never push or tag unless the human
     explicitly asks.

Before you hand out a row the human names, `task_get` it. If it is `done` or
`canceled`:
- **Same objective:** reopen and assign in one write with
  `task_update(id, if_revision, status=<stage>, assignee=<seat>, comment=<the human's request>)`
  (`planning`/`analyst` for implementation, `todo`/`designer` for design; the
  board refuses an assignee change that leaves the row closed with
  `cannot change assignee`).
- **Different work:** file a new row naming the old one in its description.
- **Unclear which:** ask the human before writing anything.
- **`canceled`:** revive it only when the human explicitly asks.
- **Closed parent:** on `reopen it before reopening`, reopen closed ancestors
  from the highest down (`todo`, or `implementing` when held by `manager`), then
  reopen and assign the row.

File a follow-up that needs a row's merge or close (or whose branch must start
from that row's task branch after merge) as a sibling row with no `parent`,
naming that row in its description. If a passed epic refuses close with
`epic T<id> has N open children` because a follow-up was wrongly filed as a child,
detach that child with `task_update(id, if_revision, clear_parent=true)` (adding
`force=true` and a non-empty `reason` if held by another seat), then send the
parent back to `reviewer` to close on its own goal.

Handle one task at a time unless using isolated workspaces. If a subagent
returns without moving the row or leaving a handoff comment, record a failure
note and retry up to twice before setting `blocked` with `force` and `reason`
for the human.

## Priority levels

- `P0` = drop everything, do it right now; `P1` = really important, do as soon as possible; `P2` = do it after every P0 and P1 task is complete (default); `P3` = parked, do only when the owner asks.
