#!/usr/bin/env bash
# Smoke test: the ES memory limit, heap and log mount from compose.yml are live.
# Read-only: writes no documents. Run in the dev container after recreating ES.
#
#   tests/es/smoke-es-memory.sh
set -euo pipefail

: "${ES_URL:?ES_URL is not set (e.g. http://elasticsearch:9200)}"
ES_URL="${ES_URL%/}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
LOGS="$REPO_ROOT/logs/es"
LIMIT=$((6 * 1024 * 1024 * 1024))
HEAP=$((3 * 1024 * 1024 * 1024))

fails=0
pass() { echo "  PASS  $1"; }
fail() { echo "  FAIL  $1" >&2; fails=$((fails + 1)); }
check() { if [[ "$2" == "$3" ]]; then pass "$1"; else fail "$1 (expected $3, got $2)"; fi; }

stats="$(curl -sS "$ES_URL/_nodes/stats/os,jvm")"
args="$(curl -sS "$ES_URL/_nodes/jvm?filter_path=nodes.*.jvm.input_arguments")"

check "I1 cgroup memory limit = 6 GiB" \
  "$(jq -r '[.nodes[].os.cgroup.memory.limit_in_bytes][0]' <<<"$stats")" "$LIMIT"
check "I2 heap max = 3 GiB" \
  "$(jq -r '[.nodes[].jvm.mem.heap_max_in_bytes][0]' <<<"$stats")" "$HEAP"
check "I3 HeapDumpPath on the data volume" \
  "$(jq -r '[.nodes[].jvm.input_arguments[]] | any(. == "-XX:HeapDumpPath=/usr/share/elasticsearch/data")' <<<"$args")" "true"

if compgen -G "$LOGS/*_server.json" >/dev/null; then pass "I4a server log in logs/es"; else fail "I4a no *_server.json in $LOGS"; fi
if compgen -G "$LOGS/gc.log*" >/dev/null; then pass "I4b gc.log in logs/es"; else fail "I4b no gc.log in $LOGS"; fi

if ((fails)); then echo "$fails failed" >&2; exit 1; fi
echo "all passed"
