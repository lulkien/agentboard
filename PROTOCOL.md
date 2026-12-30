# Protocol

What an agent sees. Twelve MCP tools, the cursor format, the refusals, the exit
codes. The store that implements this is described in `AGENTS.md`; running a team
is described in `skills/agentboard-team`.

The board uses format 2 and eight named LMDB databases. Format 1 boards refuse
to open until migrated with `scripts/migrate-board.py` (`uv run --with lmdb
python3 scripts/migrate-board.py --db DIR --map PATH=ID`). The refusal names
the board path and both format versions; a newer board asks for a newer binary.
Project `0`, named `standalone`, is built in and cannot be renamed or deleted.
Projects are added, listed and updated through the CLI only; both deletes are
also tools.

## Daemon

`agentboard daemon [ip:port] [--db PATH] [--allow-non-loopback] [--allow-mcp-ip IP]` serves the same twelve
tools over streamable HTTP, protocol `2025-11-25`, tools capability only, stateless
with JSON responses (no session ids), at
`POST /mcp/<actor>`. The percent-decoded segment is the actor; a missing or empty
segment is 404. `?project=ID` on that URL scopes
`task_list` and `board_brief` when the call names no `project`; with neither, the
whole board. The default address is `127.0.0.1:8765`; any non-loopback bind
(including the wildcard addresses `0.0.0.0` and `[::]`) requires
`--allow-non-loopback`. `--allow-mcp-ip IP` (repeatable or comma-separated)
permits named remote peer IPs on `/mcp` and `/mcp/<actor>`, canonicalizing
IPv4-mapped IPv6 addresses and refusing unspecified IPs (`0.0.0.0`, `::`).
If the board cannot be opened, the process exits `1` with one line on stderr.

`POST /mcp` takes the actor from `Authorization: Bearer <actor>`. The actor is
validated against the seven canonical seat keys (`manager`, `coder`, `reviewer`,
`analyst`, `counter-analyst`, `researcher`, `designer`). A missing, malformed,
non-canonical header/path actor, or an unexpanded `${...}` placeholder, returns 400
naming the seven allowed keys or with guidance to set `AGENTBOARD_ACTOR`; it
never returns 401. `/mcp/<actor>` continues to use its path actor (also
validated against the seven canonical keys) and ignores `Authorization`. Mutating
calls (`task_add`, `task_update`, `task_claim`, `task_comment`) also accept an
optional canonical `actor` parameter that overrides the request's Bearer or path
actor for that single call; empty, whitespace, or non-canonical values refuse with
JSON-RPC `-32602`, and omission keeps the request actor.

One guard runs before every route. On non-wildcard binds, `Host` must be the
bound address, `localhost` or `127.0.0.1` (else 421) and a present `Origin` must
be `http://` plus such a host (else 403). On wildcard binds (`0.0.0.0`, `[::]`),
read-only dashboard and `/api/*` routes accept any valid non-empty `Host` whose
port (when present) matches the bound port (else 421), and any present `Origin`
must be `http://<authority>` matching the bound port (or omitting port on port
80) with either the request `Host` or a loopback host (else 403). `/mcp` and
`/mcp/<actor>` answer loopback peers and canonicalized `--allow-mcp-ip` peers
only (else 403); for loopback peers on a wildcard bind, `Host` and `Origin`
still enforce strict loopback/bound matching (including `[::1]`) to block
localhost DNS rebinding (421/403). Non-UTF-8 `Host` returns 421 and non-UTF-8
`Origin` returns 403.
`GET /api/health` answers `{"board": PATH, "instance": ID, "cursor": CURSOR, "map": {"used_bytes": N, "size_bytes": M}}`. Map usage uses LMDB's last used page and page size.

`agentboard mcp-stdio` bridges stdio clients to the daemon's twelve tools without
opening a board (`--db` has no effect). It reads the actor from `--actor` or
`AGENTBOARD_ACTOR` and exits `2` on stderr (`agentboard mcp-stdio: set AGENTBOARD_ACTOR`)
when unset, empty, or whitespace-only. Each non-empty stdin line is forwarded as an
HTTP/1.1 `POST` to `AGENTBOARD_URL` (default `http://127.0.0.1:8765/mcp`; `http://`
only, defaulting to port `80` when omitted) with `Authorization: Bearer <actor>`.
Blank lines are skipped and EOF on stdin exits `0`. 2xx responses (including chunked
bodies) are flattened onto a single stdout line; invalid or non-`http://` URLs,
connection or I/O failures, and non-2xx HTTP responses (including daemon HTTP 400
for a non-canonical actor) return JSON-RPC error `-32603` when the input carries a
non-null `id`, while notifications and non-JSON lines without an `id` receive no reply.

