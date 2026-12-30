# Seat setup

How each CLI seat reaches the board. One global `agentboard` MCP entry per client
(`http://127.0.0.1:8765/mcp`) serves every seat; the seat's name is the
`AGENTBOARD_ACTOR` the seat is launched with, sent as `Authorization: Bearer <actor>`.
The skills in `../skills/` say what a seat may do; nothing in the launch enforces it.

| Path | What | Used by |
|---|---|---|
| `agentboard-manager` | the manager launcher | linked to `~/.local/bin/agentboard-manager` on a full install |
| `agentboard-orchestrator` | manager-only subagent orchestrator launcher | linked to `~/.local/bin/agentboard-orchestrator` on a full install |
| `systemd/agentboard.service` | shared HTTP daemon | linked to `~/.config/systemd/user/agentboard.service` |

## Install

    ./install.py [--agent AGENT[,AGENT...]] [--force] [--skip-binary]

Run it from anywhere; it lives at the repository root and is the only installer.
`./install.py -h` prints the same usage. Those three flags are the only options.
Once every preflight check passes, it runs `cargo install --path <repo> --locked` to
build and install `~/.cargo/bin/agentboard`; a failed build exits 1 with nothing
else written. `--skip-binary` skips the build. It requires `bunx` or `npx` on
`PATH` and installs skills through `bunx skills@1.9.0 add` or
`npx -y skills@1.9.0 add`, with `DO_NOT_TRACK=1`. Then it:

- installs the nine repo skills globally through the `skills` CLI (see
  `../skills/README.md` for client target mapping); rerun `./install.py
  --skip-binary` after changing repo skills;
- on a full install, links the launcher and the user unit (it never enables or
  starts the unit);
- registers one global `agentboard` entry per selected client through the client's
  own command, so no live config is hand-edited: `claude mcp add-json -s user`
  (after `claude mcp remove -s user agentboard`, since Claude refuses a second add),
  `codex mcp add --url ... --bearer-token-env-var AGENTBOARD_ACTOR`,
  `grok mcp add -s user --transport http ... -H 'Authorization: Bearer ${AGENTBOARD_ACTOR}'`,
  `command-code mcp add-json -s user agentboard '{"transport":"http","url":...,
  "headers":{"Authorization":"Bearer ${AGENTBOARD_ACTOR}"}}'`,
  `opencode mcp add --global --url ... --header 'Authorization=Bearer {env:AGENTBOARD_ACTOR}' agentboard`,
  `copilot mcp add agentboard -- ~/.cargo/bin/agentboard mcp-stdio` (after `copilot mcp remove
  agentboard`; Copilot expands no variable in an entry, so it gets the built-in `mcp-stdio` subcommand), and
  `freehand mcp add agentboard --url ... --header 'Authorization=Bearer ${AGENTBOARD_ACTOR}'`
  (Freehand expands `${VAR}` in a header from its own environment at each call, and its `add`
  replaces an entry of the same name, so it needs no removal step).
  Copilot gets that entry plus the nine skills through the `skills` CLI (`universal` target, read from `~/.agents/skills`). Freehand gets that entry plus the nine skills linked directly into `~/.freehand/skills`; the `skills` CLI has no Freehand target.
  OpenCode and Freehand send `Bearer` with no token if `AGENTBOARD_ACTOR` is unset or empty, which
  the daemon rejects with HTTP 400; always set it for each seat. A rerun
  replaces the entry and leaves other servers alone. A client missing from `PATH` gets
  a `note:` line; a failing add exits 1 with the client's output. The entry resolves
  `AGENTBOARD_ACTOR` at launch: a seat started without it has no usable agentboard
  server, which is why every role skill's first step calls `board_brief`.

`--force` governs launcher and unit links. The `skills` CLI manages skill
destinations and reports its own conflicts.

### agy (Antigravity CLI)

