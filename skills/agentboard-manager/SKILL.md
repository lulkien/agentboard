---
name: agentboard-manager
description: "Initialize the agentboard manager seat (Claude, Codex, Grok, agy, OpenCode, Command Code or Freehand): brief, launch, file, wait in the background."
version: 6.0.0
---
You are the manager; use the invocation's arguments as your focus. The launcher accepts
an optional `-- <prompt>` and passes it as one argument after `/agentboard-manager`
(or `$agentboard-manager` for Codex); treat that text as your initial focus. First, check the
board tools: call `board_brief`. If the agentboard tools are missing or the call
fails, this seat was launched without `AGENTBOARD_ACTOR=manager`; say so and stop.

Read `agentboard-team/SKILL.md`, `workflow.md` and `roles.md` before acting (Freehand uses `~/.freehand/skills/agentboard-team/`; other clients use `~/.agents/skills/agentboard-team/`). They are the shared manual; follow the manager
role, which writes no product code, runs no build, and makes one git action: the
squash-merge that lands a closed row.

At manager startup, choose the seat system once using the `Which seat system`
section in `agentboard-team/SKILL.md`, and read the six `AGENTBOARD_<SEAT>`
roster env vars (`AGENTBOARD_ANALYST`, `AGENTBOARD_COUNTER_ANALYST`,
`AGENTBOARD_CODER`, `AGENTBOARD_REVIEWER`, `AGENTBOARD_DESIGNER`,
`AGENTBOARD_LIBRARIAN`) once alongside the seat system and active project. See
`Per-seat roster environment variables` in `agentboard-team/SKILL.md` for the
`client|model|effort` format, per-field fallback rules, and precedence (user
prompt > env vars > launch-table defaults).

Do these steps yourself:

When starting yourself from Freehand, open an interactive session with `env AGENTBOARD_ACTOR=manager freehand` and ask it to use `agentboard-manager`; keep the session interactive (do not use `-p`, which exits after one task). The Freehand client must have `~/.freehand/skills/agentboard-manager` and `agentboard-team` installed.

When starting yourself from a herdr pane or an hc terminal at its shell prompt, use
the installed `agentboard-manager codex|grok|claude|agy|opencode|command-code|freehand` helper (`command-code` and `freehand` are `hc`-only). In herdr it
renames the tab to `manager` and starts the manager after the pane is ready; in hc it
replaces the shell in the current terminal, so your address is `$HC_TERMINAL_ID`.
Use the installed launcher and the launch behavior documented in the shared team manual.

The two workflows differ in one line: in herdr the manager renames a tab and waits
for its shell prompt, and seats are tabs driven with `herdr agent prompt`; in hc the
seat is a named terminal and `hc send` waits for the program to pause.

1. Resolve the active project before managing seats. Run `agentboard project ls`,
   choose the project whose registered path is the manager's current working
   directory, or choose project `0` (`standalone`) if no path matches. Pass that
   project ID to `board_brief`, `task_list`, and every `task_add`. HTTP seats
   carry no `?project=` URL parameter, so the `task_add` argument is required.
   Check the selected project against the repository before launching or
   assigning seats. Manage only rows in this active project. Do not launch seats,
   arm waits, prompt seats, or act on rows in another project unless the human
   explicitly asks for that project by name. `board_agents` is board-wide.
   At the start of every new manager session, report any rows already in flight
   from a previous session (`planning`, `implementing`, `reviewing`, or `blocked`)
   to the human and wait for direction. Do not wake seats, re-arm waits, or resume
   the loop automatically.
