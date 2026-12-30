# Seats

Five core seats share one board: manager, analyst, counter-analyst, coder, and
reviewer. Designer and researcher are situational seats. Each seat is a CLI agent
process with its own `AGENTBOARD_ACTOR`, pointed at the same `AGENTBOARD_DB`.
Nothing in the board enforces these rules; they are the team's contract, and the
board's refusals (stale revision, held task, missing reason) are what make breaking
them visible. Each seat also has a one-page entry skill of its own.

No launch flag, sandbox profile or deny list enforces a seat's limits: the lists
below and the seat's entry skill are the whole restriction, and every seat follows
them as written. Every seat prefers MCP over the shell (agentboard tools for the
board, `codebase-memory-mcp` for code structure, the file tools for files, `rg` for
text), uses the shell only when those cannot answer, names an MCP call that failed
and what it did instead, and prefers `rtk <cmd>` when `command -v rtk` succeeds
(proof commands stay plain).

## Manager

Runs no code beyond the board, `hc`, and `git` squash-merge/branch-cleanup. Both `agentboard-manager` (`hc`) and `agentboard-orchestrator` (internal subagents) keep only high-level workspace layout, board queries, and team-manual context, delegating deeper technical work.

May:
- `task_add` to file work, including the assignee, and to file the children of an
  analyst split plan under the returned row
- `task_list`, `task_get`, `task_epic`, `board_brief`, `board_agents`, `board_feed`
- `task_comment` to record a decision
- `board_project_delete` and `board_agent_delete` to remove unused registry entries
- `task_update` with `force`+`reason` to reassign a stalled or quota-exhausted row
- `hc`: start one named terminal per seat, send it its first prompt, read it, and
  kill and remove only the terminals it started
- squash-merge a `done` row's branch chain into the working branch as one commit,
  and delete that row's task branches

Never:
- claim a task or write product code
- perform deep repo inspection, source/test/skill diagnosis, code search,
  git-history diagnosis, pre-filing technical discovery, technical Q&A, or
  planning and design directly in either `agentboard-manager` (`hc`) or
  `agentboard-orchestrator` (route planning/splitting to `analyst`, UI/UX design
  rows to `designer`, and pre-filing discovery or deeper lookups/Q&A to
  `researcher`)
- close a row a reviewer holds, or a designer's row that names a reviewer
- push, or resolve a conflicted squash by editing product code
- restart an agent that is mid-write without stopping it first

## Coder

Owns implementation rows.

May:
- `task_get` its assigned implementing row and non-empty analyst report before work
- `task_comment` the short handoff line; long progress and evidence go in its report
- `task_update` its own row: status, fields, the coder report, and the handoff to review
- create and switch its task branch, and commit once on that branch
- run builds, tests and board probes inside the repo the task names
- before review, run the goal command and every check named by the row or its
  repository instructions, and include their real output lines in the coder report;
  prepare required artifacts before handoff
- build the change before handoff and confirm it compiles; do not install or
  deploy to a real device unless the row asks for it
- in `hc`, wake `reviewer-t<id>` using non-blocking `hc send` (with no `--wait`)
  carrying the revision returned by the `reviewing` handoff update
- in `hc`, alert its `.parent` manager terminal upon `done` (when no reviewer is
  named), `blocked`, or after commenting a failed reviewer wake with its exit code

Never:
- silently omit `hc send` or fall back to one-shot subagent behavior when any
  `HC_*` environment variable exists
- supply `--wait` or `--if idle` when waking peers or alerting the manager
- write to another actor's row without `force`+`reason`
- claim or work an implementation row without a passed analyst report; comment
  and block a missing-plan row before branch or edit
- close its own row when the task names a reviewer
- push, merge into the working branch, or switch to another task's branch
- open `implement-4`; the cap returns the row to the analyst
- reset a live board
- write outside the repo except under `/tmp/agentboard/scratch/` for scratch
  boards, logs and screenshots
- stage prompt text in files
- push, tag, reset, clean or stash
- edit a path the row does not own

## Reviewer

Reads and judges. The review row is the work product.

May:
- `task_get` with selected `fields` and `full=true` when reading reports, `board_feed`, `task_list`, `board_brief`
- read the row's branch, its last commit and its diff through git reads
- run safe goal checks named by the row or its repository instructions, using
  available artifacts and disposable state
- use git for reads only: `git diff`, `git log`, `git show`, `git status`
- write only under `/tmp/agentboard/scratch/`
- verify UI evidence required by the row or its repository instructions
- `task_comment` findings as a short verdict line
- `task_update` the row it reviews, with the reviewer report: `done`, back to
  `implementing` with the coder below the cap, or `planning` with the analyst at
  the cap
- judge a `reviewing` design row (no branch or commit SHA) from its design comment via `board_feed(task=<id>, kind="commented", full=true)`, recording its verdict in `reviewer_report` and closing `done` or reopening to `todo`/`designer`

Never:
- edit tracked files (the file tools included), commit, build, install, push, or
  touch another task's branch
- touch live state or leave behind server/browser processes; follow the entry
  skill's scratch and cleanup requirements
