# AGENTS.md — changing this code

agentboard is one Rust binary that is a shared task board on an embedded LMDB
directory and an MCP server over local HTTP. This file is about CHANGING this
tree, not about running a team with it.

Read first:

- `README.md` — the model, the verbs and the twelve tools.
- `PROTOCOL.md` — the wire surface agents see.
- `skills/agentboard-team` — running a team with this tool; the repo copy is canonical.

## Shape

Keep the loop in three parts, and keep each part small.

- The board stores state; CLI `agentboard wait` remains available, but MCP has no
  wait tool. `release` returns a row a dead holder left. The board never schedules,
  dispatches, or wakes anybody.
- The manager handles one-shot prompts and checks hc work on worker notification or
  a 30-minute schedule; hc workers send the next seat directly with `hc send`.
- A seat does one row and does not poll for another; a direct handoff or manager
  prompt starts its next turn.

Do not add delivery, a lease, a scheduler or a per-seat queue. Each one makes the
board a second place that decides who works next, and the manager already is that
place.

## Prove it

Run these from the repo root. A change is not done until each prints what is beside
it. `bash scripts/gate.sh` runs the whole table in order, checks each result line's shape, and stops
at the first failure; `--full` adds the ignored latency run. Everything is offline
and uses scratch boards; the daemon suites start their own loopback listeners.
The gate accepts any `N/N passed` with N at least 1, so a count change needs no edit here.

| Command | Expected |
| --- | --- |
| `cargo fmt --check` | no output |
| `cargo test --offline --lib` | `test result: ok. N passed; 0 failed; K ignored`, N at least 1 and K at most 2 until the claim_latency and large_board ignores are retired, then 0 |
| `cargo clippy --offline --all-targets -- -D warnings` | no warnings or errors (`Finished` is normal) |
| `cargo build --release` | `Finished` |
| `bash tests/cli.sh` | `N/N passed (cli, lmdb)` |
| `python3 tests/mcp_client.py` | `N/N passed (mcp, lmdb)` |
| `python3 tests/daemon.py` | `daemon: N/N passed (http, lmdb)` (scratch boards, loopback port 0) |
| `bash tests/race.sh` | `ok: 8 processes claimed 24 tasks, 24 distinct, 24 claimed events` |
| `bash tests/migrate.sh` | `migrate: N/N passed (scratch LMDB, stepwise)`; or `SKIP migrate: Python lmdb unavailable offline (use uv run --with lmdb)` |
| `bash tests/install.sh` | `N/N passed (installer)` (isolated homes; cargo and skills CLI stubbed; no board writes) |
| `bash tests/agentboard-orchestrator.sh` | `N/N passed (orchestrator launcher)` |
| `bash tests/agentboard-manager.sh` (stub hc; no live terminal) | `N/N passed (manager launcher)` |
| `bash tests/counter-loop.sh` (scratch board, real binary; the analyst/counter-analyst protocol) | `N/N passed (counter loop)` |
| `python3 scripts/sync-tool-count.py --check` | `MCP router: 12 tools; published counts match` |
| `python3 tests/doc-names.py` | `doc-names: N pages, N CLI names, N MCP names passed` |
| `python3 scripts/doc-overlap.py` | four zero-count lines, exit 0 |
| `bash scripts/gate.sh` | `GATES OK: N gates passed`; with `--full` `GATES OK: N gates passed` |
| `bash scripts/gate.sh --prebuilt` | `GATES OK: N gates passed` (reviewer; venv on PATH) |
| `cargo test --offline --lib -- --ignored --nocapture claim_latency` | `claim latency, 8 processes over 1000 tasks: p50=... p95=...`; gross-regression ceilings 75 ms debug / 40 ms release, not targets, overridable with `AGENTBOARD_CLAIM_P95_MS` |
| `cargo test --offline --lib -- --ignored --nocapture large_board_reads_scale_with_relevant_work` | `large-board work: tasks=2510 api_reads=2520 wait_polls=1 wait_rows=250 feed_visits=3` |

`AGENTBOARD_TEST_BIN` points any suite at another binary; the suites never touch a
live board, because each one sets `AGENTBOARD_DB` to a fresh `mktemp` directory.
UI-affecting dashboard rows must include screenshot paths and overflow measurements
in the coder report.
Add or change behaviour with a test in the suite that owns that kind of check:
`tests/cli.sh` for verbs, exit codes and text, `tests/mcp_client.py` for tool text
and JSON-RPC shape, `tests/race.sh` for cross-process claims.

Keep verification small. Do not add a test, suite, gate or script by default:

- First check whether an existing test or gate already covers the behaviour. If it
  does, change nothing.
- Next, extend or modify the closest existing test. Prefer a new case in an owning
  suite over a new file, and edit a stale check rather than stacking a second one.
- Add a new test only for a behaviour or failure no existing check can catch. Say in
  the report which one you looked at and why it could not hold the case.