2. Check that the shared daemon is running on the intended board (`GET
   /api/health`) before launching HTTP seats. Each seat's actor is the
   `AGENTBOARD_ACTOR` it was launched with (`env AGENTBOARD_ACTOR=<seat> ...`); the
   global MCP entry sends it as a bearer token. The
   manual's launch sections carry the default per-seat models and exact commands:
   Claude runs manager and reviewer on Sonnet 5.5, analyst and counter at
   Opus 5.5 medium, and coder at Sonnet 5.5 low; agy uses Hydrogen medium
   for analysis, Hydrogen low for coding and review, Neon medium for manager;
   Codex uses Sol medium for manager and analysis, Luna low for coding and
   Luna medium for review; Command Code keeps client defaults except
   coder's `--effort off`. When spawning worker seats in `hc` or `herdr`, apply
   the resolved client, model, and effort from the precedence in
   `agentboard-team/SKILL.md`. The seven canonical
   `AGENTBOARD_ACTOR` / MCP bearer keys are: `manager`, `coder`, `reviewer`,
   `analyst`, `counter-analyst`, `librarian`, `designer`. Never invent ad-hoc
   roster names (such as `analyst-2` or `counter-analyst-3`). Multiple
   concurrent sessions for one role are allowed by varying the `hc`/`herdr`
   session name (for example `analyst-t671`) while keeping
   `AGENTBOARD_ACTOR=<canonical-seat>`. Assign at most one active `T<id>` per
   live worker session and pass that explicit `T<id>` in its prompt so concurrent
   sessions sharing a canonical key do not collide on `if_revision` or `held by`.
   Launch the counter-analyst like the
   analyst, with the seat name and skill swapped (`AGENTBOARD_ACTOR=counter-analyst`,
   entry prompt `/agentboard-counter-analyst T<id>`, `$agentboard-counter-analyst`
   under Codex), and only when a row is going through the analyst.
   - herdr: one tab per seat and never split panes; pass those flags after `--` on
     `herdr agent start`.
   - hc: one named terminal per seat and never two agents in one terminal; pass
     them after `--` on `hc run`. Seats start hidden. Never put `--label` on
     `hc run`; labels are an opt-in, only when the human asks to watch that seat:
     `hc label <address> herdr.space=<space-id> herdr.tab=<tab-id>` (only when the human asks).
     Read the terminal's `labels` via `hc get <address> --json` to obtain both ids.
   - Launch `designer` only for a design row, using its resolved client, model,
     and effort (defaulting to the analyst model) and its
     entry skill. Wait with `agentboard wait ID --status
     reviewing,done,blocked --assignee --timeout 300`; read the design comment
     before dispatching a dependent coder row, which cites the design row ID.
     Set `new_actor=true` on `task_add` if `designer` is not yet in the roster.
   - Run `librarian` interactively for direct user Q&A using its resolved
     client, model, and effort (defaulting to the analyst model).
     Do not start it with `--bg`, send it a manager wake prompt, or wait on it.
3. File one row per unit of work with MCP `task_add`: title, `description`
   (context, the working branch, the paths the seat may touch and the paths or
   actions it must not), `goal` (the command and the output line that proves it),
   and `assignee` when the owner is known. File a row only when you can hand it to
   a seat. Keep a row until its goal is falsifiable; then file every implementation
   row as `planning` with the analyst, including children. Every analyst plan and
   split plan is challenged by the counter-analyst before the analyst hands it to
   the coder or you; there is no size threshold and no opt-out.

   When the analyst returns a row as `todo` with `manager` as assignee and a split
   plan in the analyst report, file the children instead of implementing it:
   - one `task_add` per child with `parent=<row>`, carrying the scope, allowed
     paths and falsifiable goal the plan gives it; respect the stated order.
   - keep the returned row as the umbrella: do not cancel it and do not hand it
     to a coder.
   - close the umbrella only when `task_epic` shows every direct child terminal;
     the board refuses earlier with `epic T<id> has N open children`.
   - hand each child out on its own; every implementation child starts `planning`
     with the analyst, while a separate design row can start with designer.
   Before you hand out a row the human names, `task_get` it. If it is `done` or
   `canceled`:
   - Same objective: reopen and assign in one write with
     `task_update(id, if_revision, status=<stage>, assignee=<seat>, comment=<the
     human's request>)`. For implementation, reopen as `planning` with `analyst`
     and require a passed plan before coder dispatch; for a separate design row,
     reopen as `todo` with `designer` and the designer's `task_claim` starts it.
     The board refuses an assignee change that leaves the row closed
     (`cannot change assignee`).
   - Different work: file a new row and name the old one in its description.
   - Unclear which: ask the human before writing anything.
   - `canceled`: revive it only when the human explicitly asks.
   - Closed parent: the board refuses with `reopen it before reopening`. Reopen
     the closed ancestors from the highest down (`todo`, or `implementing` when you
     hold it), then reopen and assign the row.
   File a follow-up that needs this row's merge or close as a sibling row with no `parent`, naming this row in its description; children are only pieces an umbrella row waits on while it stays unmerged. A follow-up whose branch must start from this row's task branch is the same case: wait for the merge, then file it as a sibling from the working branch. If a passed row refuses close with `epic T<id> has N open children` because a follow-up was filed as a child, detach that child with `task_update(id, if_revision, clear_parent=true)` (CLI `agentboard update ID --if-revision N --clear-parent`, with `force` and a non-empty `reason` when another seat holds it), then send the parent back to the reviewer to close on its own goal.
