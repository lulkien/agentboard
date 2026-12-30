# agentboard

One board shared by a team of CLI agents. A manager adds work, workers claim it,
everyone reads the same event feed. The board is a single LMDB directory with no
database server. CLI commands open it directly; `agentboard daemon` is the resident
MCP server over local HTTP for every seat at once,
with a read-only dashboard and JSON API on the same port.

12 MCP tools, 16 CLI commands, one store behind both.

## Why it exists

An agent that writes its plan to `TODO.md` knows nothing about the other agent
editing the same file. A board gives every agent one place to claim work, comment
on it, hand it over and see what else is moving, with an audit trail that survives
the process that wrote it.

## Build and install

```bash
./install.py                   # cargo install --path . --locked, skills, global MCP entries
./install.py --skip-binary     # skills and global MCP entries only
cargo build --release          # target/release/agentboard, nothing installed
```

`./install.py` is the one installer: it builds and installs `~/.cargo/bin/agentboard`,
installs repo skills through `bunx skills@1.9.0` (or `npx -y skills@1.9.0`), and
registers each client's global MCP entry (Claude, Codex, Grok, agy, OpenCode, Command Code, Copilot and Freehand) and links Freehand skills into its native skill directory; seats select their identity with
`AGENTBOARD_ACTOR`. See `seats/README.md`.

Rust 1.89 or newer, edition 2024. The only C dependency is the one `heed` builds
with `cc`.

## The board

- Directory: `--db`, else `$AGENTBOARD_DB`, else
  `$XDG_STATE_HOME/agentboard/lmdb` (`~/.local/state/agentboard/lmdb` by default).
- Files inside: `data.mdb`, `lock.mdb`, `lifetime.lock`. Anything else makes the
  directory foreign, and the store refuses it by name rather than guessing.
- Map size: `AGENTBOARD_MAP_SIZE_MB`, default 1024, applies when creating a board.
  Stop every client and run `agentboard grow --map-size-mb MB` to enlarge one.
- `agentboard reset --yes` discards the board. It refuses while another process,
  including a running daemon, holds it, or when unknown files are present.
- Board format 2 stores eight named databases, including the board-assigned
  project registry. Format 1 boards must be migrated before opening with this version.

To migrate a format 1 board, close every process using it and back up its directory.
Run the standalone script with Python's `lmdb` package in an isolated `uv`
environment:

```bash
uv run --with lmdb python3 scripts/migrate-board.py --db DIR --dry-run \
  --map lean-display-server=1 --map /abs/path/lean-display-server=1
uv run --with lmdb python3 scripts/migrate-board.py --db DIR \
  --map lean-display-server=1 --map /abs/path/lean-display-server=1
```

Repeat `--map PATH=ID` for every nonempty task path. Aliases may share an ID.
The script creates one project record per ID, preferring an absolute alias as its
registered path. It refuses unmapped paths without changing board data, checks
the lifetime lock for attached clients, and applies one transaction per version
step. A completed step survives a later failure; rerun the script to continue.
An already current board prints `up to date`.

No two boards share state. CLI calls need no resident process between
invocations.

## Actor

Task mutations are attributed to a canonical seat key (`--actor` or
`$AGENTBOARD_ACTOR`): `manager`, `coder`, `reviewer`, `analyst`,
`counter-analyst`, `researcher`, or `designer`. Any other actor name is refused.
A missing or empty name is a refusal that says how to fix it. Registry deletion
does not need an actor. Names are board addresses on a trusted team, not authentication.

A name joins the roster on its first accepted mutation, either as the caller or as
a target assignee created with `--new-actor`. Without that flag an unknown
assignee is refused, so a typo cannot invent a person. `agentboard agents` lists
names with their last activity and last task; that is history, never liveness.
`agents delete NAME` removes a roster entry when it holds no open row. Closed
rows and events retain the name; a later write by that name registers it again.

One live process per name. Two agents answering to one name will refuse each
other's writes as `held by …`.

## Verbs