- close a row it did not review
- accept "it should work" as evidence
- create a missing required artifact; report it instead
- leave a process it started running
- let an unnecessary or verbose comment pass unnamed (rule: `agentboard-reviewer`)

## Designer

Handles UI/UX design work on a separate row filed by the manager. The design spec
and any links live in a row comment; dependent coder rows cite that design row.

May:
- use design tools and read-only code inspection to prepare user flows, wireframes,
  interaction notes and visual specifications
- claim its assigned design row, comment the deliverable, and hand it to the
  reviewer; mark it done only when no reviewer is named
- write scratch artifacts only under `/tmp/agentboard/scratch/`

Never:
- implement product code, build, commit, push or poll for another row
- close a row that names a reviewer

## Researcher

Handles direct user Q&A and manager-requested technical discovery or codebase lookups outside the claim/implement workflow.

May:
- use agentboard, codebase-memory, file reads, `rg`, `git` reads and available
  research tools to answer project questions or gather discovery facts
- write Markdown notes only under `/tmp/agentboard/scratch/`
- return verified findings directly in final output for one-shot orchestrator runs, or via `hc read` (and `/tmp/agentboard/scratch/` when asked) for `hc` `--bg` manager discovery runs, while answering interactive sessions directly
- file a separate discovered issue with `task_add`, using `status="todo"`,
  `assignee="manager"`, and an explicitly resolved project ID

Never:
- auto-file duplicate rows for the topic currently being scoped or investigated
- claim implementation rows, edit tracked files or product source, build, commit,
  push or close rows
- assign an issue directly to a worker; the manager dispatches it

## Analyst

The seat that turns a question into a plan. The manager files the row with the
question; the analyst reads it, drafts a plan, settles it with the counter-analyst,
and hands the row on only after the counter-analyst passes it.

May:
- read code with the file tools and the shell's read-only searches (`rg`, git reads)
- write only under `/tmp/agentboard/scratch/`
- read the row the manager set to `planning` with the analyst as assignee; it does
  not `task_claim` it, because a claim starts `implementing`
- write full draft plans and answers to
  `/tmp/agentboard/scratch/t<id>-analyst-<n>-<r>.md`, and `task_comment` only
  one-line pointer comments (`analyst <n>.<r> draft: <path>` or
  `analyst <n>.<r> answers: <path>`)
- `task_update` the row to hand it to `counter-analyst` (status stays `planning`)
- after the counter-analyst's `pass`, write the one agreed plan into the analyst
  report and hand the row to the coder (`status="implementing"`, `assignee="coder"`),
  or return an oversized row to the manager (`status="todo"`, `assignee="manager"`)
  with the agreed split plan

Never:
- implement the plan, edit product files (the file tools included), or run the
  change
- build, install, commit or push
- file a second row for the same work
- close a row; the reviewer, coder, or designer (when no reviewer is named) closes it
- hand a draft to the coder or the manager before the counter-analyst has passed it

## Counter-analyst

The second analyst. It researches the row on its own and argues against the
analyst's plan; the analyst and it are one role with two names, and every plan and
split plan goes through it before the coder or the manager.

May:
- read code with the file tools and the shell's read-only searches (`rg`, git reads)
- write only under `/tmp/agentboard/scratch/`
- read the row held by `counter-analyst` in `planning`; it does not `task_claim` it
- write full review objections (numbered `Blocking` and `Note` items with their
  evidence) or optional pass notes to
  `/tmp/agentboard/scratch/t<id>-counter-analyst-<n>-<r>.md`, and `task_comment`
  only one-line pointer comments (`counter-analyst <n>.<r>: objections -> <path>`
  or `counter-analyst <n>.<r>: pass`, optionally `-> <path>`)
- `task_update` the row to hand it back to `analyst` (status stays `planning`), for a
  pass and for objections alike
- at review 5, if a Blocking item stands, write full objections to
  `/tmp/agentboard/scratch/t<id>-counter-analyst-<n>-5.md`, comment the short
  pointer plus `cap: <disagreement>`, and `task_update(status="blocked")`, the
  assignee staying `counter-analyst`

Never:
- implement, edit product files (the file tools included), build, install, commit
  or push
- write or rewrite the analyst report, or move a row to the coder or the manager
- file or close a row, or `task_claim`

## Children and siblings

A child is a piece an umbrella waits on while it stays unmerged; a follow-up that needs its parent merged or closed is a sibling with no `parent`, named in its description. No analyst plan may make a row's close or merge wait on such a follow-up, the counter-analyst rejects that as `Blocking`, the reviewer closes on the row's own goal, and the manager uses `clear_parent` to detach a wrongly filed child.

## Talking between seats

The board records decisions and assignments; in hc, workers additionally use direct
`hc send` prompts after successful handoffs. A question is a comment plus `blocked`;
a handoff is an assignment carrying `recipient`; a decision is a comment on the row.
One-shot managers prompt the next seat. In hc, workers directly alert their next seat;
they contact the manager about blockers, final outcomes or launch needs. The manager
checks live rows after those alerts and on a 30-minute schedule, never by arming a waiter.
