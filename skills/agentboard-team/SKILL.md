---
name: agentboard-team
description: "Use when running a team of CLI agents on the agentboard, or working one board task."
version: 5.0.0
license: MIT
platforms: [linux, macos]
---
# agentboard manual

The board holds the work: tasks, statuses, owners, comments and an event feed.
It is one LMDB directory. CLI calls open it directly; one resident `agentboard daemon`
serves HTTP MCP and the dashboard, with the file lock keeping writers honest.

Pages here:

- this manual: the board, the seats, the launcher, the wake loop, the twelve tools
- `workflow.md`: how a task moves and who moves it
- `roles.md`: the five core seats and the designer and librarian situational seats: what each may run and never does

Each seat has a one-page entry skill of its own: `agentboard-manager`, `agentboard-analyst`,
`agentboard-counter-analyst`, `agentboard-coder`, `agentboard-reviewer`,
`agentboard-designer`, `agentboard-librarian`. Protocol details and role boundaries are documented in this shared manual.

## The board

- One directory per board: `$AGENTBOARD_DB`, else
  `~/.local/state/agentboard/lmdb`. `agentboard path` prints the resolved one.
- A seat writes as its canonical key: CLI uses `AGENTBOARD_ACTOR` or `--actor`;
  MCP uses the `Authorization: Bearer <seat>` header, filled from
  `AGENTBOARD_ACTOR`. The seven canonical keys are `manager`, `coder`,
  `reviewer`, `analyst`, `counter-analyst`, `librarian`, and `designer`.
- Names identify a seat; they are not a credential. Unrecognized actor names
  are refused by CLI mutations and the MCP bearer/path endpoints.
- Multiple concurrent sessions for one role may use distinct `hc`
  session names (for example `analyst-t671`), but their `AGENTBOARD_ACTOR` and
  bearer token must remain the canonical role key. The manager assigns at most
  one active `T<id>` per live worker session, and each worker claims/works only
  its explicitly assigned `T<id>` (never id-less `task_claim`) so `if_revision`
  and `held by <actor>` prevent concurrent write conflicts.
- Every CLI seat and the daemon point at the same `AGENTBOARD_DB`. Different
  directories are different boards that cannot see each other.
- Stop the daemon before `agentboard reset`, `agentboard grow` or board migration; its lifetime lock
  makes either operation refuse while it is running. Start it again afterward.
- `AGENTBOARD_MAP_SIZE_MB` (default 1024) sets creation size; stop every client and
  use `agentboard grow --map-size-mb MB` to enlarge an existing board.

## The seats

| Seat | Writes as | Entry skill | Job |
| --- | --- | --- | --- |
| manager | `manager` | `agentboard-manager` | file rows, read the board, hand rows out, quota, decide with the human |
| analyst | `analyst` | `agentboard-analyst` | read and plan; settle the plan with the counter-analyst, then hand the row to the coder |
| counter-analyst | `counter-analyst` | `agentboard-counter-analyst` | research the row independently, argue against the plan, pass it or send it back |
| coder | `coder` | `agentboard-coder` | implement one row, verify it, hand it to review |
| reviewer | `reviewer` | `agentboard-reviewer` | read the work and judge it; close or reopen the row |
| designer | `designer` | `agentboard-designer` | handle UI/UX design rows when needed |
| librarian | `librarian` | `agentboard-librarian` | answer user questions and file discovered issues |

Designer and librarian are optional situational seats; the five core seats remain
the default workflow. See `roles.md` for their boundaries and `workflow.md` for
how they participate.

Nothing in the binary starts processes, and nothing in the board enforces these
roles: they are the team's contract. What the board enforces is narrower — a stale
revision, a row held by someone else, a forced write with no reason — and each
refusal is what makes a broken contract visible. `roles.md` has the detail.

## Which seat system

The platform answers this, and the manager reads it once at startup, in this order:

1. Any `HC_*` variable is set: the manager is inside hc. Each seat becomes its own
   named terminal.
2. Else use host builtin subagents as one-shot seats, following the internal
   subagent section below.

