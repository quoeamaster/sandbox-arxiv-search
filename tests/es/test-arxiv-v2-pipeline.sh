#!/usr/bin/env bash
# Unit tests for the arxiv-v2 ingest pipeline: runs it with _ingest/pipeline/_simulate, taking the
# pipeline body inline from migration 0002, so it works before 0002 is applied. Writes nothing.
#
#   tests/es/test-arxiv-v2-pipeline.sh
set -euo pipefail

: "${ES_URL:?ES_URL is not set (e.g. http://elasticsearch:9200)}"
ES_URL="${ES_URL%/}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
MIGRATION="$REPO_ROOT/resources/es-migrations/0002_create_arxiv-v2.json"
pipeline="$(jq -c '.steps[] | select(.path == "/_ingest/pipeline/arxiv-v2-pipeline") | .body' "$MIGRATION")"

fails=0
pass() { echo "  PASS  $1"; }
fail() { echo "  FAIL  $1" >&2; fails=$((fails + 1)); }
check() { if [[ "$2" == "$3" ]]; then pass "$1"; else fail "$1 (expected $3, got $2)"; fi; }

# simulate DOC_JSON -> the resulting doc ({_index, _source}) or the error
simulate() {
  curl -sS -H 'Content-Type: application/json' "$ES_URL/_ingest/pipeline/_simulate" \
    --data-binary "$(jq -nc --argjson p "$pipeline" --argjson d "$1" \
      '{pipeline: $p, docs: [{_index: "arxiv-v2", _id: "t", _source: $d}]}')" \
    | jq -c '.docs[0] | if .doc then {index: .doc._index, src: .doc._source} else {error: .error.reason} end'
}

raw='{"id":"0704.0002","categories":" math.CO  cs.CG ","update_date":"2008-12-13",
      "versions":[{"version":"v1","created":"Sat, 31 Mar 2007 02:26:18 GMT"}]}'
out="$(simulate "$raw")"
check "P1 raw line: categories split into an array" "$(jq -c .src.categories <<<"$out")" '["math.CO","cs.CG"]'
check "P1 raw line: stays in arxiv-v2" "$(jq -r .index <<<"$out")" "arxiv-v2"

v1doc='{"id":"0704.0002","categories":["math.CO","cs.CG"],
        "versions":[{"version":"v1","created":"Sat, 31 Mar 2007 02:26:18 GMT",
                     "created_dt":"2007-03-31T02:26:18.000Z","created_parse_error":false}]}'
out="$(simulate "$v1doc")"
check "P2 v1 doc: categories array kept" "$(jq -c .src.categories <<<"$out")" '["math.CO","cs.CG"]'
check "P2 v1 doc: versions has only version + created" "$(jq -c '.src.versions[0] | keys' <<<"$out")" '["created","version"]'
check "P2 v1 doc: stays in arxiv-v2" "$(jq -r .index <<<"$out")" "arxiv-v2"

out="$(simulate '{"id":"x","surprise":1}')"
check "P3 unknown top-level field -> rogue" "$(jq -r .index <<<"$out")" "arxiv-rogue-v1"
check "P3 rogue_reason names the field" "$(jq -r '.src.rogue_reason | contains("surprise")' <<<"$out")" "true"

out="$(simulate '{"id":"x","versions":[{"version":"v1","created":"Sat, 31 Mar 2007 02:26:18 GMT","extra":1}]}')"
check "P4 unknown versions.* field -> rogue" "$(jq -r .index <<<"$out")" "arxiv-rogue-v1"
check "P4 rogue_reason names versions.extra" "$(jq -r '.src.rogue_reason | contains("versions.extra")' <<<"$out")" "true"

out="$(simulate '{"id":"x","versions":[{"version":"v1","created":"x","created_dt":"y"}]}')"
check "P5 created_dt in raw input is removed, not rogue" \
  "$(jq -c '[.index, (.src.versions[0] | has("created_dt"))]' <<<"$out")" '["arxiv-v2",false]'

if ((fails)); then echo "$fails failed" >&2; exit 1; fi
echo "all passed"
