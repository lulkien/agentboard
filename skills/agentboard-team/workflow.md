# How a task moves

One task is one row. There is no enforced chain and no lease: the status and the
assignee say who has it, and the feed says what just happened. The board refuses
stale writes, so two agents cannot silently overwrite each other.

## Statuses and who moves them

| Status | Means | Who sets it |
| --- | --- | --- |
| `todo` | ready, nobody working | manager (creation), or researcher (discovered issue) |
| `planning` | the analyst or the counter-analyst is planning the row | manager (starts the analyst) |
| `implementing` | being worked | analyst uses `task_update` after the counter pass to hand to coder, or designer has claimed its design row |
| `blocked` | cannot continue, question on the row | the holder |
| `reviewing` | work finished, waiting on a reviewer | the coder or designer |
| `done` | verified, evidence on the row | the reviewer, or the coder/designer when the task names no reviewer |
| `canceled` | dropped on purpose | whoever owns the decision, with a reason in a comment |

A coder never closes its own work when the task names a reviewer; it moves the row
to `reviewing` and assigns the reviewer. A reviewer either closes the row or moves it
back to `implementing` and assigns the coder, with findings in a comment on the same
row; at the implement cap it moves the row to `planning` and assigns the analyst
instead. Reopening means reusing the row, never filing a second one.

## Branches and turns

Every implementation attempt is a branch, never a commit on the working branch:

```text
task-<id>-analyst-<analyst_turn>-implement-<implement_turn>
```

- The working branch is the branch the repository is on when the manager files the
  row; the manager names it in the row description. A task branch is never the
  working branch.
- `analyst_turn` counts the passed analyst plans on the row: `1` for the first
  passed plan, and one more for each return to the analyst. There is no zero turn.
- `implement_turn` starts at `1` and rises by one for each reopen. The first branch
  is based on the working branch; every later branch is based on the previous
  implement branch, so it carries exactly one new commit.
- One commit per implement branch. If the work needs another edit before handoff,
  amend that commit; never add a second one. The reviewer reads the last commit
  only, so a second commit is unreviewed work.
- Never push a task branch.
- The cap is three implement turns. After `implement-3` is reviewed and found
  short, the coder does not open `implement-4`: the reviewer sends the row back to
  the analyst (`planning`, `analyst`) with the findings. The next plan raises
  `analyst_turn` by one, and the coder starts
  `task-<id>-analyst-<analyst_turn>-implement-1` from the last implement branch.
  This cap is the team's contract, not a board refusal.
- When the reviewer closes the row, the manager squash-merges the last branch into
  the working branch as one commit, removes the row worktree (`git worktree remove
  <path>`), then deletes every `task-<id>-*` branch. For a canceled row, merge
  nothing; remove its worktree (use `--force` only if needed) and delete its task
  branches. The human pushes; no seat pushes. For concurrent tasks, use one detached
  worktree per task at the working branch and pass it to `hc run --cwd`; never share
  a checkout between coder/reviewer tasks.

## Oversized rows

The analyst decides whether a row is one unit of work. It is too big when it
cannot be one branch, one commit, one review, or one falsifiable goal; tedious
work that still meets that test stays whole. There is no file or line threshold.

For a row that fails the test, the analyst drafts a split plan, settles it with the
counter-analyst (below), writes the agreed split plan in the analyst report and
returns the row: `task_update(status="todo", assignee="manager")`. The
plan states why the row is too big, the child titles, each child's scope and
paths, each child's falsifiable goal, and the order or dependencies. The analyst
files nothing.

The manager confirms the split plan with the human before filing children: one `task_add(parent=<row>, ...)` per item, handing each child out on its own. The returned row stays as the umbrella: it is not canceled and not handed to a coder. The manager closes it only when `task_epic` shows every direct child terminal; the board refuses a close while one is open. Closing the umbrella lands no branch of its own.

## Children and siblings

Children are only pieces of an umbrella row that the parent waits on while it stays unmerged. A follow-up that needs its parent merged or closed is filed as a sibling with no `parent`, and its description names the parent; a plan must never make a row's close or merge conditional on a row that itself needs that merge. The same rule applies when the follow-up's branch would start from the parent's task branch: file it as a sibling from the working branch after the parent's merge. The board refuses to close an epic with an open child (`epic T<id> has N open children`); when this happens, the manager detaches the follow-up with `clear_parent` and the reviewer closes the parent on its own passed goal.

## The counter-analyst