In hc, use the agent kind the user specified, or the client from a
seat's `AGENTBOARD_<SEAT>` env var when set. If neither specifies a kind, ask;
use the launch table's seat-specific model and effort defaults for every client
unless overridden by `AGENTBOARD_<SEAT>` or an explicit user prompt. No variable
of our own chooses the seat system, and `herdr-app status` only says whether the
person's window is open — a question for watching, not for picking a workflow.

## Per-seat roster environment variables

The manager reads six optional worker-seat environment variables once at startup
alongside the seat system and active project, and applies the resolved client,
model, and effort when spawning worker seats in `hc`:

- `AGENTBOARD_ANALYST`
- `AGENTBOARD_COUNTER_ANALYST`
- `AGENTBOARD_CODER`
- `AGENTBOARD_REVIEWER`
- `AGENTBOARD_DESIGNER`
- `AGENTBOARD_LIBRARIAN`

Each variable uses the pipe-delimited format `client|model|effort` with exact
client (`claude`, `codex`, `agy`, `grok`, `opencode`, `command-code`,
`copilot`, `freehand`), model, and effort IDs (for example `freehand|gpt-6-sol|medium`).
Trailing fields are optional and resolve per field:

- `client|model|effort` uses the explicit `client`, `model`, and `effort`.
- `client|model` keeps the explicit `client` and `model`, and fills only the
  missing `effort` from that client's seat default in the launch table (or leaves
  effort at the client's configured default when unpinned, such as Freehand or
  Command Code non-coder).
- `client` keeps the explicit `client` and fills both `model` and `effort` from
  that client's seat defaults in the launch table (or leaves unpinned fields at
  the client's configured default rather than fabricating an ID).

Precedence: an explicit user prompt in the session overrides
`AGENTBOARD_<SEAT>` env vars, which override launch-table defaults (or
client-configured defaults when unpinned).

## Launch a team (hc, one terminal per seat)

One agent per terminal. Never start two agents in one terminal: it is one seat's
workspace, and the manager keeps its own. Every worker gets a terminal of its own,
named after the seat. Keep parent-exit notifications enabled (do not pass
`--no-notify` or `--no-parent`) so worker crashes alert the manager. When coder
and reviewer tasks run concurrently in this repository, create a detached worktree
per task at the working branch and use it as that task terminal’s `--cwd`.

To start the manager in the current hc terminal, run the installed
`agentboard-manager codex|grok|claude|agy|opencode|command-code|freehand|copilot [-- <prompt>]` helper from its shell prompt. It
replaces that shell with the selected manager, so the manager's address is
`$HC_TERMINAL_ID`.

The models and efforts are the table above; the same no-home, no-profile, no-deny
rule applies.