```
agentboard add "title" [--description TEXT] [--goal TEXT] [--status S]
                      [--priority P0|P1|P2|P3] [--assignee NAME] [--parent ID]
                      [--project ID] [--new-actor]
agentboard ls [-q|--query TEXT] [--id CSV]... [--status CSV] [--priority CSV]...
              [--assignee NAME] [--unassigned] [--parent ID] [--project ID]
              [--all-projects] [--sort priority|newest|oldest|updated]
              [--all] [--limit N] [--offset N]
agentboard get ID [--full] [--fields CSV] [--tail-comments N] [--comments-after CURSOR]
agentboard epic ID
agentboard update ID --if-revision N
              [--title|--description|--goal|--status|--priority|--assignee|
               --clear-assignee|--parent|--clear-parent|--project|--clear-project]
              [--analyst-report TEXT|--analyst-report-file PATH|-]
              [--coder-report TEXT|--coder-report-file PATH|-]
              [--reviewer-report TEXT|--reviewer-report-file PATH|-]
              [--replace-report]
              [--release] [--force --reason R] [--comment TEXT] [--new-actor]
agentboard claim [ID]
agentboard comment ID (--body TEXT | --body-file PATH|-)
agentboard feed [--after CURSOR] [--kind K] [--recipient NAME] [--task ID]
                [--limit N] [--full] [--wait SECONDS]
agentboard wait ID... [--status CSV] [--assignee [NAME]] [--epic] [--after CURSOR]
               [--timeout SECONDS]
agentboard brief [--project ID] [--all]
agentboard agents
agentboard agents delete NAME
agentboard path
agentboard reset --yes
agentboard grow --map-size-mb MB
agentboard project add --name NAME --path PATH
agentboard project ls
agentboard project update ID [--name NAME] [--path PATH]
agentboard project delete ID
agentboard daemon [IP:PORT] [--allow-non-loopback] [--allow-mcp-ip IP]
agentboard mcp-stdio
```

Statuses: `todo`, `planning`, `implementing`, `blocked`, `reviewing`, `done`, `canceled`
(the old input names `in_progress` and `review` are still accepted).

- `ls` hides `done` and `canceled` unless `--all`, `--status`, or `--id` is passed.
  `-q`/`--query` runs case-insensitive whitespace-separated AND terms matching task ID (`N` or `TN`, exact token), title, description, and goal.
  `--id` accepts CSV or repeatable positive IDs (`N` or `TN`); missing IDs return no match instead of erroring.
  `--status` accepts a single status or CSV (e.g. `todo,blocked`).
  `--priority` accepts `P0..P3` or `0..3` (CSV or repeatable).
  `--unassigned` matches rows with no assignee and refuses beside `--assignee`.
  `--all-projects` queries across all projects, ignoring `AGENTBOARD_PROJECT` and cwd, and refuses beside `--project`.
  `--sort` chooses `priority` (default), `newest`, `oldest`, or `updated`.
- Priority has four levels: `P0` (drop everything, do it right now), `P1` (really important, do as soon as possible), `P2` (do it after every P0 and P1 task is complete; default), and `P3` (parked, do only when the owner asks). Ordering is `P0..P3`, then `id`, and `claim` with no id skips `P3` and work assigned to someone else.
- `get --tail-comments N` returns up to N newest comment events; `--comments-after CURSOR` returns comments after a bare sequence or board cursor. The output includes `comments_cursor` for the next delta read.
- `get` truncates long text with `…`; `--full` prints stored text untouched, title
  on its own line, whitespace and newlines preserved.
- `update` requires `--if-revision`, the revision the caller last read. A stale
  value refuses and prints both numbers. Changing another actor's task requires
  `--force` and a non-empty `--reason`; force without a reason refuses, and a
  reason without force refuses.
- `update --analyst-report`, `--coder-report` and `--reviewer-report` append a
  section to that seat's report; `--replace-report` rewrites it instead. Give text
  or a file (or `-` for stdin) per report, not both. The seat writes its own
  heading; the board joins sections with `---`. Reports print only from
  `get --full` and the dashboard detail, and the event carries sizes, not text.
- `update --release` sends a held row back to `todo` with no owner, in one write:
  one revision bump and one `updated` event carrying `--reason` and `--comment`.
  No field flag rides along: `--status`, `--assignee`, `--clear-assignee`,
  `--title`, `--description`, `--goal`, `--priority`, `--parent`, `--clear-parent`,
  `--project`, `--clear-project` or a report flag beside it refuses; pick one or the other.
- `comment` appends an event and never moves the revision.
- Text writes limit descriptions, goals, comments, force reasons and update
  comments to 32,768 characters each, and each report to 262,144 characters total.
  Counts use Unicode characters; existing oversized values remain readable and
  can be edited through other fields.
