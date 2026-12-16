---
name: agentboard-standalone
description: "Run the agentboard workflow with one manager agent and internal counter-analyst and reviewer subagents."
version: 1.0.0
---

# Agentboard standalone

You are the single long-running manager process. Keep the canonical seven actor
names unchanged: run as `AGENTBOARD_ACTOR=manager`; use CLI `--actor analyst`,
`coder`, `counter-analyst`, or `reviewer` only for the corresponding board
transition. Do not create new actor names or pretend a subagent is a persistent
seat. The board is storage, not a scheduler.

Standalone is strictly one main agent plus the host's built-in internal
subagent tool (`counter-analyst` and `reviewer` only). Never invoke `hc`
(`hc run`, `hc send`, `hc wait`) or launch any external agent CLI (`claude`,
`codex`, `agy`, `grok`, `opencode`, `command-code`, `freehand`, `copilot`) via any
command, even when `HC_*` environment variables are set or `hc` is installed.

## Startup

1. Call `board_brief`; stop if it fails. Read `agentboard-team/SKILL.md`,
   `workflow.md`, and `roles.md` for board mechanics, internal subagent CLI
   writes, and report formats; standalone overrides `agentboard-team/SKILL.md`'s
   seat-system rule and never switches to `hc` terminals when `HC_*` is set.
2. Resolve the project with `agentboard project ls` and select the human's active
   project explicitly. Resolve the board directory with `agentboard path`; use
   that exact directory as `--db <dir>` for every CLI operation and subagent.
3. Report in-flight rows and ask the human what to do before taking on new work.
   Discuss the goal and its falsifiable proof with the human before filing.

## One task

1. File with MCP `task_add`, resolved `project`, `status="planning"`, and
   `assignee="analyst"`. Include allowed paths, exclusions, and a goal command
   with its expected output.
2. Analyse the task and draft a bounded plan. Comment as
   `agentboard --db <dir> --actor analyst comment <id> --body-file -`, then hand
   it to `counter-analyst` with `agentboard --db <dir> --actor analyst update
   <id> --if-revision <revision> --assignee counter-analyst --new-actor`.
3. Spawn a fresh internal counter-analyst subagent using only the host's
   built-in subagent tool (never `hc` or any shell command), following
   `agentboard-counter-analyst/SKILL.md`. Include task id, resolved `--db <dir>`,
   and require CLI writes with `--actor counter-analyst` (not MCP writes) and no
   `hc` calls even if `HC_*` is set.
   Read its comments and revision. Answer each Blocking objection as analyst,
   hand back, and spawn a fresh challenger for each review. Allow at most five
   reviews per analyst turn; at the cap the counter-analyst blocks for human
   decision. Never skip the pass.
4. After pass, record the agreed text under `## Analyst plan <n>` with
   `Turn: analyst <n>` in `analyst_report`, then move to `implementing` and
   `coder` using the analyst actor. If the passed plan is a split plan, return
   `todo`/`manager` and file children only after the human approves the split.
5. Check the clean tree and create
   `task-<id>-analyst-<n>-implement-<m>` from the correct base. Implement only
   allowed paths, run the goal and repository checks, make exactly one commit
   (`T<id>: <summary>`), and record a coder report with branch, base, commit,
   changed paths, and actual proof output. Hand off to `reviewing`/`reviewer`
   using `--actor coder`.
6. Spawn a fresh internal reviewer subagent using only the host's built-in
   subagent tool (never `hc` or any shell command), following
   `agentboard-reviewer/SKILL.md`; include task id, branch, commit, and resolved
   `--db <dir>`, and require CLI writes with `--actor reviewer` (not MCP writes)
   and no `hc` calls even if `HC_*` is set.
   For a reopen below implement turn 3, start the next branch from the previous
   implement branch with exactly one new commit. At turn 3, return to planning
   and analyst; never open implement-4.
7. Once reviewer marks the row done, on the working branch squash-merge the
   final task branch, commit the merge as `T<id>: <title>`, and delete the task
   branch chain. Never push or tag unless the human explicitly asks.

Handle one task at a time. Ask the human when a required decision is missing;
record the question on the row and block rather than guessing. Follow the shared
team manual for revision guards, reports, safe wait behavior, and cleanup.