```bash
export REPO=/path/to/repo
# For each concurrent task, isolate its branch in its own checkout:
# git worktree add --detach "$WT" <working-branch>
# set WT to that task worktree; coder/reviewer launches below use --cwd "$WT"

# Claude seats (interactive clients take the first prompt positionally)
hc run --bg --name analyst-t<id> --cwd "$REPO" -- env AGENTBOARD_ACTOR=analyst claude \
  --model claude-opus-5-5 --effort medium --dangerously-skip-permissions '/agentboard-analyst T<id>'
hc run --bg --name counter-analyst-t<id> --cwd "$REPO" -- env AGENTBOARD_ACTOR=counter-analyst claude \
  --model claude-opus-5-5 --effort medium --dangerously-skip-permissions '/agentboard-counter-analyst T<id>'
hc run --bg --name coder-t<id> --cwd "$WT" -- env AGENTBOARD_ACTOR=coder claude \
  --model claude-sonnet-5-5 --effort low --dangerously-skip-permissions '/agentboard-coder T<id>'
hc run --bg --name reviewer-t<id> --cwd "$WT" -- env AGENTBOARD_ACTOR=reviewer claude \
  --model claude-sonnet-5-5 --effort medium --dangerously-skip-permissions '/agentboard-reviewer T<id>'

# For generic client recipes, set SEAT_CWD="$WT" for coder/reviewer and
# SEAT_CWD="$REPO" for analyst/counter-analyst.
# Grok has no inline interactive prompt; start it, wait for boot, then send.
hc run --bg --name <seat>-t<id> --cwd "$SEAT_CWD" -- env AGENTBOARD_ACTOR=<seat> grok --trust --always-approve

# Codex seats; --no-daemon is mandatory for addressable child processes.
hc run --bg --name analyst-t<id> --cwd "$REPO" -- env AGENTBOARD_ACTOR=analyst codex --no-daemon \
  --model gpt-6-sol -c model_reasoning_effort=medium --dangerously-bypass-approvals-and-sandbox '$agentboard-analyst T<id>'
hc run --bg --name counter-analyst-t<id> --cwd "$REPO" -- env AGENTBOARD_ACTOR=counter-analyst codex --no-daemon \
  --model gpt-6-sol -c model_reasoning_effort=medium --dangerously-bypass-approvals-and-sandbox '$agentboard-counter-analyst T<id>'
hc run --bg --name coder-t<id> --cwd "$WT" -- env AGENTBOARD_ACTOR=coder codex --no-daemon \
  --model gpt-6-luna -c model_reasoning_effort=low --dangerously-bypass-approvals-and-sandbox '$agentboard-coder T<id>'
hc run --bg --name reviewer-t<id> --cwd "$WT" -- env AGENTBOARD_ACTOR=reviewer codex --no-daemon \
  --model gpt-6-luna -c model_reasoning_effort=medium --dangerously-bypass-approvals-and-sandbox '$agentboard-reviewer T<id>'

# agy first prompt is supplied with -i at launch.
hc run --bg --name <seat>-t<id> --cwd "$SEAT_CWD" -- env AGENTBOARD_ACTOR=<seat> agy \
  --dangerously-skip-permissions --model <seat-model> -i '/agentboard-<seat> T<id>'

# OpenCode first prompt is supplied with --prompt at launch.
hc run --bg --name <seat>-t<id> --cwd "$SEAT_CWD" -- env AGENTBOARD_ACTOR=<seat> \
  OPENCODE_CONFIG_CONTENT='{"model":"opencode/deepseek-v4.1-flash-free"}' \
  opencode --standalone --auto --prompt "Use skill agentboard-<seat>. Work row T<id>"

# Command Code first prompt is positional.
hc run --bg --name <seat>-t<id> --cwd "$SEAT_CWD" -- env AGENTBOARD_ACTOR=<seat> command-code \
  --skip-onboarding --trust --dangerously-skip-permissions \
  "/agentboard-<seat> T<id>"

# Copilot first prompt is supplied with -i at launch; COPILOT_ALLOW_ALL=true trusts the worktree.
hc run --bg --name <seat>-t<id> --cwd "$SEAT_CWD" -- env AGENTBOARD_ACTOR=<seat> COPILOT_ALLOW_ALL=true copilot --yolo -i '/agentboard-<seat> T<id>'

# Only Grok and Freehand need the boot handshake; use their per-task terminal name.
hc wait <seat>-t<id>
hc send --wait <seat>-t<id> '/agentboard-<seat> T<id>'   # '$agentboard-<seat> T<id>' for Codex

```

Use one terminal per task (`<seat>-t<id>`), while `AGENTBOARD_ACTOR` remains the canonical seat name. In hc, start the counter-analyst alongside the analyst at planning start; start the reviewer alongside the coder at implementing start when a reviewer is named. Start only the seats the work needs: a reviewer with nothing to review is a
terminal that idles. By default, pick one kind per team; do not mix Claude and
Codex rows of the table in one launch unless `AGENTBOARD_<SEAT>` or the human
asks.

Wake every seat with a plain `hc send`, never `--if idle`: it accepts only `idle` or
`working`, and a seat that finished a turn reports `done`, so it is refused with exit
10 and nothing is typed. Plain `hc send` waits for the program to pause, which is what
keeps a live turn from being interrupted. `hc wait <seat>` first on a booting seat,
then send with `--wait`, as proof it landed. A
`started:false` reply is the other case: the text went in and the program did not
start working. The manager's later wake prompts go without `--wait` (it never
blocks) and are checked with `hc read --lines 40 <seat>`. If a prompt does not turn
the agent busy, read the terminal before sending again.

 hc reads a
