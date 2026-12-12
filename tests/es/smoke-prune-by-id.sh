#!/usr/bin/env bash
# Smoke test for scripts/prune-by-id.py: ingest a small fixture with the real CLI (light mode),
# prune it by _id, and check that both indices are exactly as before. The fixture uses a
# run-UUID id prefix; a trap deletes exactly those ids (by _id) if anything fails.
#
#   tests/es/smoke-prune-by-id.sh
set -euo pipefail

: "${ES_URL:?ES_URL is not set (e.g. http://elasticsearch:9200)}"
ES_URL="${ES_URL%/}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
MAIN="$(curl -sS "$ES_URL/_alias/arxiv" | jq -r 'to_entries[] | select(.value.aliases.arxiv.is_write_index) | .key')"  # write index behind the alias
[[ -n "$MAIN" ]] || { echo "abort: alias arxiv has no write index" >&2; exit 2; }
ROGUE=arxiv-rogue-v1

run="zz-test-prune-$(cat /proc/sys/kernel/random/uuid)"
tmp="$(mktemp -d)"
fixture="$tmp/$run.json"
fails=0
pass() { echo "  PASS  $1"; }
fail() { echo "  FAIL  $1" >&2; fails=$((fails + 1)); }
check() { if [[ "$2" == "$3" ]]; then pass "$1"; else fail "$1 (expected $3, got $2)"; fi; }
q() { curl -sS -H 'Content-Type: application/json' "$ES_URL$1" ${2:+--data-binary "$2"}; }
counts() {
  curl -sS -o /dev/null -XPOST "$ES_URL/$MAIN,$ROGUE/_refresh"
  echo "$(q "/$MAIN/_count" | jq .count) $(q "/$ROGUE/_count" | jq .count)"
}

# ---- fixture: 2 good docs, 1 bad JSON line, 1 line without id ----------------------------------
cat > "$fixture" <<EOF
{"id":"$run-1","title":"prune smoke 1","update_date":"2026-12-08"}
{"id":"$run-2","title":"prune smoke 2","update_date":"2026-12-08"}
{"id":"$run-3", broken json
{"title":"no id here"}
EOF
ids=("$run-1" "$run-2" "$run.json#L3" "$run.json#L4")
ids_json="$(printf '%s\n' "${ids[@]}" | jq -R . | jq -sc .)"

existing="$(q "/$MAIN,$ROGUE/_search" "$(jq -nc --argjson ids "$ids_json" \
  '{size:0, track_total_hits:true, query:{ids:{values:$ids}}}')" | jq .hits.total.value)"
if [[ "$existing" != "0" ]]; then
  echo "abort: $existing of the test ids already exist; not touching real data" >&2
  rm -rf "$tmp"; exit 2
fi

cleanup() {
  local body=""
  for ix in "$MAIN" "$ROGUE"; do
    for id in "${ids[@]}"; do body+="$(jq -nc --arg ix "$ix" --arg id "$id" '{delete:{_index:$ix,_id:$id}}')"$'\n'; done
  done
  printf '%s' "$body" | curl -sS -o /dev/null -H 'Content-Type: application/x-ndjson' \
    -XPOST "$ES_URL/_bulk?refresh=true" --data-binary @-
  rm -rf "$tmp"
}
trap cleanup EXIT

before="$(counts)"
echo "counts before (main rogue): $before"

# ---- ingest with the real CLI ---------------------------------------------------------------
report="$(cargo run -q --manifest-path "$REPO_ROOT/backend/Cargo.toml" -- ingest "$fixture" --light --json)"
echo "$report"
check "ingest: indexed 2" "$(jq .indexed <<<"$report")" 2
check "ingest: rogue 2" "$(jq .rogue <<<"$report")" 2
during="$(counts)"
read -r b_main b_rogue <<<"$before"
check "docs added during the test" "$during" "$((b_main + 2)) $((b_rogue + 2))"

# ---- prune ----------------------------------------------------------------------------------
summary="$(python3 -I "$REPO_ROOT/scripts/prune-by-id.py" "$fixture" --yes)"
echo "$summary"
check "prune: 4 docs deleted" "$(jq .deleted <<<"$summary")" 4
check "counts back to the values before the test" "$(counts)" "$before"
left="$(q "/$MAIN,$ROGUE/_search" "$(jq -nc --argjson ids "$ids_json" \
  '{size:0, track_total_hits:true, query:{ids:{values:$ids}}}')" | jq .hits.total.value)"
check "no test id left" "$left" 0

prompt="$(echo no | python3 -I "$REPO_ROOT/scripts/prune-by-id.py" "$fixture" 2>&1 || true)"
check "without --yes, anything but 'yes' aborts" "$(grep -c 'aborted, nothing deleted' <<<"$prompt")" 1

if (( fails > 0 )); then echo "FAILED: $fails check(s)" >&2; exit 1; fi
echo "OK: all checks passed"