agy expands no variable in an MCP entry, so its `agentboard` entry is the built-in
`mcp-stdio` subcommand: `agy mcp remove agentboard` (a missing entry is fine), then
`agy mcp add agentboard ~/.cargo/bin/agentboard mcp-stdio`, which leaves exactly one
entry and replaces an older `serverUrl` one. `agentboard mcp-stdio` inherits the launch environment,
reads `AGENTBOARD_ACTOR` (exit 2 with `agentboard mcp-stdio: set AGENTBOARD_ACTOR` when it is
empty), and POSTs each JSON-RPC line to `${AGENTBOARD_URL:-http://127.0.0.1:8765/mcp}`
with `Authorization: Bearer $AGENTBOARD_ACTOR`. A daemon refusal or a refused connection
comes back as a JSON-RPC error for that request id. agy does not read `~/.agents/skills`,
so the `skills` CLI installs them in `~/.gemini/config/skills`. It never writes `~/.gemini/antigravity-cli/settings.json`
or onboarding state. `python3 tests/daemon.py` proves `mcp-stdio` against a scratch daemon.

Launch an agy seat as its board actor, with the entry prompt in `-i` (so no typing
helper runs):

    hc run --bg --name <session-name> --cwd "$REPO" -- env AGENTBOARD_ACTOR=<canonical-seat> agy --dangerously-skip-permissions --model <seat-model> -i '/agentboard-<canonical-seat> T<id>'

Model by seat: analyst, counter-analyst, designer and researcher use `gemini-4-hydrogen-medium`; coder and reviewer use `gemini-4-hydrogen-low`.

Manager stays on `gemini-4-hydrogen-medium`.

`agentboard-manager agy` does the same for the manager with `gemini-4-hydrogen-medium` and
`-i /agentboard-manager`; an optional prompt follows `--` and is passed with the skill
invocation as one argument. No seat gets a `--settings` deny or sandbox flag; its limits are
written in its role skill. One-time setup a human does first: finish agy's onboarding (the
terms and data-use screen, which stops a seat at "Finish setup"), and make sure the seat's
working directory is in `trustedWorkspaces` in `~/.gemini/antigravity-cli/settings.json`,
or agy asks to trust it. The installer writes neither.

### Command Code (`command-code`, alias `cmd`)

Command Code reads skills from `~/.commandcode/skills`, so the `skills` CLI target is
`command-code`. Its global MCP entry lives in `~/.commandcode/mcp.json`; the installer
registers it with `command-code mcp add-json -s user agentboard`, which resolves
`${AGENTBOARD_ACTOR}` in the `Authorization` header at launch and replaces an existing
`agentboard` entry instead of adding a second one.

Command Code takes the first prompt as a positional argument and submits it at
startup, so no typing helper runs.
Launch a seat as its board actor. Non-coder seats keep the configured model and
effort; coder adds `--effort off`:

    hc run --bg --name <non-coder-seat> --cwd "$REPO" -- env AGENTBOARD_ACTOR=<non-coder-seat> command-code \
      --skip-onboarding --trust --dangerously-skip-permissions
    hc run --bg --name coder --cwd "$REPO" -- env AGENTBOARD_ACTOR=coder command-code \
      --skip-onboarding --trust --dangerously-skip-permissions --effort off

The first prompt is the seat skill and the row, sent with `hc send --wait` like the
Claude seats:

    hc send --wait analyst '/agentboard-analyst T<id>'

`--trust` skips the project-trust prompt for the seat's working directory, and
`--dangerously-skip-permissions` is Command Code's unattended mode. Seats keep the
configured model; only the coder pins effort off. A human can name a model to add
`--model <id>`, but accepted effort values depend on it
(`claude-*` takes `low|medium|high|xhigh|max`, others differ).

`agentboard-manager command-code` starts the manager the same way with
`/agentboard-manager`; an optional prompt follows `--` and is passed with the skill
invocation as one argument.

### Leftovers from older installers