seat's status only from OSC 7501, and Command Code does not emit it
(unlike an agy or Claude seat), so hc reports no status for a Command Code seat and
`hc wait <seat>` / `hc send --wait` wait for exit rather than for a turn to end. Wait
on the board for those seats. A terminal signal is only a prompt; board status is authoritative (`task_get` or
`board_feed`).

Seats start hidden. No `--label` goes on `hc run` unless the human asks to watch
that seat; the recipes above carry none. The opt-in is one line:
`hc label <address> herdr.space=<space-id> herdr.tab=<tab-id>` (only when the human asks). Copy both ids from
the manager's own terminal with `hc get <its address> --json` (the `labels` field);
`herdr-app do agent.focus --terminal <address>` then shows a seat that has both.

## Harness map

An index to what is documented elsewhere, not a second copy of it. Flags are in the
launch recipes above; use the agentboard installation procedure for client setup.

| Client | Seats | Start | Actor wiring | Permission posture | Seat skill |
| --- | --- | --- | --- | --- | --- |
| Claude | five core; designer on demand; librarian interactive | hc `hc run --bg --name <seat>-t<id> -- env AGENTBOARD_ACTOR=<seat> claude <first-prompt>`; manager via `agentboard-manager claude` in hc | global `agentboard` entry (`claude mcp add-json -s user`), header `Bearer ${AGENTBOARD_ACTOR}` | `--dangerously-skip-permissions` | `/agentboard-<seat>` |
| Codex | five core; designer on demand; librarian interactive | hc with `codex --no-daemon`; manager via `agentboard-manager codex` in hc | global `[mcp_servers.agentboard]` (`codex mcp add`), `bearer_token_env_var = "AGENTBOARD_ACTOR"` | `--dangerously-bypass-approvals-and-sandbox` | `$agentboard-<seat>` |
| Command Code | five core; designer on demand; librarian interactive; hc only | `agentboard-manager command-code`; hc `hc run --bg --name <seat>-t<id> -- env AGENTBOARD_ACTOR=<seat> command-code --skip-onboarding --trust --dangerously-skip-permissions <first-prompt>` | global `~/.commandcode/mcp.json` entry (`command-code mcp add-json -s user`), header `Bearer ${AGENTBOARD_ACTOR}` | `--dangerously-skip-permissions` | `/agentboard-<seat>` |
| Grok | five core; designer on demand; librarian interactive | hc; manager via `agentboard-manager grok` | global entry (`grok mcp add -s user`), header `Bearer ${AGENTBOARD_ACTOR}` | `--trust --always-approve` | `/agentboard-<seat>` |
| agy | five core; designer on demand; librarian interactive | hc `hc run --bg --name <seat>-t<id> -- env AGENTBOARD_ACTOR=<seat> agy -i <first-prompt>`; manager via `agentboard-manager agy`; first prompt in `-i`, no typing helper | global `agentboard mcp-stdio` entry (`agy mcp add agentboard <binary> mcp-stdio`), which reads `AGENTBOARD_ACTOR` from the launch environment | `--dangerously-skip-permissions` | `/agentboard-<seat>` |
| Copilot | five core; designer on demand; librarian interactive | hc `hc run --bg --name <seat>-t<id> -- env AGENTBOARD_ACTOR=<seat> COPILOT_ALLOW_ALL=true copilot --yolo -i <first-prompt>`; manager via `agentboard-manager copilot`; first prompt in `-i`, no typing helper | global `agentboard mcp-stdio` entry (`copilot mcp add agentboard -- <binary> mcp-stdio`), reads `AGENTBOARD_ACTOR` from the launch environment | `--yolo`; `COPILOT_ALLOW_ALL=true` also trusts the working directory, so it loads that directory's hooks, MCP servers and plugins | `/agentboard-<seat>` |
| Freehand | interactive sessions; manager via `agentboard-manager freehand` (hc only); workers: `env AGENTBOARD_ACTOR=<seat> freehand`, then ask it to use `agentboard-<seat>` | HTTP entry (`freehand mcp add agentboard --url ... --header 'Authorization=Bearer ${AGENTBOARD_ACTOR}'`); native skills in `~/.freehand/skills` | Freehand approval policy | `/agentboard-<seat>` |
| OpenCode | five core; designer on demand; librarian interactive; `--standalone` required | See OpenCode recipe above; manager via `agentboard-manager opencode` | global `agentboard` entry | `--auto` | See launch recipe |
| Internal subagent | any seat, one-shot | the host's Agent call, when no `HC_*` variable is set | CLI with `--actor <seat>` (see the subagent section) | the host's | the seat's entry skill, named in the prompt |

