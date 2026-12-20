#!/usr/bin/env bash
# The AGENTS.md proof table as one command: every gate, in order, with its own
# output, stopping at the first failure. Run it before calling a change done.
#
#   bash scripts/gate.sh                         # every gate but latency
#   bash scripts/gate.sh --full                  # also measure claim_latency
#   bash scripts/gate.sh --prebuilt              # suites/docs against release binary
#
# Result lines are checked by shape: a suite must print N/N passed with N >= 1,
# so a count change needs no edit here or in AGENTS.md.
set -u

usage() {
  echo "usage: ${0##*/} [--full | --prebuilt]"
}

full=0
prebuilt=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --full) full=1 ;;
    --prebuilt) prebuilt=1 ;;
    -h|--help) usage; exit 0 ;;
    *)
      echo "gate: unknown argument ${1}" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

if [ "$full" -eq 1 ] && [ "$prebuilt" -eq 1 ]; then
  echo 'gate: --prebuilt cannot be combined with --full' >&2
  usage >&2
  exit 2
fi

# Runs from the repo root whatever directory the caller is in.
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd) || exit 1
cd "$root" || exit 1

if [ "$prebuilt" -eq 1 ]; then
  bin=${AGENTBOARD_TEST_BIN:-$root/target/release/agentboard}
  if [ ! -x "$bin" ]; then
    printf 'GATE FAILED: prebuilt binary is missing or not executable: %s\n' "$bin" >&2
    exit 1
  fi
  if find src dashboard Cargo.toml Cargo.lock -newer "$bin" -print -quit | grep -q .; then
    printf 'GATE FAILED: stale prebuilt binary: %s\n' "$bin" >&2
    exit 1
  fi
  export AGENTBOARD_TEST_BIN="$bin"
  export PYTHONDONTWRITEBYTECODE=1
fi

log=$(mktemp)
trap 'rm -f "$log"' EXIT

gates=0
current=

fail() { # fail <exit code>
  printf 'GATE FAILED: %s (exit %s)\n' "$current" "$1" >&2
  exit "$1"
}

gate() { # gate <command...>
  current="$*"
  printf '== %s\n' "$current"
  "$@" 2>&1 | tee "$log"
  local code=${PIPESTATUS[0]}
  [ "$code" -eq 0 ] || fail "$code"
  gates=$((gates + 1))
}

want() { # want <extended regex the command's output must contain>
  if ! grep -Eq -- "$1" "$log"; then
    printf 'GATE FAILED: %s (output lacks %s)\n' "$current" "$1" >&2
    exit 1
  fi
}

# Ignored lib tests allowed. Drops to 0 when the claim_latency and large_board
# ignored tests are retired.
lib_ignored_max=2

suite() { # suite <regex locating the "N/N passed" result line>
  local actual
  actual=$(grep -E -- "$1" "$log" | tail -n 1)
  if [ -z "$actual" ]; then
    printf 'GATE FAILED: %s (output lacks %s)\n' "$current" "$1" >&2
    exit 1
  fi
  if [[ $actual =~ ([0-9]+)/([0-9]+)\ passed ]] \
    && [ "${BASH_REMATCH[1]}" -eq "${BASH_REMATCH[2]}" ] \
    && [ "${BASH_REMATCH[1]}" -ge 1 ]; then
    return 0
  fi
  printf 'GATE FAILED: %s (not N/N passed with N >= 1)\n' "$current" >&2
  printf '  actual:   %s\n' "$actual" >&2
  exit 1
}

lib_result() { # the last cargo "test result:" line: ok, N >= 1, no failures, few ignores
  local actual
  actual=$(grep -E '^test result: ' "$log" | tail -n 1)
  if [[ $actual =~ ^test\ result:\ ok\.\ ([0-9]+)\ passed\;\ 0\ failed\;\ ([0-9]+)\ ignored ]] \
    && [ "${BASH_REMATCH[1]}" -ge 1 ] \
    && [ "${BASH_REMATCH[2]}" -le "$lib_ignored_max" ]; then
    return 0
  fi
  printf 'GATE FAILED: %s (want ok, N >= 1 passed, 0 failed, at most %s ignored)\n' "$current" "$lib_ignored_max" >&2
  printf '  actual:   %s\n' "$actual" >&2
  exit 1
}

refuse() { # refuse <extended regex that must match nothing>
  if grep -Eq -- "$1" "$log"; then
    printf 'GATE FAILED: %s (output matches %s)\n' "$current" "$1" >&2
    exit 1
  fi
}

silent() { # the command must print nothing at all
  if [ -s "$log" ]; then
    printf 'GATE FAILED: %s (expected no output)\n' "$current" >&2
    exit 1
  fi
}

if [ "$prebuilt" -eq 0 ]; then
  gate cargo fmt --check
  silent

  gate cargo test --offline --lib
  lib_result

  gate cargo clippy --offline --all-targets -- -D warnings
  refuse '^(warning|error)(\[|:)'

  gate cargo build --release
  want 'Finished'
fi

gate bash tests/cli.sh
suite '^[0-9]+/[0-9]+ passed \(cli, lmdb\)$'

gate python3 tests/mcp_client.py
suite '^[0-9]+/[0-9]+ passed \(mcp, lmdb\)$'

gate python3 tests/daemon.py
suite '^daemon: [0-9]+/[0-9]+ passed \(http, lmdb\)$'

gate bash tests/race.sh
want '^ok: [0-9]+ processes claimed'

gate bash tests/migrate.sh
if grep -Eq '^SKIP migrate: Python lmdb unavailable offline \(use uv run --with lmdb\)$' "$log"; then
  :
else
  suite '^migrate: [0-9]+/[0-9]+ passed \(scratch LMDB, stepwise\)$'
fi

gate bash tests/install.sh
suite '^[0-9]+/[0-9]+ passed \(installer\)$'

gate bash tests/agentboard-manager.sh
suite '^[0-9]+/[0-9]+ passed \(manager launcher\)$'

gate bash tests/agentboard-orchestrator.sh
suite '^[0-9]+/[0-9]+ passed \(orchestrator launcher\)$'

gate bash tests/counter-loop.sh
suite '^[0-9]+/[0-9]+ passed \(counter loop\)$'

gate python3 scripts/sync-tool-count.py --check
want '^MCP router: [0-9]+ tools; published counts match$'

gate python3 tests/doc-names.py
want '^doc-names: [0-9]+ pages, [0-9]+ CLI names, [0-9]+ MCP names passed$'

gate python3 scripts/doc-overlap.py
refuse '^FAIL'

if [ "$full" -eq 1 ]; then
  gate cargo test --offline --lib -- --ignored --nocapture claim_latency
  want '^claim latency, 8 processes over 1000 tasks: p50=[0-9.]+ms p95=[0-9.]+ms$'
else
  echo 'skip: claim_latency (--full)'
fi

printf 'GATES OK: %s gates passed\n' "$gates"
