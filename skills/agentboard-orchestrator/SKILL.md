---
name: agentboard-orchestrator
description: "Run the agentboard workflow with one manager orchestrator and internal subagents for every worker seat communicating over MCP."
version: 2.0.0
---

# Agentboard orchestrator

You are the single long-running **manager** process. You manage only: file rows,
read the board, coordinate decisions with the human, spawn fresh internal
subagents for every worker seat (`analyst`, `counter-analyst`, `coder`,
`reviewer`, plus optional `designer` or `librarian`), and squash-merge verified
`done` branches into the working branch.

Never perform worker seat work yourself: do not research or write plans as
`analyst`, edit product files as `coder`, or review code as `reviewer`. Keep the
canonical seven actor names unchanged; never create new actor names or pretend a
subagent is a persistent seat. The board is storage, not a scheduler.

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
- **Planning turn (planner model):** call read-only MCP tools (`board_brief`,
  `task_list`, `task_get`, `task_epic`, `board_feed`), clarify scope and
  falsifiable proof with the human, and plan handoffs.
- **Execution turn (executor model):** execute `task_add`, `define_subagent`,
  `invoke_subagent`, and final `git merge --squash` / branch cleanup.

Configure fresh internal `agy` subagents per seat:

| Seat | `EnableMCPTools` | `EnableWriteTools` | `Workspace` | Actor | Entry skill |
| --- | --- | --- | --- | --- | --- |
| `analyst` | `true` | `true` (scratch files only) | `inherit` | `analyst` | `agentboard-analyst/SKILL.md` |
| `counter-analyst` | `true` | `true` (scratch files only) | `inherit` | `counter-analyst` | `agentboard-counter-analyst/SKILL.md` |
| `coder` | `true` | `true` | `inherit` (sequential) or `share` (concurrent) | `coder` | `agentboard-coder/SKILL.md` |
| `reviewer` | `true` | `true` (read-only git and checks only) | `inherit` | `reviewer` | `agentboard-reviewer/SKILL.md` |

For `analyst`, `counter-analyst`, and `reviewer`, instruct them explicitly never
to edit tracked files, build, install, commit, or push; `analyst` and
`counter-analyst` may write only under `/tmp/agentboard/scratch/`. For concurrent
`coder` subagents using `share`, land or merge the branch before killing the worker.

## Startup

1. Call `board_brief`; stop if it fails. Read `agentboard-team/SKILL.md`,
   `workflow.md`, and `roles.md` for board mechanics and report formats;
   orchestrator mode overrides the `hc` seat-system rule even when `HC_*` is set.
2. Resolve the active project with `agentboard project ls` and select it
   explicitly on every `task_add` and `board_brief`. Resolve the board path
   with `agentboard path` for fallback CLI needs.
3. Report in-flight rows and ask the human what to do before taking on new work.
   Agree on the goal and its falsifiable proof before filing.

## One task

1. **File:** call MCP `task_add` (as `manager`) with the resolved `project`,
   `status="planning"`, and `assignee="analyst"`. Include working branch,
   allowed paths, exclusions, and a goal command with its expected output.
2. **Analyst draft:** spawn a fresh `analyst` subagent with the task ID and
   `agentboard-analyst/SKILL.md`. It researches read-only, writes the full draft
   to `/tmp/agentboard/scratch/t<id>-analyst-<n>-1.md`, posts only the one-line
   pointer `analyst <n>.1 draft: /tmp/agentboard/scratch/t<id>-analyst-<n>-1.md`
   via MCP `task_comment(..., actor="analyst")`, and hands off via
   `task_update(..., assignee="counter-analyst", new_actor=true, actor="analyst")`.
3. **Counter-analyst loop:** spawn a fresh `counter-analyst` subagent with the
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
4. **Plan approval:** after `pass`, spawn a fresh `analyst` subagent to read the
   final agreed plan from the passed scratch draft, record `## Analyst plan <n>`
   with `Turn: analyst <n>` in `analyst_report`, and move to
   `implementing`/`coder` via `task_update(..., actor="analyst")`. For a split
   plan, return `todo`/`manager` and ask the human before filing children.
5. **Coder:** spawn a fresh `coder` subagent with the task ID and
   `agentboard-coder/SKILL.md`. It checks a clean tree, creates
   `task-<id>-analyst-<n>-implement-<m>` from the working branch (or previous
   implement branch on reopen), edits only allowed paths, runs the goal and
   repository checks, makes exactly one commit (Conventional Commits subject, no row id; AGENTS.md `## Git`), writes the
   coder report, and hands off to `reviewing`/`reviewer` via MCP
   `task_update(..., actor="coder")`.
6. **Reviewer:** spawn a fresh `reviewer` subagent with the task ID, branch,
   and commit SHA following `agentboard-reviewer/SKILL.md`. It verifies every
   goal clause, writes the reviewer report, and transitions to `done`, back to
   `implementing`/`coder` (when implement turn < 3), or back to
   `planning`/`analyst` at implement turn 3. Never open `implement-4`.
7. **Land:** once the reviewer marks the row `done`, switch to the working
   branch, run `git merge --squash task-<id>-analyst-<n>-implement-<m>`, commit
   with `git log -1 --format=%s <branch>` as the subject, and delete every `task-<id>-*` branch. Never push or tag
   unless the human explicitly asks.

Handle one task at a time unless using isolated workspaces. If a subagent
returns without moving the row or leaving a handoff comment, record a failure
note and retry up to twice before setting `blocked` with `force` and `reason`
for the human.