By default, model and effort by seat come from the launch table for Claude, agy,
Codex and Command Code (subject to `AGENTBOARD_<SEAT>` and explicit user prompt
overrides); designer and librarian follow the analyst row by default. Grok coder
adds
`--reasoning-effort low`. agy gives analyst, counter-analyst, designer and librarian
`gemini-4-hydrogen-medium`, coder and reviewer `gemini-4-hydrogen-low`, and manager
`gemini-4-hydrogen-medium`. Command Code coder pins `--effort off`. Copilot pins no model or effort (its default model; `copilot|model|effort` in `AGENTBOARD_<SEAT>` adds `--model` and `--reasoning-effort` only when set, and an inherited `COPILOT_MODEL` would pin one). Copilot emits OSC 7501, so hc reports its status like agy and Claude.
agy needs a one-time onboarding (terms and data-use screen) done by a human, and its working directory must be listed in `trustedWorkspaces` in `~/.gemini/antigravity-cli/settings.json`; the installer never writes either. Install the shared skills with the agentboard skill installer, then launch seats using the recipes above.

## Register a seat's MCP server

Start `agentboard daemon` on the board before launching HTTP seats. Its default
address is `127.0.0.1:8765`; `GET /api/health` shows the board path and instance.
The agentboard installer registers one global `agentboard` entry per client at
`http://127.0.0.1:8765/mcp` through the client's own `mcp add` command. The daemon
takes the actor from the request's `Authorization: Bearer <actor>` header, and each
client fills that header from `AGENTBOARD_ACTOR` in the environment the seat was
launched with. A seat launched without `AGENTBOARD_ACTOR` therefore has no usable
agentboard server; its role skill's first step checks that the board tools answer.
If the CLI uses a custom `AGENTBOARD_DB`, configure the same absolute path for the
optional systemd user unit, which the installer links but never enables or starts.

The installer delegates global skill installation to the `skills` CLI for supported targets and links Freehand skills directly into `~/.freehand/skills`; Copilot's skills come through the `universal` target. Freehand should be run interactively; `-p` is one-shot. The manager
launcher and optional service unit are part of the agentboard installation.

## Wake loop

There is no push channel. The board records assignments and outcomes but never
starts or wakes an agent. A seat works its assigned row and uses `hc send` after a
successful handoff; seats do not poll for work. In one-shot mode the manager prompts
the next seat after reading the board. In hc, workers wake the next seat directly
and notify the manager at terminal outcomes or when manager action is needed.

The manager does not arm `agentboard wait`, `feed --wait` or a watcher terminal.
It checks active tasks every 30 minutes (timer/schedule) and whenever a worker
notifies it. On a periodic check, inspect `board_brief`, `task_list`, and the
relevant seat with `hc get <seat> --json` and `hc read --lines 20 <seat>`. If work is
active, sleep until the next worker notification or scheduled check; if a row has
no working holder, prompt the assigned worker or recover/report the row. For an
initial `implementing` handoff, the analyst notifies the manager when the coder
terminal is not yet started; the manager creates the task worktree when concurrency
requires one and starts `coder-t<id>` (plus the named reviewer).

In hc, the direct handoffs are:

- Analyst to `counter-analyst-t<id>` for draft and answer rounds; after pass, to
  `coder-t<id>` if already started and to the manager so an unstarted coder can be
  launched. Analyst also notifies manager on split return or blocker.
