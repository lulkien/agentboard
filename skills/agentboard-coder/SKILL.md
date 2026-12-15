---
name: agentboard-coder
description: "Work the coder seat on the agentboard: read one planned row, implement and verify it, hand it to review."
version: 5.0.0
---
This process uses `AGENTBOARD_ACTOR=coder`. Work the row identified by the
manager's prompt.

Limits (the launch does not enforce them): use MCP for board and structural queries;
use file tools or `rg` for source. Record failed MCP calls and their fallback. Prefer
`rtk` for routine shell commands; keep proof commands plain. Build and verification
belong in the shell. Git writes are limited to your task branch and one commit; do
not push, tag, reset, clean or stash. Edit only paths listed on the row.

Startup gate: call `board_brief`. A failed call means this process lacks
`AGENTBOARD_ACTOR=coder` and cannot reach its board; notify the manager and stop.

Read the installed shared team manual, `workflow.md` and `roles.md` before acting.
When `HC_TERMINAL_ID` is set, also read
`agentboard-team/references/hc-mechanics.md` before acting.
Follow the instructions supplied by the row's repository for its commands and
verification requirements.

1. Read the manager-named row with `task_get` before any claim, branch or edit;
   on resume or replacement, read `board_feed(task=<id>, after=<last cursor>,
   full=true)` first (from `0`, following the printed cursor while `more` is true
   when replacing), then repeat that selected read. One row at a time. Stay on
   this row and its scope.
   - First visit or reopen: `task_get(id, fields=["title","description","goal","analyst_report","revision","status","assignee","parent","project"], full=true)`;
     add `reviewer_report` on reopen.
   - Check that the status is `implementing` and that the row is held for this
     coder actor (a replacement coder session still runs with
     `AGENTBOARD_ACTOR=coder`). If the status or holder differs, stop and report
     the mismatch to the manager without writing another holder's row.
   - Check that `analyst_report` is non-empty and that its latest
     `## Analyst plan <n>` section has a matching `Turn: analyst <n>` line with
     a positive `n`. If the report is missing, empty, or has no usable latest
     turn, comment `missing analyst plan` with `task_comment`, set the status to
     `blocked` with `task_update` and the revision just read, report, and stop.
     Never claim, branch or edit such a row.
2. Create the task branch before editing, then work only that row and only the
   files it names. The branch name is
   `task-<id>-analyst-<analyst_turn>-implement-<implement_turn>`; create it with
   `git switch -c <branch> <base>`:
   - First attempt: `analyst_turn` is the positive turn in the latest passed
     `## Analyst plan <n>` section's `Turn: analyst <n>` line; `implement_turn`
     is `1`; base it on the working branch, the branch checked out when the row
     started.
   - Reopen: keep the analyst turn, raise the implement turn by one, and base the
     branch on the previous implement branch.
   - New analyst plan after the cap: use the new analyst turn and `implement-1`,
     based on the last implement branch.
   Never open `implement-4`. If a fourth attempt reaches you, use **When stuck or
   blocked**: comment that the cap is reached, set `status="blocked"`, and wake the
   manager before stopping.

   Before `git switch`, verify `git status --short` is empty. In a shared main
   checkout, `git branch --show-current` must print the named working branch
   (`master` here). In an isolated task worktree, verify `HEAD` is at `<base>`
   (the working branch on the first attempt, or the previous implement branch on
   reopen) and the tree is clean. If the checkout is wrong or dirty, follow **When
   stuck or blocked**: comment the reason, set `status="blocked"`, and wake the
   manager before stopping. Never use another task’s branch or dirty tree. Never
   stash, reset or clean.

   A follow-up needed after this row merges is a sibling row with no `parent`; ask the manager to file it and never file it yourself or branch it from this row's unmerged task branch.

   Commit exactly once on the branch, message `T<id>: <summary>`. If another edit
   is needed before handoff, amend that commit; never add a second one, because the
   reviewer reads the last commit only. Never push, never merge into the working
   branch, and never switch to another task's branch.

   Before handing the row to review, run its goal command and every check named
   by the row or its repository instructions. Keep each command's real output
   line in the coder report. Prepare any required artifacts before handoff; do
   not build or install anything unless the row or repository instructions
   require it.