Every plan and every split plan from the analyst is challenged by the counter-analyst
before it reaches the coder or the manager; there is no size threshold and no
opt-out. The two seats are one role with two names: each researches the row on its
own, and the counter-analyst's job is the counter-argument. The row stays `planning`
the whole time; only the assignee alternates. Draft plans, answers, and
counter-analyst reviews live in scratch files under `/tmp/agentboard/scratch/`, and
task comments carry only one-line pointers to them, not full bodies or report
sections.

1. The analyst writes its full draft (`Files`, `Functions`, `Behaviour`, `Must not
   change`, `Proof`, or a split plan) to
   `/tmp/agentboard/scratch/t<id>-analyst-<n>-<r>.md`, posts the one-line pointer
   comment `analyst <n>.<r> draft: /tmp/agentboard/scratch/t<id>-analyst-<n>-<r>.md`,
   and hands the row to `counter-analyst`. `n` is the analyst turn, `r` counts the
   analyst's drafts and answers in it, from `1`.
2. The counter-analyst reads the draft from that scratch file, does its own
   read-only research, writes full objections (numbered `Blocking` and `Note` items,
   each with evidence) or optional pass notes to
   `/tmp/agentboard/scratch/t<id>-counter-analyst-<n>-<r>.md`, posts the one-line
   pointer comment `counter-analyst <n>.<r>: objections -> /tmp/agentboard/scratch/t<id>-counter-analyst-<n>-<r>.md`
   (optionally with a short blocking/note count) or `counter-analyst <n>.<r>: pass`
   (optionally `-> /tmp/agentboard/scratch/t<id>-counter-analyst-<n>-<r>.md` if notes
   were written), and hands the row back to `analyst` either way. A `Note` never
   blocks a pass.
3. Below the cap the analyst answers every Blocking item (with the revised draft) in
   `/tmp/agentboard/scratch/t<id>-analyst-<n>-<r+1>.md`, posts the one-line pointer
   comment `analyst <n>.<r+1> answers: /tmp/agentboard/scratch/t<id>-analyst-<n>-<r+1>.md`,
   and hands back to the counter-analyst.
4. After a `pass` the analyst reads the passed draft scratch file, writes the one
   final agreed plan into the analyst report (heading `## Analyst plan <n>`, line
   `Turn: analyst <n>`, the text of the passed draft), and makes the terminal move:
   `implementing`/`coder` for a plan, `todo`/`manager` for a split plan. The
   counter-analyst never writes the report or moves a row onward.
5. The cap is 5 counter reviews per analyst turn. When review 5 still holds a
   Blocking objection, the counter-analyst writes full objections to
   `/tmp/agentboard/scratch/t<id>-counter-analyst-<n>-5.md`, posts the short pointer
   `counter-analyst <n>.5: objections -> /tmp/agentboard/scratch/t<id>-counter-analyst-<n>-5.md`
   plus `cap: <one-line disagreement>`, and sets `blocked`, assignee still
   `counter-analyst`; the manager asks the human. The human's answer comes back as a
   comment and the manager returns the row to `planning`/`analyst` with that
   decision, never straight to the coder: either rework, with a fresh 5 reviews
   counted from the decision, or accept a named draft as it stands, in which case
   the analyst reads that draft from its scratch file, writes it into the analyst
   report (`## Analyst plan <n>`, `Turn: analyst <n>`), and makes the terminal move,
   so the coder always finds a plan in the report.
6. A return to the analyst after the implement cap opens analyst turn `n+1`, and `r`
   restarts at `1`.

One-shot managers wait for analyst-stage assignments and prompt the named
seat. In hc, the analyst and counter-analyst wake each other directly using the
revision returned by their update; the manager does not watch those alternations.
Intermediate planning bodies live in scratch files under `/tmp/agentboard/scratch/`
rather than in split comments on the board.

## Transitions

The board enforces only the revision guard, the holder rule and the assignee rule
(`planning`, `implementing` and `blocked` need an assignee); who may move a row is
this contract, not a store check.