- Counter-analyst to `analyst-t<id>` on pass/objections; to manager at cap/blocker.
- Coder or designer to `reviewer-t<id>` on review handoff; to manager when no
  reviewer is named, a send fails, or the row is blocked.
- Reviewer to `coder-t<id>` on reopen, `analyst-t<id>` at the implement cap, and
  manager on done or blocked.

Only assignments carry `recipient`; a comment or status change does not wake a
terminal. `hc send` is therefore a prompt, not a board event. After each successful
status/assignee update, use its returned revision in `hc send <seat>-t<id> "T<id>
rev <N>"`. If the recipient is not running, notify the manager rather than treating
the board as a delivery queue.

`agentboard wait` remains a CLI-only command for explicit CLI use; MCP has no wait
tool. For authoritative current state use `task_get`, `board_brief` and `task_list`.
Feed cursors remain `<instance>:<seq>`; `--after 0` replays the event history. Read
feeds unfiltered when interpreting comments because comments carry no recipient.

## Internal subagent seats (outside hc)

This is the one-shot path for internal subagents; the hc path above stay
available for dedicated CLI seats. Give each subagent its seat name, task ID, the
shared board directory, and that seat's entry skill. Spawning the subagent is the
wake. It works one row and returns; its completion notice tells the manager to
read the row and its feed, then spawn the next assigned seat or finish if the row
is terminal. In this mode, do not start a tab or terminal for the seat, wait on the board,
poll, or keep a per-seat queue.

Supervise the subagents in prose; the binary adds no lease, heartbeat, stuck
timeout or auto-retry.

- Spawn each seat with the launch table's model and effort (the Agent call's
  `model`/`effort` for Claude; the documented profile and model for Codex).
- Spawn a fresh subagent on every wake. The row is the whole scope: no pasted
  chat history.
- Judge stalls by side effects: `board_agents` last activity, the row's feed, and
  `git status`. Pane or terminal output alone is not evidence (see `references/hc-mechanics.md`). Account for every
  seat you spawned.
- If a subagent returns and the row did not move and carries no handoff comment,
  comment a failure note on the row (what you saw, the likely cause) and retry by
  cause: the same brief after a drop, a narrower row after a context limit,
  another model after a tool error ("another model" is the other kind's row of
  the launch table). After 2 retries set the row `blocked` with the question for
  the human, using `force` and the retry history as the `reason`: a plain status
  write refuses while the seat still holds the row.

The host session's agentboard MCP server keeps its configured actor, often
`manager`. Internal subagents that share that session can pass the optional
canonical `actor` argument on `task_add`, `task_update`, `task_claim`, and
`task_comment`; when MCP is unavailable to a subagent, use the CLI with its own
seat actor and the manager's board directory:

```bash
agentboard --db DIR --actor coder comment ID --body "text"
AGENTBOARD_DB=DIR AGENTBOARD_ACTOR=coder agentboard comment ID --body-file PATH
AGENTBOARD_DB=DIR AGENTBOARD_ACTOR=coder agentboard update ID --if-revision N \
  --coder-report-file PATH
```

`--body-file -` reads the comment from stdin. A positional comment body is not
accepted. Long-form detail goes in the seat report through `update --<seat>-report`
(same `--<seat>-report-file PATH|-`); a comment stays one handoff line. Reads may
use the shared MCP server, and a full-text task lookup now shows the reports along
with the other stored fields, but never the comments. Before reviewing or resuming
work, read the task's complete event history with the CLI feed, following the
printed cursor while `more true`:

```bash
agentboard --db DIR --actor reviewer feed --task ID --after 0 --full
```

## Twelve tools, same store as the CLI