- `epic` shows a task's direct-child status counts and done/total progress. Epics
  are derived from parent links; any task with children is an epic, including a
  nested or closed task. Closing an epic as `done` or `canceled` requires every
  direct child to be `done` or `canceled`, even with force. Creating or reparenting
  a child under a terminal parent refuses. The manager explicitly reopens the
  parent first, then retries; parents never auto-reopen. A closed child likewise
  waits for its closed parent before it can reopen, and a closed task takes a new
  owner only in the update that reopens it.
- `brief` shows open epic rows with progress first (use `--all` to include fully
  closed terminal epics), then up to ten unparented active
  tasks, then board map usage, then scoped status counts. Each section uses
  `(priority, id)` order. Map usage reports LMDB's high-water page mark and map
  size; reclaimed pages below that mark remain counted.
- `project` manages the registry. Deletion refuses while any task still carries
  its ID; move those rows to another project first. Project `0` is the built-in
  `standalone` project and cannot be deleted or renamed. `add` and `task_add`
  resolve a project before writing and refuse when none is selected;
  `update --clear-project` refuses because every task must belong to a project.
  `ls` and `brief` choose the explicit
  project ID, then `AGENTBOARD_PROJECT`, then a registered path matching the cwd.
- `feed` is the bus. It answers a page of events plus the cursor to pass as
  `--after`. With no cursor it returns the newest page of *matching* events and
  says `older true` when more matching events sit before it. `--after 0` replays
  from the first event. `--wait N` blocks up to N seconds (accepted range 1 to 1800; omit for a nonblocking read) for a
  matching event and returns the cursor it stopped at. `--full` prints whole
  comment and update bodies.
- `wait` blocks until the rows you name reach a status, and answers a verdict
  instead of a page. `--status` is a CSV of wanted statuses, default
  `done,canceled`; every watched row must be in one of them, so it is an all-rows
  predicate and `wait 27 --status reviewing` is the everyday case. `--epic` watches
  the direct children of each id and re-reads them on every poll, so a child filed
  mid-wait joins the set. `--assignee` also returns when any one watched row is
  handed to a new owner after the wait starts, even with its status unchanged, which
  is how an analyst-to-coder reassignment reaches the manager; `--assignee NAME`
  accepts only a handoff to that actor, and a release is never a handoff.
  `--after CURSOR` takes the `cursor` line the previous wait printed, so a handoff
  that landed between two waits still counts when the manager re-arms.
  `--timeout` accepts 1 to 1800 seconds and defaults to 300.
  Values outside that range are rejected before waiting to bound manager waits. A match
  exits `0` and prints `matched: …`, a timeout exits `3` and still prints each row
  under `timeout: …`. A row already wanted when the wait began shows its newest
  earlier event as `last:`; a row that moved shows the events that moved it, at
  most 20 lines then `… N more events`. The last line is
  `[ATTENTION] wait task is done, please check result` on a match and
  `[ATTENTION] wait timed out, nothing matched; re-arm or check the board` on a
  timeout; a refusal prints neither. It appends no event and needs no actor.

Exit codes: `0` ok, `1` refused or failed, `3` no ready tasks or a `wait`
timeout. A refusal prints one line naming the field, the value and what to do:

```
agentboard: stale task revision 3; current revision is 4
agentboard: task is held by alice; force with a reason takes it, or release with force and a reason returns it to todo
agentboard: forced update requires a reason
agentboard: unknown assignee "nobody"; use new_actor / --new-actor to register the target
agentboard: task T7 has no holder to release
agentboard: project 2 still has tasks (count 3); move them first
agentboard: agent "bob" still holds open tasks (count 2); release or reassign them first
```

## Daemon