### Read-only JSON API

Six GET endpoints, one per dashboard page, behind the same guard: `/api/board`,
`/api/epics`, `/api/tasks`, `/api/tasks/ID`, `/api/feed` and `/api/projects`. They
take the dashboard's query grammar (`project`; `q`, `id`, `status` CSV, `priority` CSV,
`assignee`, `unassigned`, `parent`, `sort`, `offset` on tasks; `task`, `kind`, `before`
on the feed) and refuse it the same way: unknown, duplicate or malformed keys,
`unassigned` combined with a non-empty `assignee`, and a key the endpoint does not take are
400; a missing task, parent or `project` is 404 (a missing explicit `id` returns 200 with
empty `tasks` and `total: 0`); any non-GET method is 405. There
is no write route. Bodies are JSON; task rows are summaries (`id`, `title`,
`status`, `priority`, `assignee`, `parent_id`, `project_id`, `revision`,
`created_at_ms`, `updated_at_ms`) with the client-facing status names. `project_id`
is always an integer, including `0` for `standalone`, never `null`, and only
`/api/tasks/ID` adds `description`, `goal`, `reporter` and the three reports.
`counts` is every status as `{status, count}` (honouring all task filters except
`status`, including terminal rows). `/api/board` caps each lane,
the attention list and each held list at 8 rows beside their `total`; `/api/tasks`
pages 20 rows defaulting to `newest` (with `priority`, `oldest`, `updated` optional) and `total`/`more`; `/api/feed` pages 20 events in ascending
order with `older` and an opaque `before` cursor (`instance:seq`) for the next
older page. Reads never move the event cursor.

## Ordering

Lists and claim use the same order: `P0..P3` (`P0` = drop everything, do right now; `P1` = really important, ASAP; `P2` = after `P0` and `P1` are complete, default; `P3` = parked, only when owner asks), then `id` ascending. Id-less claim walks the `todo` rows in that order, skips `P3` (parked) and tasks assigned to another actor, and never picks up a `reviewing` or `blocked` row.

## Tasks

A task is a record: `id`, `title`, `description`, `goal`, `analyst_report`,
`coder_report`, `reviewer_report`, `status`, `priority`, `reporter`, `assignee`,
`parent_id`, `project_id`, `revision`, `created_at_ms`, `updated_at_ms`. `revision` starts at 1 and grows by
one per accepted field change. The three reports are long-form seat notes; a board
written before they existed loads with each one empty.

The write boundary rejects descriptions, goals, comment text and force reasons
longer than 32,768 Unicode characters. A report may occupy at most 262,144
characters after an append or replacement. The error identifies the text field,
its measured length and its ceiling. Reads do not apply these ceilings to stored
records, which keeps older data accessible and lets unrelated fields be changed.

Statuses, in board order: `todo`, `planning`, `implementing`, `blocked`, `reviewing`,
`done`, `canceled`. `done` and `canceled` are terminal; lists hide them unless asked.
The legacy input names `in_progress` and `review` are still accepted as
`implementing` and `reviewing` and are never printed. Rows written under those names
need no migration: the stored strings and index bytes are unchanged, and `planning`
is the only newly stored value (an older binary refuses a `planning` row; move it
to `implementing` before reinstalling the old binary).

`todo` rows can be claimed by id or by the id-less probe. `planning`, `implementing`
and `reviewing` rows can only be claimed by id, and only by their assignee unless the row has none.
`blocked` is never claimable, and `done`/`canceled` are terminal: lists hide them unless
asked, and an explicit claim of one refuses by name.

## Twelve tools

### task_add

```json
{"title": "...", "description": "optional", "goal": "optional",
 "status": "todo", "priority": "P2", "assignee": "optional",
 "parent": 3, "project": 1, "new_actor": false, "actor": "optional"}
```

