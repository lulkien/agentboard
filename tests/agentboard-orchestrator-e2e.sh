#!/usr/bin/env bash
# Offline end-to-end test for the agentboard-orchestrator workflow over a single
# HTTP MCP session authenticated as `Bearer manager`, exercising explicit canonical
# `actor` overrides for analyst, counter-analyst, coder, and reviewer on a
# scratch LMDB board and a scratch git repository.
set -u

B=${AGENTBOARD_TEST_BIN:-}
if [[ -z "$B" ]]; then
  if [[ -x "$PWD/target/debug/agentboard" ]]; then
    B="$PWD/target/debug/agentboard"
  elif [[ -x "$PWD/target/release/agentboard" ]]; then
    B="$PWD/target/release/agentboard"
  fi
fi
[ -x "${B:-}" ] || { echo "FAIL: no binary at ${B:-unset}; cargo build first"; exit 1; }

exec python3 - "$B" <<'PY'
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

BINARY = sys.argv[1]
PROTOCOL = "2025-11-25"

passed = 0
failed = 0

def ok():
    global passed
    passed += 1

def bad(msg):
    global failed
    failed += 1
    print(f"FAIL: {msg}", file=sys.stderr)

def check(name, want, got):
    if got == want:
        ok()
    else:
        bad(f"{name}: want {want!r} got {got!r}")

def has(name, needle, hay):
    if needle in hay:
        ok()
    else:
        bad(f"{name}: missing {needle!r} in {hay!r}")

def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]