- A new suite or gate needs the human's yes. Every new check needs a mutation: remove
  the guard and confirm it fails; a check that cannot fail is deleted, not kept.
- Do not pin counts, add timing assertions, or duplicate a check across suites.

## Layout

- `src/domain.rs` — task, status, patch, claim and event rules; no I/O, no printing.
- `src/store/` — the LMDB store: `open` (Board, options, reset,
  lifetime lock), `keys` (ordered byte codecs), `tasks` (add/update/release/claim/
  comment, index upkeep, events), `feed` (cursors, filters, bounded older-page read,
  wait), `wait` (per-row blocking wait that re-queries its watched set),
  `epics` (epic rollups), `projects` (project registry),
  `list` (list, brief,
  status counts), `overview` (dashboard lanes, attention and held work),
  `tests`/`m3_tests`/`overview_tests` (store proofs).
- The board format is version 2 and uses eight named databases, including
  `projects`; format 1 boards refuse to open until migrated.
- `src/render.rs` — the only place compact text is built, including the `…`
  truncation and the full-text path.
- Epics are derived direct-child rollups shared by both adapters. `Board::epic` is
  in `store::list`; `Board::epics` is in `store::epics`. The terminal-update guard
  runs in the same write transaction before roster, index and event writes; no
  epic flag or database is stored.
- `src/cli.rs` — argv as types. Validation stays in the store.
- `src/main.rs` — thin: resolve board and actor, call the store, print, exit.
- `src/daemon.rs` — `agentboard daemon`: the same MCP adapter over streamable HTTP
  (axum + rmcp, stateless) at `/mcp` (bearer actor) and `/mcp/<actor>`, one shared `Arc<Board>`, and the guard
  (Host, Origin, loopback peer for `/mcp`) that runs before every route.
  `src/daemon/api.rs` is the read-only JSON API beside it (GET only, no write route);
  it builds JSON from the store read models and takes every query through
  `src/routes.rs::parse`, the one strict query validator for the API.
- `dashboard/` — the daemon's dashboard: `index.html`, `app.js`, `style.css`,
  embedded with rust-embed (`debug-embed`, so debug and release serve the same
  bytes) and served by `src/daemon.rs`: every page path answers `index.html`,
  files live under `/assets/`, and `app.js` builds the DOM from the JSON API with
  `createElement`/`textContent` only.
- `src/server.rs` — the MCP adapter, twelve tools, store work on `spawn_blocking`.
- `scripts/gate.sh` — the proof table as one command; `scripts/sync-tool-count.py`
  and `tests/doc-names.py` are the two doc-drift gates it calls.

Dependencies point one way: `main.rs` and `server.rs` call `store`; `store` never
calls them. Store modules never print and never exit; the adapters render text and
map errors to exit codes or MCP codes. Put new behaviour in the store first, then
have both adapters call it, so a rule exists once.

## Traps

- A `flock` exclusive→shared downgrade is a release, so a `reset` can unlink
  `data.mdb` inside it. Open compares `(dev, inode)` across the downgrade and
  retries; do not remove that check.
- rmcp 3.5 accepts `initialize` for protocol `2025-11-25` with no `_meta`. The
  2026-07-28 draft drops `initialize` and demands inline
  `io.modelcontextprotocol/protocolVersion` and `clientCapabilities` in
  `params._meta`; a plain `initialize` for that version is refused.
- Give every free-text argv slot `allow_hyphen_values` and numeric slots the same,
  or `add "- dash title"` and `--priority -3` are rejected as flags before reaching
  `Priority::parse` (which refuses `-3` with the named `P0, P1, P2, P3` error).
  `tests/cli.sh` exists to catch exactly that.
- A full map fails the write atomically. Stop every client, then use `grow`;
  `AGENTBOARD_MAP_SIZE_MB` matters only when creating a board.
- `reset` must take the exclusive lock before it scans for unknown files, or a
  stray file turns disposal into a half-deleted board.
- A bare sequence cursor (for example `--after 0`) means "this board", so history
  replay works without knowing the instance id; a foreign `instance:seq` refuses
  with `CursorInstanceMismatch`.
- Project `0` is the built-in `standalone` project. Old rows with a missing or
  null project are read as 0 and are never rewritten by a migration; adapters
  must resolve the project and must not default to 0.
- A wait re-queries the watched rows on every poll and it is an ALL predicate: a
  frozen id list misses a child filed mid-epic, and an any-row match turns "every
  child terminal" into "the first child finished". Both mutations are caught by the
  wait proofs in `tests.rs`/`m3_tests.rs` and `tests/cli.sh`. One row contributes at
  most `MAX_WAIT_EVENTS` event lines; the rest are counted, never printed. The
  optional assignee branch is the opposite shape: ANY watched row, decided from
  `updated` events with a recipient after the watermark, scanning past the event
  cap. Do not make it ALL-rows or read it from current state.
