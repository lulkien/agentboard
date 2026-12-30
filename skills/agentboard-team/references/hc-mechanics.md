# hc mechanics

`hc` runs programs and coding agents in terminals that stay alive; agentboard holds
the work. This page is only about the terminal side. Board verbs live in `SKILL.md`.

Run `hc --skill` for the authoritative text shipped with the installed binary, and
`herdr-app --skill` for the window. Where this page and those disagree, the binary
wins.

## Check the context first

```bash
[[ -n ${HC_TERMINAL_ID:-} ]] || echo NOT_INSIDE_HC
hc get "$HC_TERMINAL_ID"     # this terminal: state live|finished, status, exit_code
hc ls                        # every live terminal, not only yours
```

`HC_TERMINAL_ID` unset means this shell is not inside hc: say so and stop rather than
starting processes that nothing can address. It is an address, not a pane id and not a
name.

## One terminal per seat

The manager stays in its own terminal. Every worker gets one of its own, named
`<seat>-t<id>`, which is the address peers send to: one agent per terminal, never two agents in one terminal, because a read
then shows the wrong seat and the two share one set of keys.

```bash
hc run --bg --name coder-t<id> --cwd "$REPO" -- \
  env AGENTBOARD_ACTOR=coder claude --dangerously-skip-permissions
```

`SKILL.md` has the per-seat command with its preferred model and permission mode.
`hc run` starts the agent as the new terminal's first process — nothing is typed into
an existing shell prompt — so the address in its `--json` reply is the handle from
then on. Codex needs `--no-daemon`, or its own commands run outside hc and nothing it
starts is addressable.

## Start, prompt and read a seat

```bash
hc wait coder-t<id>                                               # until it reports; before then it is working
hc send --wait coder-t<id> '/agentboard-coder T<id>'   # Codex: '$agentboard-coder T<id>'
hc read --lines 40 coder-t<id>                                   # screen plus history
hc get coder-t<id>                                               # state, status, exit_code
hc ls                                                      # the roster
```

A terminal that has not reported yet is working, so `hc wait <seat>` before the first
send. `--wait` in the boot recipe applies only to the manager's first prompt after
`hc wait`; worker handoffs and manager notifications use plain `hc send` with no
`--wait`. A `started:false` reply is a different outcome: the text went in
and the program did not start working.

Plain `hc send` waits for the program to pause, which is what keeps a live turn from
being interrupted. Do not use `--if idle`: it accepts only `idle` or `working`, and a
seat that finished a turn reports `done`, so it is refused with exit 10. `--force` overrides a `blocked`
terminal (exit 9 otherwise) and is not a manager verb: a blocked seat waits on a
person, so read the screen and ask.

Status comes from the program's own reports, and a plain program has none. Liveness
is `state: live|finished` plus `board_agents` last activity on the board, never a
guess from screen text.

## Prompt recovery

If a prompt does not turn the agent busy, read its terminal before sending again: an
overlay or approval prompt may be holding the input. `hc run` without `--bg` streams the
agent screen and holds the shell; use `--bg`, then `hc wait` and `hc read`.

Before restarting an idle seat, inspect `task_get` and `board_agents`. If it was
mid-write, comment its state before reassigning with `force` and a reason.

## Watching

Seats start hidden. A terminal joins the person's window only when it carries
`--label herdr.space=<space-id>` at launch, or gets
`hc label <address> herdr.space=<space-id>` afterwards, and only the person decides
that: the launcher adds no label, so it also runs on a headless machine. To show a
seat that is in the window, focus it with
`herdr-app do agent.focus --terminal <address>`; `herdr-app ls` and `herdr-app
status` describe what the window holds. Do not start, signal or restart the person's
app or core.

## Teardown

Clean up only the terminals you started: `hc ls` includes the person's own work.
Check ownership first, then end and remove. A live program needs `hc kill` before
`hc rm`; a terminal that has already finished refuses `hc kill` with exit 11
`finished`, so `hc rm` alone removes it.

```bash
hc get coder-t<id> --json | jq -e --arg me "$HC_TERMINAL_ID" '.parent == $me'
hc kill coder-t<id>    # live only: a finished terminal answers exit 11 finished
hc rm coder-t<id>
```

Closing a terminal does not touch the board: rows stay, claims stay attributed, and a
replacement seat resumes from the row. That is why the board, not the terminal, is
the record.

## Notify the manager

Check the `HC_*` / `HC_TERMINAL_ID` mode split explicitly before waking peers or
notifying the manager: if any `HC_*` variable is set while `HC_TERMINAL_ID` is
unset or empty, block and comment the missing ID rather than skipping quietly inside
a bare `if [[ -n ${HC_TERMINAL_ID:-} ]]` guard. Resolve the manager terminal from
the worker's own hc record and run `hc send` without `--wait`:

```bash
MANAGER_ID=$(hc get "$HC_TERMINAL_ID" --json | jq -r '.parent // empty')
if [[ -z "$MANAGER_ID" || "$MANAGER_ID" == "null" ]]; then
  # Comment `manager terminal unknown` on the task and stop; do not send an empty target.
  :
else
  hc send "$MANAGER_ID" "T<id> rev <N> <handoff or outcome>"
  mrc=$?
  # If $mrc -ne 0, comment `hc send $MANAGER_ID failed (exit $mrc)` on the row.
fi
```

After a successful board handoff, send the next seat directly using plain `hc send`
(without `--wait`) and the update's revision, inspecting its exit code. If the
target terminal is missing or a send fails (`rc != 0`), record `hc send <target>
failed (exit <code>)` on the row and alert `$MANAGER_ID`. The manager checks active
work on worker notifications and its 30-minute schedule; do not arm a background
wait process for a row.