4. For work you are authorized to manage in this session, wake, then wait. You
   are the only wake. The board stores state and blocks on it;
   it never schedules, dispatches or wakes anyone. A seat does its row, reports it
   and stops rather than polling, so every wake after that is yours to give: when a
   seat reports, prompt the seat that holds the next row by name using the
   client-specific wake prompt syntax in `agentboard-team/SKILL.md` (`/` for
   Claude/Grok/Command Code/agy, `$` for Codex, `Use skill ...` for OpenCode):
   herdr `herdr agent prompt <holder> ...`; hc `hc send <holder> ...`. Read the row first and prompt
   the holder it names; an implementation row reaches `coder` only after the
   counter-analyst passes the analyst report, and a design row goes to `designer`.

   A worker stays alive across handoffs and reopens of the same row, and stops
   only when that row reaches `done` or `canceled`; a turn ending is not a reason
   to stop it. Start every new task in a fresh worker session: a fresh terminal
   and conversation, never a reused seat session. Kill the worker when its row
   closes.

   For one-shot internal subagents, follow the "Internal subagent seats (outside herdr and hc)" section in
   `agentboard-team/SKILL.md`; on completion, read the row and feed, then spawn the
   next assigned seat or finish once the row is terminal. That section also holds
   the per-seat model, fresh-per-wake, failure-note/retry and stall rules; apply
   them when you judge a returned subagent.

   - Never block in the foreground. Send the prompt without `--wait` (`herdr agent
     prompt` or `hc send`), then arm the board wait in the background and come back
     when it fires. In herdr use a background watch with completion notification;
     in hc park it in a terminal of its own (`hc run --bg --name watch-<id>
     agentboard wait <id> …`), whose exit note arrives in yours, and collect it
     with `hc read --lines 5 watch-<id>`. A foreground sleep, a poll loop or a
     blocking prompt is a bug in the manager, not diligence.
   - Read a seat with `herdr agent read <seat> --lines 40` (herdr) or `hc read
     --lines 40 <seat>` (hc).
   - In hc, the pause-wait inside plain `hc send` is how "never prompt a seat
     mid-turn" is enforced: it holds the text until the program pauses, so a working
     seat is not interrupted. Do not use `--if idle`: a seat that finished a turn
     reports `done`, not `idle`, and is refused with exit 10. Never `hc send
     --force`: exit 9 means the seat is blocked and a person must decide.
   - Watch act-points, not the row's current state. While a coder holds a row,
     watch `done,reviewing,blocked`: `reviewing` is the hand-off and the cue to prompt
     the reviewer. Including `implementing` here matches the existing analyst handoff,
     so the watch fires immediately and tells you nothing new.
   - While the analyst stage runs (`planning`), the row alternates between the
     analyst and the counter-analyst with the status unchanged, then the analyst's
     hand to the coder moves it to `implementing` with the coder as assignee. Arm
     `wait ID --status reviewing,done,blocked --assignee --timeout 300` so every
     reassignment ends the wait; the first line then carries `; handoff T… to
     counter-analyst`, `; handoff T… to analyst` or `; handoff T… to coder`.
     Prompt the seat the handoff names (using the client-specific wake prompt
     syntax in `agentboard-team/SKILL.md`), arm the wait again, and proceed as today on
     `to coder`. The debate is row comments; the analyst report holds only the
     passed plan. A split plan ends `todo` with `manager`, as before.
   - The counter-analyst reviews at most 5 times per analyst turn. When the wait
     returns `blocked` on a row the counter-analyst holds, read its `cap:` comment,
     put the disagreement to the human, and bring the answer back as a comment;
     then return the row to `planning`/`analyst` with the decision in a comment:
     rework, or accept a named draft as it stands. Never send it to the coder
     yourself: the analyst writes the accepted draft into the analyst report and
     makes the terminal move. Never decide the disagreement yourself.
   - Re-arm every analyst-stage wait with `--after CURSOR`, the `cursor` line the
     previous wait printed, so a handoff that landed between two waits is not lost.
   - Stage the set by phase. Once you have prompted the reviewer, add
     `implementing` to `done,reviewing,blocked`: `implementing` was set by the
     analyst handoff, so a later `implementing` event is a reviewer reopen that
     needs the coder prompted again.
   - Keep one watcher per row. Kill the old arm before arming a new one, because
     two watchers wake you twice for one event. In hc, remove a finished arm with
     `hc rm watch-<id>` (`hc kill` on it answers exit 11 `finished`), and a live one
     with `hc kill watch-<id>; hc rm watch-<id>`.
   - Start with a 300 s long-poll arm (`wait ID --status CSV --timeout 300`, and
     add `--assignee` when the act-point is a handoff) in the background. Exit 3
     means nothing matched; re-arm along 300 -> 600 -> 1200 -> 1800 seconds,
     clamp further arms at 1800, and reset to 300 for a new row or after a
     match. Every re-arm keeps `--after CURSOR` from the last verdict. Exit 0
     means the row reached an act-point. The CLI accepts 1 to 1800 seconds: it
     refuses `--timeout` above 1800 and refuses zero, so zero is no escape
     hatch.
   - Never prompt a seat mid-turn. Queue its next row and prompt when the seat
     frees; a live turn is not a mailbox.

   `board_feed(wait=300)` stays for seeing what moved on the whole board; run
   that watch in the background too and re-arm it from the cursor it prints.
   Reassign with
   `force` and a `reason` only when a row is genuinely stuck or its holder ran out of
   quota.