- Full text must never go through the compact renderer: no title clip, no
  whitespace collapse. A reader that asks for full text gets stored bytes.
- The template whitespace rule applies only to template source lines; it never
  applies to slot values.
- Tool counts in `src/server.rs` (first line), `README.md`, `PROTOCOL.md`, this file
  and `seats/README.md` come from `python3 scripts/sync-tool-count.py`; run it with
  `--check` in a gate and never count by hand. A count written in words counts too.
- A published tool *list* is a second way to drift: `tests/doc-names.py` checks that
  a "the board tool set is the N tools" bullet states the router's count and names
  exactly the router's set, so adding a tool means fixing the list, not just the
  number.
- An explicit-id `claim` refusal is an error (CLI exit 1, MCP `-32602`); only the
  id-less probe answers `no ready tasks` with exit 3. A refusal returned as `Ok` is
  read by scripts as a successful claim.
- Never assert on a rendered timestamp or relative age; assert on events, counts or
  a range, and never on a wall-clock latency: the claim-latency ceilings exist to
  catch a pathological claim path, not to hold a machine to a number.
- Mutation-check a guard you add: remove it and confirm a test fails.

- The daemon's actor and project are per request (`RequestScope` in the request
  extensions): never read `AGENTBOARD_ACTOR`, `AGENTBOARD_PROJECT` or the cwd for an
  HTTP call. `tests/daemon.py` mutation-checks both the guard and the actor read.
- A resident daemon holds the board's lifetime lock: `reset`, `grow` and migration refuse
  until it is stopped.

## Git

- Branch `master`; one objective per commit.
- Commit messages use Conventional Commits (`feat(scope): summary`, `fix:`, `docs:`,
  `test:`, `chore:`, ...). Never put an agentboard row marker such as `T123` in a
  commit message: developers outside this board do not know what it means.
- `git add` explicit paths, never `-A`: it sweeps scratch files into the commit.
- Commits land locally and are never pushed by an agent; pushing is the human's call.
- `rework-plan/` is untracked on purpose. `tmp-review-*.md` are throwaway and stay out.

## If you are the reviewer

Reviewers read and judge the commit or row the brief names, its `description` and
`goal`. They report findings classified blocker, follow-up or nit.
Both reviewer kinds may re-run suites against the already-built
`target/release/agentboard` on scratch boards using `bash scripts/gate.sh
--prebuilt` (with the venv on PATH), or run individual suites as documented in
`skills/agentboard-reviewer/SKILL.md`; they never build. Codex uses its
scratch-write, proxy-only loopback profile, and Claude follows its reviewer rules.
Codex reviewers are instructed not to run cargo. Do not claim cargo is refused by
the sandbox: the host `~/.codex/rules/default.rules` cargo allow rule runs outside
every sandbox. The behavior of the RTK pre-tool rewrite relative to that host rule
is unverified. Ignored cargo tests remain coder-reported.
For a dashboard UI change, the Claude reviewer may start the already-built
`agentboard daemon` on a scratch board and use `agent-browser` only against its local loopback URL, following
`skills/agentboard-reviewer/SKILL.md`; screenshots and notes stay outside the
repository, and the server and browser must be stopped. Codex reviewers judge UI
screenshots from the coder report because browser use is not verified in the sandbox.
`git status --short` stays clean apart from the one report file the brief allows.

## Decide with the human, not alone

- Pushing.
- Wiping or migrating a live board.
- Changing the board format or the eight database names.
- Adding a dependency the task at hand does not need.

## Where the rest lives

- `skills/agentboard-team` — running a team: launcher, wake commands, roles,
  workflow. `./install.py` delegates installation to `bunx`/`npx skills@1.9.0`;
  Codex, Grok and Copilot read `~/.agents/skills` directly, and Command Code reads
  `~/.commandcode/skills`. The CLI manages
  installed skill copies; rerun `./install.py --skip-binary` after repo skill edits.
- `PROTOCOL.md` — the wire surface: twelve tools, cursors, refusals, exit codes.
- `skills/agentboard-{manager,analyst,counter-analyst,coder,reviewer,designer,librarian}/` — canonical seat entry points; `skills/agentboard-orchestrator/` — the manager-only subagent orchestrator workflow
  (`/agentboard-<seat>`; `$agentboard-<seat>` under Codex). Grok uses
  `agentboard-manager/SKILL.md`.
- `seats/` — the manager and orchestrator launchers and the systemd unit. The one installer is the repository-root `./install.py` (`-h`,
`--agent`, `--force`, `--skip-binary`): it runs `cargo install --path . --locked`,
installs skills through `bunx`/`npx skills@1.9.0`, and registers the global MCP
entry per client (Copilot skills come from the `universal` target; Freehand skills are linked directly to `~/.freehand/skills` because the skills CLI has no target); it only names old role homes as leftovers; it writes a default
client home only through each client's own `mcp add` (one global `agentboard` entry).
