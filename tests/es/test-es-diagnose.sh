#!/usr/bin/env bash
# Unit tests for classify_exit in scripts/es-diagnose.sh (no Docker, no ES).
#
#   tests/es/test-es-diagnose.sh
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck source=../../scripts/es-diagnose.sh
source "$REPO_ROOT/scripts/es-diagnose.sh"

fails=0
expect() { # NAME PATTERN ARGS...
  local name="$1" pattern="$2" got
  shift 2
  got="$(classify_exit "$@")"
  if [[ "$got" == $pattern* ]]; then
    echo "  PASS  $name"
  else
    echo "  FAIL  $name (expected '$pattern...', got '$got')" >&2
    fails=$((fails + 1))
  fi
}

expect "U1 137 + OOMKilled -> container OOM"   "container OOM"        137 true
expect "U2 137, no OOMKilled -> outside kill"  "SIGKILL from outside" 137 false
expect "U3 143 -> stopped normally"            "stopped normally"     143 false
expect "U4 0 -> clean exit"                    "clean exit"           0 false
expect "U5 other code -> crash"                "crash (exit 1)"       1 false
expect "U6 running"                            "running"              running false

if ((fails)); then echo "$fails failed" >&2; exit 1; fi
echo "all passed"
