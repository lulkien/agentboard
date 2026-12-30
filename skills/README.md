# skills

`agentboard-team/` is the shared manual (`SKILL.md`, `workflow.md`, `roles.md`,
plus `references/hc-mechanics.md`). The seven canonical seat directories plus `agentboard-orchestrator/` are entry points: `agentboard-manager/`, `agentboard-analyst/`, `agentboard-counter-analyst/`, `agentboard-coder/`,
`agentboard-reviewer/`, `agentboard-designer/`, `agentboard-researcher/`, and `agentboard-orchestrator/`. The orchestrator skill describes
a manager-only process coordinating internal subagents for every worker seat over MCP; canonical seat skills preserve their startup checks and limits. Claude, Codex, Grok, agy, OpenCode, Command Code, Copilot and Freehand load these
skills directly.

## Install

The repository-root installer delegates installation to the `skills` CLI:

    ./install.py [--agent AGENT[,AGENT...]] [--force] [--skip-binary]

It runs `bunx skills@1.9.0 add <repo> -g -a <targets...> -s '*' -y`; if `bunx`
is unavailable it uses `npx -y skills@1.9.0`. Install Bun or Node.js so one of
those runners is on `PATH`. The CLI installs the nine repo skills globally, with
targets selected by `--agent`.

Nine names are installed: `agentboard-team`, the seven `agentboard-<seat>` entry points, and `agentboard-orchestrator`. `skills` manages the client-specific destinations. Re-run `./install.py
--skip-binary` after editing repo skills to refresh installed copies.

Where each client finds them under the global-config launch (checked 2026-11-22
against an isolated `HOME`; seats start as `env AGENTBOARD_ACTOR=<seat> <client>`):

| CLI | Reads skills from | What the installer adds | Invocation |
|---|---|---|---|
| Codex | `$HOME/.agents/skills` | `codex` | `$agentboard-<seat>` via `/skills` |
| Grok | `$HOME/.agents/skills` | `universal` | `/agentboard-<seat>` |
| Claude Code | `~/.claude/skills` | `claude-code` | `/agentboard-<seat>` |
| Antigravity (`agy`) | `~/.gemini/config/skills` | `antigravity` | `/agentboard-<seat>` |
| OpenCode | `~/.agents/skills` | `opencode` | See the team launch recipe |
| Command Code | `~/.commandcode/skills` | `command-code` | `/agentboard-<seat>` |
| Copilot | `~/.agents/skills` | `universal` | `/agentboard-<seat>` |
| Freehand | `~/.freehand/skills` | linked directly by `install.py` | Ask Freehand to use `agentboard-<seat>` |

Target mapping is: `codex` → `codex`, `claude` → `claude-code`, `grok` and
`copilot` → `universal`, `agy` → `antigravity`, `opencode` → `opencode`, and
`command-code` → `command-code`; Freehand is linked directly because the skills CLI has no Freehand target.
`--agent` selects supported skills-CLI targets; the default selects all seven mapped clients (plus direct Freehand links when selected). The installer
sets `DO_NOT_TRACK=1` for the CLI. `--force` applies to launcher and unit links;
the skills CLI handles skill destination conflicts.

Each seat's board name is the `AGENTBOARD_ACTOR` it is launched with; the global
`agentboard` MCP entry sends it as a bearer token to the shared board. That name is
what the board attributes writes to and what the feed addresses.


## Discovery notes (2026-10-22)

- Claude documents personal skills at `~/.claude/skills` and follows symlinked
  skill directories; its interactive discovery was not exercised here.
- Codex 0.163.0 lists installed skill names in `/skills` and inserts `$<name>` when
  selected
  ([custom prompts are deprecated](https://learn.chatgpt.com/docs/custom-prompts);
  Codex uses the [skill picker](https://learn.chatgpt.com/docs/build-skills)), so
  no `~/.codex/prompts/` file is installed.
- Codex 0.167.2's `codex debug prompt-input` lists skills from `~/.agents/skills`;
  the old `$CODEX_HOME/skills` alias was redundant and duplicate paths list once.
- Grok Build 1.0.70 was exercised here: `grok inspect --json` lists the canonical
  `agentboard-team` and the seven `agentboard-<seat>` skills from `~/.agents/skills`
  without any alias, reports `projectTrusted`, and lists the MCP servers it will
  start. Project instructions and project skills load only in a trusted folder, so a
  grok seat is launched with `--trust`; `grok mcp doctor <server>` proves the board
  handshake without a model turn. MCP tools reach the model through `search_tool` /
  `use_tool` with catalog keys like `agentboard__task_add`.