def git(repo, *args):
    return subprocess.run(
        ["git", "-C", repo, *args],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()

scratch = tempfile.mkdtemp(prefix="agentboard-orchestrator-e2e.")
daemon_proc = None
try:
    db = os.path.join(scratch, "board")
    repo = os.path.join(scratch, "repo")
    port = free_port()
    base_url = f"http://127.0.0.1:{port}"
    env = {k: v for k, v in os.environ.items() if k != "AGENTBOARD_MAP_SIZE_MB"}

    # 0. Initialize scratch git repo on master
    subprocess.run(["git", "init", "-q", "-b", "master", repo], check=True)
    git(repo, "config", "user.name", "Test User")
    git(repo, "config", "user.email", "test@example.com")
    with open(os.path.join(repo, "README.md"), "w") as f:
        f.write("init\n")
    git(repo, "add", "README.md")
    git(repo, "commit", "-q", "-m", "Initial commit")

    # Start scratch daemon on loopback port
    daemon_proc = subprocess.Popen(
        [BINARY, "daemon", f"127.0.0.1:{port}", "--db", db],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    deadline = time.time() + 10.0
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(f"{base_url}/api/health", timeout=1) as resp:
                if resp.status == 200:
                    break
        except Exception:
            if daemon_proc.poll() is not None:
                raise RuntimeError(f"daemon exited early: {daemon_proc.stderr.read()}")
            time.sleep(0.05)
    else:
        raise RuntimeError("daemon did not become healthy in 10s")

    next_id = 1
    def rpc(method, params=None):
        global next_id
        payload = {"jsonrpc": "2.0", "id": next_id, "method": method}
        if params is not None:
            payload["params"] = params
        next_id += 1
        req = urllib.request.Request(
            f"{base_url}/mcp",
            data=json.dumps(payload).encode(),
            headers={
                "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream",
                "Authorization": "Bearer manager",
            },
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=10) as resp:
            return json.loads(resp.read().decode())

    def call_raw(tool, args=None):
        return rpc("tools/call", {"name": tool, "arguments": args or {}})

    def call(tool, args=None):
        reply = call_raw(tool, args)
        if "error" in reply:
            raise AssertionError(f"{tool} returned error: {reply['error']}")
        result = reply["result"]
        if result.get("isError"):
            raise AssertionError(f"{tool} returned isError: {result}")
        return "\n".join(c.get("text", "") for c in result.get("content", []))

    # Initialize single manager MCP session
    init = rpc("initialize", {
        "protocolVersion": PROTOCOL,
        "capabilities": {},
        "clientInfo": {"name": "orchestrator-e2e", "version": "1"},
    })
    check("initialize ok", PROTOCOL, init["result"]["protocolVersion"])

    # 1. Manager files T1 (omitting actor -> falls back to Bearer manager)
    out = call("task_add", {
        "title": "Orchestrator e2e probe",
        "project": 0,
        "status": "planning",
        "assignee": "analyst",
        "new_actor": True,
        "description": "Working branch: master",
        "goal": "test -f feature.txt",
    })
    has("manager add creates T1 in planning", "T1 planning", out)

    # 2. Analyst comments draft and hands to counter-analyst via explicit actor
    out = call("task_comment", {
        "id": 1,
        "actor": "analyst",
        "body": "analyst 1.1 draft:\nFiles: feature.txt\nProof: test -f feature.txt",
    })
    has("analyst comment ok", "ok", out)
    out = call("task_update", {
        "id": 1,
        "if_revision": 1,
        "actor": "analyst",
        "assignee": "counter-analyst",
        "new_actor": True,
    })
    has("T1 assigned to counter-analyst at rev 2", "revision 2", out)

    # Holder enforcement: coder without force cannot update row held by counter-analyst
    reply = call_raw("task_update", {
        "id": 1,
        "if_revision": 2,
        "actor": "coder",
        "title": "unauthorized hijack",
    })
    check("coder update on counter-analyst row refused -32602", -32602, reply.get("error", {}).get("code"))
    has("refusal names holder counter-analyst", "held by counter-analyst", reply.get("error", {}).get("message", ""))

    # 3. Counter-analyst passes draft and hands back to analyst
    out = call("task_comment", {
        "id": 1,
        "actor": "counter-analyst",
        "body": "counter-analyst 1.1: pass",
    })
    has("counter-analyst pass comment ok", "ok", out)
    out = call("task_update", {
        "id": 1,
        "if_revision": 2,
        "actor": "counter-analyst",
        "assignee": "analyst",
    })
    has("T1 returned to analyst at rev 3", "revision 3", out)

    # 4. Analyst records report and hands to implementing/coder
    out = call("task_update", {
        "id": 1,
        "if_revision": 3,
        "actor": "analyst",
        "status": "implementing",
        "assignee": "coder",
        "new_actor": True,
        "analyst_report": "## Analyst plan 1\nTurn: analyst 1\n\nFiles: feature.txt\nProof: test -f feature.txt",
    })
    has("T1 implementing at rev 4", "revision 4", out)

    # 5. Coder creates task branch, commits once, records report, hands to reviewer
    git(repo, "switch", "-q", "-c", "task-1-analyst-1-implement-1", "master")
    with open(os.path.join(repo, "feature.txt"), "w") as f:
        f.write("hello orchestrator\n")
    git(repo, "add", "feature.txt")
    git(repo, "commit", "-q", "-m", "T1: add feature")
    sha = git(repo, "rev-parse", "--short", "HEAD")

    out = call("task_update", {
        "id": 1,
        "if_revision": 4,
        "actor": "coder",
        "status": "reviewing",
        "assignee": "reviewer",
        "new_actor": True,
        "coder_report": (
            f"## Coder report 1 - add feature\n"
            f"Status: done\n"
            f"Branch: task-1-analyst-1-implement-1, from master\n"
            f"Commit: {sha}\n"
            f"Changed: feature.txt\n"
            f"Evidence: test -f feature.txt -> ok\n"
            f"Verified: ran-goal"
        ),
    })
    has("T1 reviewing at rev 5", "revision 5", out)

    # 6. Reviewer verifies branch commit, writes report, marks done
    branch_msg = git(repo, "log", "-1", "--pretty=%s", "task-1-analyst-1-implement-1")
    check("task branch head commit matches", "T1: add feature", branch_msg)

    out = call("task_update", {
        "id": 1,
        "if_revision": 5,
        "actor": "reviewer",
        "status": "done",
        "reviewer_report": (
            f"## Reviewer report 1 - approved\n"
            f"Status: done\n"
            f"Branch: task-1-analyst-1-implement-1\n"
            f"Commit: {sha}\n"
            f"Verified: probed test -f feature.txt -> ok"
        ),
    })
    has("T1 done at rev 6", "T1 done", out)

    # 7. Manager squash-merges into master and deletes task branch
    git(repo, "switch", "-q", "master")
    git(repo, "merge", "-q", "--squash", "task-1-analyst-1-implement-1")
    git(repo, "commit", "-q", "-m", "T1: Orchestrator e2e probe")
    git(repo, "branch", "-q", "-D", "task-1-analyst-1-implement-1")

    check("master has feature.txt after squash-merge", True, os.path.isfile(os.path.join(repo, "feature.txt")))
    check("master has 2 commits after squash-merge", "2", git(repo, "rev-list", "--count", "master"))
    check("task branch deleted", "", git(repo, "branch", "--list", "task-1-*"))

    # 8. Verify full task record and event feed attribution
    full_task = call("task_get", {"id": 1, "full": True})
    has("full task has analyst report", "## Analyst plan 1", full_task)
    has("full task has coder report", "## Coder report 1", full_task)
    has("full task has reviewer report", "## Reviewer report 1", full_task)

    full_feed = call("board_feed", {"task": 1, "after": "0", "full": True})
    events = {" ".join(line.split()[2:5]) for line in full_feed.splitlines() if len(line.split()) >= 5 and line.split()[0].isdigit()}
    check("feed attributes create to manager", True, "manager created T1" in events)
    check("feed attributes draft comment to analyst", True, "analyst commented T1" in events)
    check("feed attributes pass comment to counter-analyst", True, "counter-analyst commented T1" in events)
    check("feed attributes coder handoff", True, "coder updated T1" in events)
    check("feed attributes reviewer close", True, "reviewer updated T1" in events)
    has("feed preserves counter-analyst pass body", "counter-analyst 1.1: pass", full_feed)

    agents = call("board_agents")
    for seat in ("manager", "analyst", "counter-analyst", "coder", "reviewer"):
        has(f"roster includes {seat}", seat, agents)

    print(f"{passed}/{passed + failed} passed (orchestrator e2e)")
    sys.exit(0 if failed == 0 else 1)
finally:
    if daemon_proc is not None and daemon_proc.poll() is None:
        daemon_proc.terminate()
        try:
            daemon_proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            daemon_proc.kill()
            daemon_proc.wait(timeout=5)
    shutil.rmtree(scratch, ignore_errors=True)
PY