| Tool | Use |
| --- | --- |
| `task_add` | file work; assigns on creation when you name an assignee |
| `task_list` | status, assignee, parent, project; `all=true` includes closed rows |
| `task_get` | one task and its revision; `full=true` for stored text and reports; `fields` selects task fields |
| `task_epic` | umbrella row, direct-child counts and done/total progress |
| `task_update` | fields, status, owner, reports; needs `if_revision`; `force`+`reason` to override; `release` to return a held row to `todo` |
| `task_claim` | next ready task, or one by id |
| `task_comment` | append context; never moves the revision |
| `board_feed` | events after a cursor, filters, `wait`; `full=true` for whole bodies |
| `board_brief` | open epic progress, unparented active work, then project status counts; accepts `project`; `all=true` includes fully closed terminal epics |
| `board_agents` | roster with last activity and last task |
| `board_project_delete` | remove a project after moving every linked task |
| `board_agent_delete` | remove a roster entry with no open work |

CLI parity: `add`, `ls`, `get`, `epic`, `update`, `claim`, `comment`, `feed`, `wait`,
`brief [--project ID]`, `agents`, `project`, `path`, `reset --yes`,
`grow --map-size-mb MB`, `daemon`, `mcp-stdio`. `ls` and `brief`
scope to the selected project: explicit ID, then `AGENTBOARD_PROJECT`, then a registered
project path matching the current directory; otherwise they show the whole board.
Project `0` is called `standalone`; it is part of the board and its name and ID
are fixed.
The manager runs `agentboard project ls`, selects the row whose path matches its
current working directory or project `0` when none matches, and passes that
project on every `task_add`. The argument is required for HTTP seats because
they carry no `?project=` URL parameter. `task_add` refuses without a resolved
project, and `clear_project` refuses; move tasks to another project before
deleting their current project.
Exit codes: `0` ok, `1` refused, `2` usage,
`3` no ready tasks or a wait timeout.

Use `task_epic` (CLI `epic ID`) to read an umbrella's direct children as status
counts and done/total progress. Any task with children is an epic; nested epics
also appear in `board_brief`. Brief puts epic progress first, unparented active
work next, and scoped status counts last. The manager passes the selected project
to `board_brief`; adapters resolve it from an explicit ID, `AGENTBOARD_PROJECT`,
or a registered project path matching the current directory, in that order. With
no match, the whole board is summarized. `board_agents` remains board-wide. Close
or drop all direct children before
closing an umbrella; force does not bypass that store rule. Creating or reparenting
a child under a done or canceled parent refuses, even with force. To attach more
work, the manager must change that parent back to an open status and retry the
attachment. This never happens automatically.

## Rules for every agent

- The board is the only status channel. No `NOTES.md`, no `STATUS.md`.
- Worker output style (`analyst`, `counter-analyst`, `coder`, `reviewer`, `designer`):
  you work for the board, not a person, and the human almost never reads your
  session. In worker chat and routine handoff comments, do not think aloud or
  narrate: answer first, then reason, then next step, using short sentences with
  no greeting, hedging, recap, or closing line. Stay on the problem and the row;
  say what was done and what proved it, keeping code, commands, paths, errors, and
  numbers exact. Put long implementation or proof detail in a seat report where
  one exists (required draft, objection, and design-spec comments are exempt).
  `librarian` is exempt (talks to the human); `manager` follows this rule when
  reporting to a seat, not to the human.
- The task row is the prompt: `task_get` returns `description` and `goal` verbatim.
  Do not stage prompt text in files.
- Write through the MCP tools, not by shelling out to `agentboard`.
- Prefer MCP over shell for reading and searching: git through the `git` command,
  the web through `ferris-search`, the board through the agentboard tools. Shell is
  not banned: builds, tests, installs and the commands a goal names run there, and
  a command with no MCP equivalent is fine. Keep `grep`, `cat`, `sed`, `find` and
  `ls` for the cases MCP cannot answer, not as the default reading path.
- Code: `codebase-memory-mcp` for symbols, callers, call paths, impact and outlines
  (`search_graph`, `trace_path`, `get_code_snippet`, `get_file_outline`,
  `detect_changes`); `rg` for literals, regexes, stale-text and rename sweeps, docs
  and non-code files. The index does not follow edits: before the first graph call
  and after your own edits, call `index_repository` with `repo_path` set to the
  repository root and no `mode`, then use the project name it returns. If a
  `codebase-memory-mcp` call fails, name it and fall back to `rg`.