3. Write the coder report and the short comment in the same call:
   `task_update(id, if_revision, coder_report=..., comment=...)`. The report
   carries the handoff shape from `workflow.md` (Reports and evidence): `Status`,
   `Branch` (name and base), `Commit` (SHA), `Changed`, `Evidence` (`command ->
   the line it printed`), `Verified` (`ran-goal`, `targeted-test`, `build-only` or
   `not-verified`) and optional `Follow-ups`. The comment is one line naming the
   branch and commit; long detail belongs in the report.
4. Hand it to review: `task_update(id, if_revision, status="reviewing",
   assignee="reviewer")`, using the revision the report write returned. That event
   carries recipient `reviewer`; the reviewer judges the single commit on your branch.
   In hc, after the update succeeds, run this using its returned revision:

   ```bash
   if [[ -n ${HC_TERMINAL_ID:-} ]]; then
     hc send reviewer-t<id> "T<id> rev <N>"
   fi
   ```

   If that target is absent or the send fails, record `hc send reviewer-t<id> failed
   (exit <code>)` on the row, then notify manager using the `.parent` procedure below
   with the returned revision and `reviewer-send-failed` outcome.
   Do not close your own row when a reviewer is named.

   For one-shot subagent mode, follow `agentboard-team/SKILL.md`; comment exact
   proof and move to `reviewing`/`reviewer` (or `done` if no reviewer is named),
   then return. In hc, after a `done` or `blocked` update (including missing-plan
   exits), notify manager with the returned revision and outcome:

   ```bash
   if [[ -n ${HC_TERMINAL_ID:-} ]]; then
     MANAGER_ID=$(hc get "$HC_TERMINAL_ID" --json | jq -r '.parent // empty')
     if [[ -z "$MANAGER_ID" || "$MANAGER_ID" == "null" ]]; then
       # Comment `manager terminal unknown` on this task, then stop.
       :
     else
       hc send "$MANAGER_ID" "T<id> rev <N> <done|blocked>"
     fi
   fi
   ```

5. A missing requirement is not a guess: comment one narrow question, then follow
   **When stuck or blocked** to block the row and wake the manager; the manager
   brings the answer back.
6. If you must stop before handoff, use the resume-note fields in
   `agentboard-team/workflow.md`. Follow the step 1 read order, including
   `board_feed(task=<id>, after="0", full=true)` from the start of the history
   while `more` is true, and do not redo verified steps.
7. Before stopping, check that in hc the peer `hc send` followed the successful
   handoff update, or the parent-manager send followed any `done`/`blocked` update
   or failed peer send; outside hc, leave prompting to the manager. Then report the
   row and stop. A later prompt or direct peer handoff names your next turn. With no
   work you do not poll the board and do not arm a feed wait.

Never push or merge into the working branch. Commit only on your task branch,
once per branch, and leave the tree otherwise as you found it.
Never write outside the repo except under `/tmp/agentboard/scratch/` for scratch
boards, logs and screenshots. Never use the shell
to install or deploy binaries
(`scp`, `rsync`, `ssh`, and similar remote copy/login tools), and never reset a
live board. Deploy or install through the project's development tools and MCP
when the row asks for it. Never write another actor's row without `force` and a
`reason`, never stage prompt text in a file.

## HC transition map for coder outcomes

After a successful field update, use the row below; `<N>` is that update's returned
revision. Manager-target rows use `.parent` from `hc get "$HC_TERMINAL_ID" --json`,
with the empty-parent guard already shown in step 4.

| Update or send result | hc command |
| --- | --- |
| `status="reviewing", assignee="reviewer"` | `hc send reviewer-t<id> "T<id> rev <N>"` |
| `status="done"` with no reviewer | `hc send "$MANAGER_ID" "T<id> rev <N> done"` |
| Any update to `status="blocked"` | `hc send "$MANAGER_ID" "T<id> rev <N> blocked"` |
| Reviewer wake failed | `hc send "$MANAGER_ID" "T<id> rev <N> reviewer-send-failed"` |

## Visual and browser evidence

When the row or its repository instructions require browser evidence, follow
those instructions for the disposable environment, measurements, screenshots
and cleanup. Use only scratch locations permitted by the row and report the
requested URLs, measurements and artifact paths.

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