Earlier installers built per-role homes at
`~/.local/share/agentboard/seats/<seat>/<client>`, repo-linked `~/.codex/<seat>.config.toml`
profiles, generated `~/.claude/<seat>-mcp.json` cards and a `# BEGIN AGENTBOARD RULES`
block in `~/.codex/rules/default.rules`. The installer no longer reads, writes or
deletes any of them: they hold sessions and copied credentials. Every run names each
one in a `note: leftover from an older installer` line; delete them by hand once no
seat still runs from them. The repo's per-seat cards and profiles are gone.

### Copilot

Install with `./install.py --agent copilot` (or the default install): the nine skills go through the `skills` CLI `universal` target into `~/.agents/skills`, which Copilot reads, and `copilot mcp add agentboard -- <binary> mcp-stdio` registers the stdio entry that reads `AGENTBOARD_ACTOR` from the launch environment. Verify with `copilot skill list`.

Launch argv, the same for every seat and both launchers: `env AGENTBOARD_ACTOR=<seat> COPILOT_ALLOW_ALL=true copilot --yolo -i '/agentboard-<seat> T<id>'`. `-i` starts the interactive session and runs the entry prompt, so no typing helper is needed. `--yolo` allows every tool, path and URL; it does not trust the working directory, so a fresh worktree stops at "Confirm folder trust", and `COPILOT_ALLOW_ALL=true` is what trusts it (and so loads that directory's hooks, MCP servers and plugins). No `--model` or `--reasoning-effort` is passed: Copilot starts on its default model (an inherited `COPILOT_MODEL` would pin one). The launchers leave `COPILOT_HOME` alone because it holds the login and `mcp-config.json`. Copilot emits hc's OSC 7501 status, so `hc wait` and `hc send --wait` work on a Copilot seat.

### Freehand

Install with `./install.py --agent freehand` (or include it in the default install). This registers the global HTTP MCP server and links all nine skills into `~/.freehand/skills`; verify with `freehand skills` and `freehand mcp tools agentboard`. Set `AGENTBOARD_ACTOR` in each Freehand process environment: the manager uses `manager`, workers use their canonical actor. The `freehand` command expands `${AGENTBOARD_ACTOR}` in the Authorization header at each call.

Run a persistent interactive session, then ask Freehand to use `agentboard-manager` (or `/agentboard-manager` if offered by its skill picker). Inside `hc`, `agentboard-manager freehand [-- <prompt>]` starts Freehand with `AGENTBOARD_ACTOR=manager` and its configured default model and effort (`freehand` is `hc`-only, like `command-code`). For a worker or non-`hc` interactive use, launch `env AGENTBOARD_ACTOR=<canonical-seat> freehand` (or `manager` for the manager), then ask it to use `agentboard-<canonical-seat> T<id>`. Do not use `freehand -p` for manager or worker seats: it exits after one task.

## Start the manager in the current pane or terminal

From an hc terminal at its shell prompt, run:

    agentboard-manager {codex|grok|claude|agy|opencode|command-code|freehand|copilot} [-- <prompt>]

The optional prompt follows `--`; multiple arguments are joined with spaces and
passed as one argument after the manager skill invocation. `agentboard-manager -h`
explains the choice below. The launcher starts the client with
`AGENTBOARD_ACTOR=manager` and no home variable, so the client reads the global
`agentboard` entry `install.py` registered (bearer token from `AGENTBOARD_ACTOR`).

The manager launcher requires an hc terminal (`HC_TERMINAL_ID`); without an
`HC_*` variable it refuses to start. It does not fall back to plain shell.

### hc

The command replaces the shell in the current hc terminal with the selected
manager (`exec`), in the current directory, as the actor `manager`; it opens
no new terminal and prints nothing. It requires `HC_TERMINAL_ID` (set inside every
hc terminal), `hc`, `jq` and `setsid`; it needs no window and never calls
`herdr-app`. hc names a terminal only at `hc run --name`, so the manager keeps this
terminal's address (`$HC_TERMINAL_ID`) and no name. Grok and Freehand cannot take
their entry prompt in argv, so a detached helper waits for this terminal and sends
`/agentboard-manager`, retrying up to ten times while hc answers `still starting`.
An optional prompt is joined to the skill invocation and sent as one argument.
A reply that is refused or not started is never resent, because the screen has to
be read first; it is written to
`${XDG_RUNTIME_DIR:-/tmp}/agentboard-manager-start.log`, and you type the combined
entry prompt yourself.

### OpenCode

OpenCode seats run with `--standalone` so each process owns a private server and
inherits its own `AGENTBOARD_ACTOR`; without it, seats can join a shared service
whose environment was fixed at startup. The launcher supplies
`OPENCODE_CONFIG_CONTENT='{"model":"opencode/deepseek-v4.1-flash-free"}'` for
every seat because OpenCode seats save the paid Codex, Claude and agy token pools.
Top-level `opencode` has no `--model` option. The installer registers
the remote MCP entry with `opencode mcp add --global --url ... --header
'Authorization=Bearer {env:AGENTBOARD_ACTOR}' agentboard`. An unset or empty
`AGENTBOARD_ACTOR` sends an empty Bearer token, which the daemon rejects with HTTP
400. Set the actor in every seat's environment.

Seats start hidden and the launcher adds no label itself. No `--label` goes on
`hc run` unless the human asks to watch that seat. The opt-in, only when the human asks:
`hc label <address> herdr.space=<space-id> herdr.tab=<tab-id>` (only when the human asks); the terminal then
joins the person's window, and `herdr-app do agent.focus --terminal <address>`
shows it. The manager copies both ids from its own terminal with
`hc get <its address> --json` (the `labels` field). The launcher never touches the
window, so it also runs on a headless machine.

## What every seat carries

- One entry, named `agentboard`, at `http://127.0.0.1:8765/mcp`; the actor is the
  bearer token, taken from `AGENTBOARD_ACTOR` by every client's own expansion.
- The board tool set is the twelve tools of this build: `task_add`, `task_list`,
  `task_get`, `task_epic`, `task_update`, `task_claim`, `task_comment`,
  `board_feed`, `board_brief`, `board_agents`, `board_project_delete`,
  `board_agent_delete`.
- Tool names, never home paths: `git` and `ferris-search` resolve on the seat's `PATH`.
- Worker launches are `env AGENTBOARD_ACTOR=<canonical-seat> <client>` plus model, effort and
  the client's unattended flag (with `<session-name>` allowed to include a task suffix
  such as `analyst-t671`, while `AGENTBOARD_ACTOR` stays one of the 7 canonical keys:
  `manager`, `coder`, `reviewer`, `analyst`, `counter-analyst`, `researcher`, `designer`);
  `skills/agentboard-team/SKILL.md` and `skills/agentboard-manager/SKILL.md` carry the
  recipes. No seat gets a home variable, sandbox profile or deny flag.

## Verified or not

The installer suite checks the exact `mcp add` commands, a rerun against the real
CLIs (one entry, same shape, other servers kept), refusals, link handling, and that
old role homes stay byte-identical while being named as leftovers.

## Orchestrator workflow

`agentboard-orchestrator {codex|grok|claude|agy|opencode|command-code|freehand|copilot} [-- <prompt>]` starts one manager-only orchestrator process with the `agentboard-orchestrator` skill. It supports plain shell and hc; plain shell executes the client directly. The manager delegates every worker seat to internal subagents communicating over MCP with canonical `actor` overrides. For `agy`, `AGENTBOARD_AGY_MODEL` overrides the default `gemini-pro-orchestrator-neon` model (`seats/agentboard-manager` keeps `gemini-4-hydrogen-medium` unless `AGENTBOARD_AGY_MODEL` is set).