- In the shell, prefer `rtk <cmd>` when `command -v rtk` succeeds; use the plain
  command when rtk is missing. If rtk output is unusable (empty when output was
  expected, contradicts its exit code, or garbled), rerun with `rtk bypass <cmd>`.
  Keep proof commands and their output plain, including test/build gates and any
  goal's evidence command; also keep `agentboard`, `hc`, `codex`, and git
  writes (`switch`, `branch`, `commit`) plain. rtk changes output, not permissions:
  a seat's limits are the ones its role skill states; no sandbox applies under
  the actor launches above.
- Any worker unable to proceed must comment the cause and attempt to set the row
  `blocked`; this includes wrong or dirty checkouts, missing plans or requirements,
  a reached cap, and tool/environment failures. For the hc parent lookup and the
  success-versus-refusal wake (`blocked` or `blocked-update-refused`), follow
  `workflow.md`, **Questions and blockers**. If the parent is missing, comment
  `manager terminal unknown` and stop. Outside hc, report the blocker to the
  manager; ask one narrow question when a requirement is missing.
- `done` means verified. Put the real command output in the coder report, not in a
  comment.
- Touch only your task. Do not run suites or installs the goal does not name.
- A probe that touches a board uses a scratch one:
  `AGENTBOARD_DB=$(mktemp -d)/b agentboard ...`.
- Implementation lives on `task-<id>-analyst-<n>-implement-<m>`, one commit per
  branch. A reopened row gets a new branch from the previous implement branch, and
  there is no `implement-4`: the cap returns the row to the analyst.
- Never push. The manager squash-merges a done row's chain into the working
  branch as one commit and deletes the task branches; the owner pushes.
- A follow-up that needs a row merged or closed is a sibling with no `parent`; children are only pieces an umbrella waits on while it stays unmerged (workflow.md, `Children and siblings`).

## Handoff and quota

A handoff is one assignment: `task_update(id, if_revision, assignee="next-actor")`.
The event carries `recipient`, which names the next seat; the board itself never
wakes it. The manager prompts in one-shot mode. In hc, the outgoing worker sends
the assigned peer directly after the update and notifies the manager when it needs a
launch or decision. Move the status in
the same call: `reviewing` with `assignee="reviewer"`, `implementing` back with
`assignee="coder"` below the cap, or `planning` with `assignee="analyst"` when the
third implement turn is found short. The coder's branch is
`task-<id>-analyst-<n>-implement-<m>`; the handoff names it and its one commit in
the coder report, and the comment names the report.

An analyst that finds the row too big does not hand it on: after the counter-analyst
passes its split plan it returns `todo`/`manager` with that plan in the analyst
report, and the manager files the children under that row, which stays the umbrella.
`workflow.md` (The counter-analyst) has the pass rule.

When a holder is gone for good — out of quota, or its seat session is replaced —
send the row back instead of handing it over:

```bash
agentboard get 12                                     # revision 3, held by coder
agentboard update 12 --if-revision 3 --release --force --reason "the coder seat is gone"
```

One call, one event: the row is `todo` with nobody on it, ready for `claim` again.
The holder itself releases without `--force`; every other name needs the force and
the reason, so nobody strips a live holder's row by accident.

When a holder session is exhausted or stuck and must be replaced, stop the old
process first, then start a fresh `AGENTBOARD_ACTOR=coder` session (with a
distinct `hc` session name) to resume the row, and tell the replacement
which artifact to resume from.

A seat that must stop before its handoff comments a resume note first: state, the
task branch and its commit, what is verified, next step, any uncommitted paths, and
what a replacement must not redo. A replacement reads
`board_feed(task=ID, after="0", full=true)` (CLI `feed --task ID --after 0
--full`) before acting, follows the printed cursor while `more` is true, and does
not redo steps already marked verified.

## Priority levels

- `P0` = drop everything, do it right now
- `P1` = really important, do as soon as possible
- `P2` = do it after every P0 and P1 task is complete (default)
- `P3` = parked, do only when the owner asks