Answers `ok`, the record, and `cursor <instance>:<seq>` for the created event. Refuses an empty
title, a title over 200 characters, an unknown status, a self-parent, and an
unknown assignee without `new_actor`, and a project id must exist. A direct parent must exist and be nonterminal.
Creating or newly reparenting under a `done` or `canceled` parent refuses; the
manager explicitly reopens the parent first, then retries. Parents never auto-reopen.
The `created` event includes the task fields, with `description` and `goal` represented
by `{ "old_chars": 0, "new_chars": N }` size pairs rather than their text.

### task_list

```json
{"query": "optional", "ids": [1, 2], "status": "todo,blocked",
 "priority": "P0,P1", "assignee": "optional", "unassigned": false,
 "parent": 3, "project": 1, "all_projects": false, "sort": "priority",
 "all": false, "limit": 20, "offset": 0}
```

One line per task, or the single line `no tasks` when the filter matches nothing, then
`total N cursor <cursor>`, then `more true` when another page follows. `limit` clamps to 1..200.
`query` runs case-insensitive whitespace-separated AND terms matching ID (`N` or `TN`, exact token), title, description, and goal.
`ids` takes positive integers and includes terminal rows unless `status` excludes them; missing IDs match nothing.
`status` accepts a single status or CSV (legacy names `in_progress`/`review` remain accepted).
`priority` accepts `P0..P3`/`0..3`, CSV string, integer `0..3`, or an array of single values.
`unassigned: true` refuses beside `assignee`.
`all_projects: true` ignores URL `?project=` and refuses beside `project`.
`sort` accepts `priority` (default), `newest`, `oldest`, or `updated`.
An explicit `status` or `ids` filter is honoured even when matching terminal rows.

### task_get

```json
{"id": 7, "full": false, "fields": ["title", "status"], "tail_comments": 10, "comments_after": "board-id:42"}
```

The record with its revision. Compact reads collapse whitespace and cut titles at
72 and fields at 160 characters with `…`. `full: true` prints the title on its own
line and every field exactly as stored, including the three seat reports.
`fields` optionally selects from `title`, `status`, `priority`, `assignee`,
`revision`, `parent`, `project`, `description`, `goal`, `analyst_report`,
`coder_report`, and `reviewer_report`. A selected read starts with `T<id>` and
prints only those fields; empty optional fields are omitted, while an unassigned
assignee prints `-`. Selected reports are returned exactly as stored even when
`full` is false. Unknown names are invalid params. Omit `fields` or pass an empty
array for the unchanged full record format. Optional `tail_comments` returns up to that many newest comment-bearing events; `comments_after` filters strictly after a cursor (bare sequence or `<instance>:<sequence>`), and may be combined with `tail_comments` and `fields`. Reads append `comments_cursor <instance>:<high>` and `older true` when a tail omitted earlier comments.

### task_epic

```json
{"id": 7}
```

An epic is any task with at least one direct child, derived from `parent_id` in
one read snapshot. CLI `agentboard epic ID` and this tool share exactly four lines
(the CLI appends its final newline):

```text
<compact task row>
todo <n>  planning <n>  implementing <n>  blocked <n>  reviewing <n>  done <n>  canceled <n>
done <done>/<total>
total <total> cursor <instance_id>:<seq>
```

Counts include every direct child, including terminal children, without paging;
grandchildren do not count. Only `done` contributes to the numerator; `canceled`
contributes to total. The row uses the usual compact title truncation. A leaf
refuses `task T7 is not an epic; an epic is a task with children`; a missing id
refuses `task T7 does not exist`. Reads append no events.

### task_update

```json
{"id": 7, "if_revision": 3, "title": "...", "description": "...", "goal": "...",
 "analyst_report": "...", "coder_report": "...", "reviewer_report": "...",
 "replace_report": false,
 "status": "reviewing", "priority": "P1", "assignee": "...", "clear_assignee": false,
 "parent": 2, "clear_parent": false, "project": 1, "clear_project": false,
 "release": false, "force": false, "reason": "quota", "comment": "optional",
 "new_actor": false, "actor": "optional"}
```

Answers `ok`, the record and `cursor <instance>:<seq>`. Rules, each with its own refusal:

- `if_revision` must equal the stored revision, or `stale task revision <given>; current
  revision is <stored>`.
- Changing the protected fields of a task held by another actor in `implementing`,
  `blocked` or `reviewing` (also `planning`) needs `force` **and** a non-empty `reason`;
  `force` without a reason refuses, a reason without `force` refuses, and the
  reason is recorded in the event.