| From to | Who | Call |
| --- | --- | --- |
| `todo` to `planning` | manager, when it starts the analyst | `task_update(status="planning", assignee="analyst")` |
| `planning` to `planning` | analyst, handing its draft or its answers to the counter-analyst | `task_update(assignee="counter-analyst")`; the status stays `planning` |
| `planning` to `planning` | counter-analyst, after a review (`pass` or `objections`) | `task_update(assignee="analyst")`; the status stays `planning` |
| `planning` to `implementing` | analyst, after the counter-analyst's `pass` | `task_update(status="implementing", assignee="coder")` |
| `planning` to `todo` | analyst, after a `pass`, returning an oversized row | `task_update(status="todo", assignee="manager")` |
| `planning` to `blocked` | counter-analyst, at the cap of 5 reviews with a Blocking objection left | comment `cap: <disagreement>`, then `task_update(status="blocked")`; the assignee stays `counter-analyst` |
| `todo` to `implementing` | designer | `task_claim` |
| `implementing` to `reviewing` | coder or designer, or manager with `force`+`reason` | `task_update(status="reviewing", assignee="reviewer")` |
| `implementing` to `done` | coder or designer, when no reviewer is named | `task_update(status="done")` |
| `reviewing` to `done` | reviewer | `task_update(status="done")` |
| `reviewing` to `implementing` | reviewer (implementation reopen), while `implement_turn` is below 3 | `task_update(status="implementing", assignee="coder")` |
| `reviewing` to `todo` | reviewer (design-row reopen) | `task_update(status="todo", assignee="designer")` |
| `reviewing` to `planning` | reviewer (implement cap reached) | `task_update(status="planning", assignee="analyst")` |
| `planning`/`implementing`/`reviewing` to `blocked` | the holder | comment the question, then `status="blocked"` |
| `blocked` to its stage | manager after the answer | `task_update(status=<stage>)` |
| open to `todo` | the holder, or manager with `release`+`force`+`reason` | `release` |
| open to `canceled` | manager | `task_update(status="canceled")` |

The names `in_progress` and `review` are still accepted as input and read as
`implementing` and `reviewing`.

## The loop

Situational seat participation is defined in `roles.md`; designers use a separate
design row and researchers remain outside implementation dispatch.

1. Manager files one row per unit of work: `task_add` with a title, a `description`
   (context, plus the paths the seat may touch and the paths or actions it must
   not), a `goal` (the command and the output line that proves it), and an
   assignee when the owner is known. Implementation rows start `planning`
   with the analyst once their goal is falsifiable; the counter-analyst challenges
   each plan. Separate UI/UX design rows start `todo` with `designer` (pass
   `new_actor=true` on `task_add` when `designer` is absent from the roster), and
   reopen as `todo`/`designer`. The manager holds a row until that goal exists.
2. After the counter-analyst passes the plan, the analyst writes it into the
   analyst report and hands the row to the coder as `implementing`; the coder
   reads that report before work. A designer claims its separate design row with
   `task_claim(id)`, comments the specification and links via `task_comment`
   (there is no designer report field), and moves it to `reviewing`/`reviewer`
   when a reviewer is named or `done` otherwise. The manager reads that design
   comment via `board_feed(task=<id>, kind="commented", full=true)` before
   dispatching any dependent coder row that cites the design row ID. A coder
   whose row has no analyst report comments `missing analyst plan`, sets
   `blocked`, and stops before claim, branch or edit.
3. The coder creates its task branch from the base the turn rules name, works on
   it, and commits once. Then it writes the coder report (branch, commit, changed
   files, evidence) and one short comment naming the branch and commit. The report
   holds the detail; the row stays the audit trail.
4. Handoff: `task_update(id, if_revision, status="reviewing", assignee="reviewer")`.
   The event carries `recipient`. In hc, coder sends `T<id> rev <N>` to the
   already-started `reviewer-t<id>`; elsewhere the manager prompts the reviewer.
5. Reviewer verifies the work. For an implementation row, it reads the last
   commit on the branch, then moves to `status="done"` with the verdict in its
   reviewer report, `status="implementing"`/`assignee="coder"` (below the cap),
   or `status="planning"`/`assignee="analyst"` at the implement cap. For a design
   row (no branch or commit SHA), it reads the design comment via
   `board_feed(task=<id>, kind="commented", full=true)`, writes `reviewer_report`,
   and sets `done` or reopens to `status="todo"`, `assignee="designer"`.
6. Manager reads `board_brief` for groups and counts, `task_epic` for an umbrella's
   direct-child progress, and `task_list` for what is where. Close or drop the
   direct children before closing their umbrella. The manager does not chase
   individual terminals while the board is moving. Before creating or reparenting a
   child under a closed umbrella, the manager explicitly reopens the parent, then
   retries. The board refuses the attachment and never auto-reopens the parent.
   Handing out a done or canceled row works the same way: reopen the ancestors
   from the top, then change the row's status and assignee in one update. An
   assignee change that leaves the row closed is refused.

## Reading a row

A seat reads only the task fields and events it needs. Every write
(`task_comment`, `task_update`) prints `cursor <instance>:<seq>`; the seat keeps
the one printed by its last write on the row. A later status check uses
`task_get(id, fields=["revision","status","assignee"])`. The first visit uses
the role-specific selections below, with `full=true` so requested text and
reports retain their stored bytes:

- Analyst: `task_get(id, fields=["title","description","goal","revision","status","assignee","parent","project"], full=true)`; add `reviewer_report` when returned from review at the implement cap. Read `board_feed(task=id)` compactly, then fetch a specific event with `after="<seq-1>", limit=1, full=true` to locate the latest short pointer comment and read the referenced body from `/tmp/agentboard/scratch/`.
- Counter-analyst: `task_get(id, fields=["title","description","goal","revision","status","assignee","parent","project"], full=true)`, then `board_feed(task=id, kind="commented", limit=1, full=true)` for the analyst's latest one-line pointer comment and read the body from `/tmp/agentboard/scratch/`. This assumes the pointer is the latest comment at handoff. Otherwise read compact `board_feed(task=id)` and fetch the pointer with `after="<seq-1>", limit=1, full=true`.
- Coder: `task_get(id, fields=["title","description","goal","analyst_report","revision","status","assignee","parent","project"], full=true)`; add `reviewer_report` on reopen. The coder skips the planning debate because the plan it builds is the analyst report.
- Reviewer: `task_get(id, fields=["title","description","goal","analyst_report","coder_report","revision","status","assignee","parent","project"], full=true)`. Read compact `board_feed(task=id)` and fetch the specific event/comment needed with `after="<seq-1>", limit=1, full=true`.

On a later wake, read `board_feed(task=<id>, after=<cursor of your last write on the row>, full=true)` and follow the printed cursor while `more` is true. Fetch full text again only when a report was written: coder report on handoff to review, reviewer report on reopen or return to the analyst at the cap, and analyst report on handoff to the coder. The analyst/counter-analyst exchange writes scratch files under `/tmp/agentboard/scratch/` and one-line pointer comments, while an answer to `blocked` and a cap unblock write comments only. A seat with no cursor of its own for the row (a new session, compacted context, or replacement) uses the first-visit reads; quota/replacement recovery follows the separate read in **Quota**.

## Wakeups without polling

Workers do one row and do not poll for another. In one-shot mode, the manager reads
the board and prompts the assigned seat. In hc, a worker sends a direct prompt to
the next seat after its assignment update; the board records state but never wakes
anyone. The manager does not arm a background row wait or feed wait.

After each successful handoff, use the revision returned by the update in
`hc send <seat>-t<id> "T<id> rev <N>"`. Analyst and counter-analyst wake each other
for plan rounds. After passing a plan, analyst sends coder if it is already started
and notifies manager so an unstarted coder can be launched. Counter-analyst wakes
the analyst on pass/objections and the manager on cap/block. Coder/designer wake the
reviewer on review handoff and notify manager on blocked, send failure or no named
reviewer. Reviewer wakes coder on reopen, analyst at the implement cap, and manager
on done/blocked. Resolve the manager address in hc from the current terminal's
parent; if unknown, comment `manager terminal unknown` and stop instead of sending
an empty address. One-shot seats leave all prompting to the manager.

Worker peer wakes and manager alerts in `hc` always invoke plain `hc send`
without --wait (and never `--if idle`); `--wait` belongs solely to the manager's
initial boot prompt following `hc wait`. Whenever any `HC_*` variable exists,
seats must verify a non-empty `HC_TERMINAL_ID` (blocking on a missing terminal ID
rather than skipping quietly or switching to one-shot mode) and inspect the
`hc send` exit status, commenting the failed target and code on non-zero return
before alerting the `.parent` manager terminal. Outside `hc`, when zero `HC_*`
variables exist, one-shot subagents leave every wakeup to the manager.

The manager checks active rows on worker notification and on a 30-minute timer or
schedule. For board state, consult `board_brief` and `task_list`. For terminal liveness, inspect
its JSON state and recent output through `hc get` and `hc read`. If a worker is active, it
returns to sleep until the next notification/check. If no worker is acting on an
open row, it prompts the assigned seat or recovers/reports the holder. When analyst
hands a row to coder before its terminal exists, manager starts `coder-t<id>`; for
concurrent work it creates a detached task worktree at the named working branch.
Start `reviewer-t<id>` alongside the coder when named. A reviewer handoff then
reaches that live reviewer directly.

The CLI `agentboard wait` command remains available for explicit CLI use; it is
not part of the hc manager loop and has no MCP equivalent. Use `task_get` and
`task_list` for current state, and read feeds unfiltered when interpreting comments:
only assignment events carry `recipient`.

## Questions and blockers

A worker unable to proceed for any reason—wrong checkout, dirty tree, missing plan
or requirement, cap reached, tool/environment failure, or any other blocker—must
record the reason on the row before stopping.