`agentboard daemon [IP:PORT] [--allow-non-loopback] [--allow-mcp-ip IP]` (default `127.0.0.1:8765`) is a
foreground process that opens the board once and serves the twelve MCP tools over
streamable HTTP at `/mcp` (actor from the `Authorization: Bearer <actor>` header)
and `/mcp/<actor>` (actor from the URL segment). One process serves every seat and
attributes each write to that actor. Wildcard binds (`0.0.0.0:PORT`, `[::]:PORT`)
require `--allow-non-loopback` and serve the read-only dashboard and `/api/*` to LAN
`Host` headers on the bound port; `/mcp` stays restricted to loopback peers unless
specific remote peer IPs are passed with repeatable or comma-separated `--allow-mcp-ip`
(which refuses `0.0.0.0` and `::`). The
project is the tool argument, else `?project=ID` on the MCP URL, else the whole
board; the daemon's own environment and working directory are never read. The
startup line and `GET /api/health` print the resolved board path and instance id. The dashboard footer has an off-by-default **Live update** toggle that polls its `cursor` every 5 s and reloads the page when it moves.
While it runs it holds the board open, so `reset`, `grow` and migration refuse until it is stopped. See `PROTOCOL.md` for the guard and the stateless mode.

The same port serves a read-only JSON API: `GET /api/board`, `/api/epics`,
`/api/tasks` (accepting `q`, `id`, `status`, `priority`, `assignee`, `unassigned`, `parent`, `sort`, `offset`, `project`), `/api/tasks/ID`, `/api/feed` and `/api/projects`, all accepting
`?project=ID`; task `project_id` values in the API are always integers, never
`null`. `PROTOCOL.md` lists the shapes and refusals.

## Quota take-over

When a holder runs out of quota, the manager does not need a special verb: it
reassigns the task with the current revision, `--force` and a reason.

```bash
agentboard get 12           # revision 3, held by coder-1
agentboard update 12 --if-revision 3 --assignee coder-2 --force --reason quota
```

When nobody should take the row over, the same verb sends it back to the queue:

```bash
agentboard update 12 --if-revision 3 --release --force --reason "coder-1 is gone"
```

That one call makes the row `todo`, clears its owner and records the reason, so the
next `claim` can pick it up. The holder may release its own row without `--force`;
any other name needs the force and the reason, exactly as above, so a live holder is
never stripped silently. A `done` or `canceled` row answers `nothing to release`, and
a row with no owner answers `no holder to release`.

The displaced holder's field writes now refuse; its comments still land. The
replacement resumes from the artifact the row names, and the event trail shows the
handoff with its recipient. Stop or isolate the displaced process before the
replacement edits the same working tree.

## MCP

MCP is served by `agentboard daemon` at `http://127.0.0.1:8765/mcp` with a bearer
actor, or `/mcp/<actor>` with the actor in the path. Project scope comes from the tool
argument or `?project=<id>`. Stdio-only clients (or clients without env-var header
expansion) reach the same twelve tools through `agentboard mcp-stdio` with
`AGENTBOARD_ACTOR` set (see `PROTOCOL.md`).

| Tool | Answers |
| --- | --- |
| `task_add` | `ok`, the record, its event cursor |
| `task_list` | one line per task, `total N`, cursor, `more true` |
| `task_get` | the record; `full=true` for stored text |
| `task_epic` | compact epic row, direct-child counts, done/total, total and cursor |
| `task_update` | `ok`, the record, its cursor; refuses stale, held, missing reason |
| `task_claim` | the work order, or `no ready tasks` |
| `task_comment` | `ok`, cursor |
| `board_feed` | events, cursor, `more`/`older`; `wait` seconds; `full=true` |
| `board_brief` | epic progress, unparented active tasks, then counts per status |
| `board_agents` | roster lines, newest activity first |
| `board_project_delete` | remove an unused project by ID |
| `board_agent_delete` | remove a roster name with no open rows |

Both adapters call the same store functions, so a refusal reads the same in both
and no rule lives in only one of them. `PROTOCOL.md` has the exact shapes.

## Where the rest lives

- `PROTOCOL.md` — the wire surface.
- `AGENTS.md` — changing this tree: gates, layout, traps.
- `skills/agentboard-team` — running a team: the board, launcher, wake, roles,
  workflow.
- `skills/agentboard-orchestrator` — manager-only subagent orchestrator workflow; `seats/agentboard-orchestrator` launches it.
- `skills/agentboard-manager`, `skills/agentboard-analyst`,
  `skills/agentboard-counter-analyst`, `skills/agentboard-coder`,
  `skills/agentboard-reviewer`, `skills/agentboard-designer`,
  `skills/agentboard-researcher` — one entry skill per seat; Grok's manager recipe is
  in `skills/agentboard-manager/SKILL.md`.
- `seats/` — the manager and orchestrator launchers plus optional systemd user unit; see `seats/README.md` for the
  global MCP entry the root `install.py` registers.