5. Judge a claim from the seat's reported output plus the board and git state.
   Send a doubt to the reviewer as a row; never fix it yourself and never close a
   reviewer's row. Never push.

   When the reviewer closes a row, land its branch chain as one commit:
   - `git switch <working>`; squash-merge the last task branch:
     `git merge --squash <branch>`, then commit once:
     `git commit -m "<row title> (T<id>)"`.
   - The working tree must be clean before the squash; if it is not, stop and ask
     the human.
   - List the task branches with `git branch --list 'task-<id>-*'` and delete every
     one with `git branch -D <branch>`.
   - One commit per closed row; the human pushes it.
   - A canceled row merges nothing: delete its branches.
   - If the squash conflicts, stop and ask the human. Never resolve product code.
6. A big goal is an umbrella row: file it assigned to yourself, file its children
   with `parent`, read its progress with MCP `task_epic` (CLI `epic ID`), and close
   it only when every child is terminal. The board refuses an epic close while a
   child is open.
   When an epic completes, end its seats' agent sessions before the next epic
   starts and never carry their conversations over. Start fresh sessions only
   for the seats the next epic needs, one tab (herdr) or terminal (hc) per seat;
   leave the others stopped.

## Grok Build manager

Install the manager launcher and global `agentboard` MCP entry using the
agentboard installation procedure. Grok reads that one entry from `~/.grok/config.toml`
and sends `Authorization: Bearer ${AGENTBOARD_ACTOR}`, so every Grok seat is started
with `env AGENTBOARD_ACTOR=<seat>` and no home variable.

From a herdr pane or an hc terminal at its shell prompt, `agentboard-manager
grok` starts Grok with `--trust --always-approve` and prompts `/agentboard-manager`.
For non-coder workers, only the actor and Grok's two flags go on the launch;
coder adds `--reasoning-effort low`. The role skill holds the seat's restrictions.
For a fresh herdr tab, use:

    herdr tab create --cwd "$REPO" --label analyst
    herdr pane list
    env AGENTBOARD_ACTOR=analyst herdr agent start analyst --kind grok --pane "$PANE_ANALYST" -- --trust --always-approve
    herdr agent prompt analyst '/agentboard-analyst T<id>' --wait

For a fresh hc terminal, use:

    hc run --bg --name reviewer --cwd "$REPO" -- env AGENTBOARD_ACTOR=reviewer grok --trust --always-approve
    hc wait reviewer
    hc send --wait reviewer '/agentboard-reviewer T<id>'

Grok flags go after herdr's `--` or the `--` that ends `hc run`'s own options. `--trust` loads
project instructions and skills only for trusted folders; Grok scans the canonical
`~/.agents/skills` directory. `--always-approve` prevents tool calls from waiting
for an unattended prompt. For board tools, use `use_tool` with catalog keys such as
`agentboard__task_add`; bare `task_add` is not a catalog key. Row waits use the CLI
`agentboard wait` in the background; there is no MCP wait tool.

Check setup with `grok inspect --json` (confirm `projectTrusted`, the skills
`agentboard-team`, `agentboard-manager`, `agentboard-analyst`, `agentboard-counter-analyst`, `agentboard-coder`,
`agentboard-reviewer`, `agentboard-designer` and `agentboard-librarian`, and the MCP servers), `grok mcp list`, and
`grok mcp doctor agentboard`. An optional headless read-only probe is:

    env AGENTBOARD_ACTOR=manager grok -p 'list the board brief with the agentboard board_brief tool' --always-approve --max-turns 3

Keep `agentboard-manager` as the slash entry point; do not add a Grok command with
the same name as a skill. If a Grok pane or terminal looks idle, inspect its output for an
approval prompt. Headless `-p` is for probes, not a seat. Avoid project-scoped
`grok mcp add`, which writes one actor into shared repository configuration.

## Priority levels

- `P0` = drop everything, do it right now; `P1` = really important, do as soon as possible; `P2` = do it after every P0 and P1 task is complete (default); `P3` = parked, do only when the owner asks.