1. `task_comment` the blocker; ask one narrow question when an answer is needed.
2. Attempt `task_update(id, if_revision, status="blocked")`. On refusal, retain the
   comment and fetch the latest task revision with `task_get`.
3. In hc, resolve the parent terminal before sending. If it is absent, comment
   `manager terminal unknown` and stop. Otherwise send the manager the returned
   revision with `blocked` on success, or the refreshed revision with
   `blocked-update-refused` on refusal. Outside hc, tell the manager.

   Resolve and guard the parent terminal before sending:

   ```bash
   MANAGER_ID=$(hc get "$HC_TERMINAL_ID" --json | jq -r '.parent // empty')
   if [[ -z "$MANAGER_ID" || "$MANAGER_ID" == "null" ]]; then
     # Comment `manager terminal unknown` on the task, then stop.
     exit 1
   fi
   ```

   The following is decision pseudocode, not a shell script. Choose the branch that
   matches the actual `task_update` result:

   ```text
   result = task_update(id, if_revision, status="blocked")
   if result is success:
       resolve and guard MANAGER_ID as above
       hc send "$MANAGER_ID" "T<id> rev <returned_revision> blocked"
   else:
       current_rev = task_get(id).revision
       resolve and guard MANAGER_ID as above
       hc send "$MANAGER_ID" "T<id> rev <current_rev> blocked-update-refused"
   ```

## Reports and evidence

`done` means a named check ran and its output is on the row. Long-form work goes in
the seat's report, not in a comment: `task_update(id, if_revision,
analyst_report=..., coder_report=..., reviewer_report=...)` appends a section, and
`replace_report=true` rewrites it. The seat writes the heading, for example
`## Coder report 02 - flaky check corrected`; the board joins sections with `---`.
Only `task_get` with `full=true` and the dashboard print reports, and the event
records sizes, not text. A selected read includes a report only when its name is
in `fields`.

A comment stays short: the handoff line the next seat acts on, or a question and a
blocker. Everything a later seat must read goes in the report.

The coder report carries one handoff section per attempt:

```text
## Coder report <n> - <summary>
Status: done | partial | blocked
Branch: task-<id>-analyst-<n>-implement-<m>, from <base>
Commit: <SHA>
Changed: <files>
Evidence: <command> -> <the line it printed>
Verified: ran-goal | targeted-test | build-only | not-verified
Follow-ups: <optional>
```

- `Branch` and `Commit` name the one commit the reviewer judges. Work without a
  branch or a commit is not ready for review.
- `Verified` says how far the proof went: `ran-goal` is the goal's own command,
  `targeted-test` a narrower check, `build-only` a compile with no behavioural
  check, `not-verified` nothing ran. Anything but `ran-goal` states why.
- A reviewer's verdict uses the same shape in the reviewer report, with `Status`
  read as its judgement and `Branch` plus `Commit` naming the one commit it judged.
  A verdict holds for that commit only: a reopen followed by new edits voids it,
  and the next review judges and names the next branch and commit. A verdict that
  reopens the row names the branch the coder must create next, or that the cap
  returns the row to the analyst.
- Reviewer `Status` maps to the move: `done` closes the row, `partial` reopens it
  to `implementing`/`coder`, `blocked` is a blocker that needs the human or the
  manager.
- The reviewer records one line per goal clause: `Verified: read <file:line>`,
  `Verified: re-ran <command> -> <line>`, `Verified: probed <command> -> <line>`
  on a scratch board, or `not-verified (accepted coder <level>: <reason>)`. On a code
  row, only `needs a build` is an accepted reason. A mismatch with coder output
  blocks the row.
- The analyst's report is not a handoff of finished work, and it holds only the
  final plan the counter-analyst passed (intermediate drafts and reviews stay in
  scratch files under `/tmp/agentboard/scratch/` with one-line pointer comments).
  It lists `Files`,
  `Functions`, `Behaviour`, `Must not change` and `Proof` (the command and the
  line that proves it). It also names its analyst turn (`Turn: analyst <n>`) so
  the coder builds the branch name from a stated number, not a guess.

## Quota

When a holder disappears, the manager reassigns with `force` and a reason, and the
row keeps its comments so the replacement can resume. See the manual's handoff
section for the exact call.

A seat that must stop before its handoff (quota, compaction, told to stop) first
comments a resume note on the row: current state, branch and commit, proof already
obtained, the next action, uncommitted paths, and the work a replacement must
skip.

A replacement, or a fresh wake on the same row, reads
`board_feed(task=<id>, after="0", full=true)` first, follows the printed cursor
while `more` is true so it never resumes from a truncated history, and does not
redo a step the resume note or the feed marks verified.