- `assignee` together with `clear_assignee` refuses, and likewise for `parent` and
  `project`: pick one.
- Every task must have a project. `clear_project: true` refuses; choose another
  project instead. `task_add` must resolve a project and refuses if none is
  supplied or selected.
- `release: true` puts a held row back in `todo` with no assignee, in one write: the
  revision moves, and one `updated` event carries `reason` and any `comment`. The
  holder may release its own row; another actor needs `force` with a reason, as for
  any other protected write. It cannot be combined with any field change —
  `status`, `assignee`, `clear_assignee`, `title`, `description`, `goal`,
  `priority`, `parent`, `clear_parent`, `project` or `clear_project` — which refuses with
  `choose release or a field change, not both`; only `force`, `reason` and `comment`
  ride along. A terminal row and a row without an owner refuse by name. The
  event kind is unchanged and no field is added, so an older binary still reads the
  row.
- A comment with no field change is a comment: it lands as a `commented` event and the
  revision stays put, so a displaced holder can still leave notes.
- `analyst_report`, `coder_report` and `reviewer_report` append a section by default:
  an empty report takes the body verbatim, a non-empty one gets `\n\n---\n\n` before
  it. `replace_report: true` rewrites the named reports instead. A whitespace-only
  append refuses with `report body must be nonempty when appending`; a replace with
  an empty string clears the report. The seat writes its own heading. The `updated`
  event carries `reports`, naming each changed field with `mode`, `old_chars` and
  `new_chars`; the text itself never enters the event or the feed. Only
  `task_get(full=true)` prints reports.
- Changed `description` and `goal` fields in `changes` carry `old_chars` and
  `new_chars` character counts; the text itself is omitted. Other changed fields
  retain their old and new values.
- No field change and no comment is `task update has no field changes`.
- An unknown target assignee needs `new_actor`.
- An explicit `done` or `canceled` status update checks direct children in the
  same write transaction. If any are neither `done` nor `canceled`, it refuses
  `epic T7 has 2 open children; close or drop them first`, substituting the id and
  open count. Force cannot bypass this rule. The refusal changes no task, roster,
  index or event. Leaves and epics with all children terminal may close. Other
  edits, comments and reopening remain allowed; statuses never cascade.
- A new parent attachment must name an existing nonterminal direct parent, even
  when the child is terminal. Force cannot bypass this rule. Refusal changes no
  task, roster, index or event. Unchanged parent links and clearing a parent stay
  allowed. The manager explicitly reopens a closed parent before retrying; no
  automatic reopening occurs.
- An update whose result is `done` or `canceled` cannot set, switch or clear
  `assignee`: `done task cannot change assignee; reopen it with an open status in
  the same update`. Force does not lift it, there is no holder to take over from.
  Handing a closed row to a seat is one write carrying an open `status` plus the
  new `assignee`. Titles, descriptions, goals and comments on a closed row stay
  editable, and closing a row while keeping its holder is fine.
- Moving a closed task to an open status also looks at its direct parent in that
  write. While the parent is closed it refuses `parent T5 is done; reopen it
  before reopening T7` and writes nothing, force or not. Reopen ancestors from the
  top down, then the task itself. `done` to `canceled` under a closed parent is
  allowed.

### task_claim

```json
{"id": 7, "actor": "optional"}
```

With no id, claims the first eligible non-`P3` task in `P0..P3`, then `id` order and answers the
work order, or `no ready tasks` when nothing is eligible. With an id, claims that
task and refuses `held by NAME` when another actor holds it, or `<status> cannot be
claimed` (for example `blocked cannot be claimed`) when its status does not allow a
claim. Either refusal is an error (CLI exit 1, MCP `-32602`), never an `ok` answer.
Claiming a `todo` row assigned to you starts the work:
it becomes `implementing`, the revision moves and a `claimed` event lands. Claiming a row
you already hold in `implementing` or `reviewing` changes nothing and appends no event.

### task_comment

```json
{"id": 7, "body": "...", "actor": "optional"}
```

Answers `ok` and `cursor <instance>:<seq>`. The revision does not move. An empty comment
refuses.

### board_feed

```json
{"after": "instance:41", "kind": "commented", "recipient": "coder-2",
 "task": 7, "limit": 50, "full": false, "wait": 30}
```

Answers one line per event (`seq timestamp actor kind TASK [-> recipient] | body`),
then `cursor <cursor>`, then `more true` and/or `older true` when applicable.

- Cursor format is `<instance_id>:<seq>`, where seq is the last sequence the caller
  has seen. A bare sequence (`"0"`, `"41"`) means the board currently open, so
  `{"after": "0"}` replays history. A cursor from another board refuses
  `feed cursor belongs to a different board`.
- With no cursor, the page is the newest page *of matching events*, and `older` says
  whether more matching events sit before it.
- `wait` (seconds, clamped to 1800) blocks until a matching event is written after the
  read starts, or the timeout expires. With no cursor it starts *now*: existing history
  is not replayed, so an empty page is the normal first answer. The answer is always a
  normal page with a valid cursor, and a waiter holds no read transaction while it
  sleeps. Both the command-line wait timeout and this feed option take values in the
  inclusive range 1..=1800 seconds; the command-line timeout is 300 s unless set
  explicitly. A longer block is built from successive waits of 300, 600, 1200 and
  1800 s, with 1800 s as the ceiling. A match or a fresh stream restarts the sequence
  at 300 s, and each next wait carries the cursor returned by the preceding one.
- `full: true` prints event bodies untruncated.

### board_brief

Optional `project` (an ID) limits it to one project. `all` defaults to false;
when false, fully closed epics in terminal status are omitted. Set `all: true`
to include them. All remaining epic rows first, each
compact task row followed by `  done D/N`, then up to ten unparented non-epic tasks in `planning`, `implementing`, `blocked` or `reviewing`.
Each section sorts by `(priority, id)`. Nested and terminal epics remain visible
while they have children. The final line is status counts, scoped to the selected
project when one is given and otherwise global, counting every task once. There are
no section headings; an empty board prints map usage and counts.

### board_agents

No arguments. Roster lines `name last_seen <ms|never> last_task T<id|->`, newest
activity first. `last_seen` is history, never liveness.

### board_project_delete

```json
{"id": 2}
```

Deletes a project only when no task, including a closed task, carries its ID.
Answers `deleted project 2`. A referenced ID refuses with its task count; an
absent ID refuses by number. No actor is required, and no event is written.

### board_agent_delete

```json
{"name": "bob"}
```

Removes a roster name if it holds no open task. Answers `deleted agent bob`.
Closed task assignees and event history retain the name. A later write can
register it again. No actor is required, and no event is written.

## Refusals

Every refusal is one line with a stable prefix. Over MCP a refusal is a JSON-RPC error
(`-32602`, invalid params) whose message is the same text; a tool result is never
`isError: true`. The CLI prints `agentboard: <text>` and exits `1`. Samples:

A server fault (I/O, full map, corrupt record, or panicked blocking task) is a
JSON-RPC error `-32603` with the store's text; the CLI also exits `1`.

```
actor required: pass --actor or set AGENTBOARD_ACTOR (names are board addresses)
unknown task status: "queued"
stale task revision 3; current revision is 4
task is held by alice; force with a reason takes it, or release with force and a reason returns it to todo
forced update requires a reason
force reason requires force=true
task update has no field changes
choose release or a field change, not both
task T7 is done; nothing to release
task T7 has no holder to release
unknown assignee "nobody"; use new_actor / --new-actor to register the target
project 2 still has tasks (count 3); move them first
agent "bob" still holds open tasks (count 2); release or reassign them first
agent "ghost" does not exist
comment must be nonempty
task T4 does not exist
task T7 is not an epic; an epic is a task with children
epic T7 has 2 open children; close or drop them first
parent T5 is done; reopen it before adding children
parent T5 is canceled; reopen it before adding children
parent T5 is done; reopen it before reopening T7
done task cannot change assignee; reopen it with an open status in the same update
task cannot be its own parent
feed cursor belongs to a different board; reset a cursor or reset the board
invalid feed cursor "nope"
wait needs at least one wanted status
wait needs at least one task id
```

## CLI exit codes

| Code | Meaning |
| --- | --- |
| 0 | success |
| 1 | refused or failed (`agentboard: …` on stderr) |
| 2 | clap usage error (unknown verb, missing argument) |
| 3 | `claim` found no ready tasks, or `wait` hit its timeout |

`no ready tasks` and a `wait` timeout are the only non-error non-zero outcomes; every
other refusal is exit `1`.
