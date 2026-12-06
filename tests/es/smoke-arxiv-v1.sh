#!/usr/bin/env bash
# Smoke test for migration 0001 (arxiv-v1 + pipeline + rogue index + alias).
# Run after scripts/es-migrate.sh. Loads the first N lines of the dump plus 3 hand-made
# test docs through the alias `arxiv`, checks the results, then deletes EXACTLY the docs
# it inserted (by _id, never match_all), even if an assertion fails.
#
#   tests/es/smoke-arxiv-v1.sh [N=1000]
set -euo pipefail

: "${ES_URL:?ES_URL is not set (e.g. http://elasticsearch:9200)}"
ES_URL="${ES_URL%/}"
DUMP="${ARXIV_DUMP:-/data/arxiv-metadata-oai-snapshot.json}"
N="${1:-1000}"
MAIN=arxiv-v1
ROGUE=arxiv-rogue-v1

tmp="$(mktemp -d)"            # samples go to a temp dir, never to /data
fails=0
pass() { echo "  PASS  $1"; }
fail() { echo "  FAIL  $1" >&2; fails=$((fails + 1)); }
check() { if [[ "$2" == "true" ]]; then pass "$1"; else fail "$1 (got: $2)"; fi; }
q() { curl -sS -H 'Content-Type: application/json' "$ES_URL$1" ${2:+--data-binary "$2"}; }
count() { q "/$1/_count" | jq .count; }

# ---- test data ---------------------------------------------------------------------------
head -n "$N" "$DUMP" > "$tmp/sample.ndjson"
cat >> "$tmp/sample.ndjson" <<'EOF'
{"id":"test-baddate-1","submitter":"Smoke Test","authors":"A. Tester","title":"Bad date 1","comments":null,"journal-ref":null,"doi":null,"report-no":null,"categories":"cs.IR","license":null,"abstract":"smoke test document","versions":[{"version":"v1","created":"not a date"}],"update_date":"2026-12-06","authors_parsed":[["Tester","A.",""]]}
{"id":"test-baddate-2","submitter":"Smoke Test","authors":"A. Tester","title":"Bad date 2","comments":null,"journal-ref":null,"doi":null,"report-no":null,"categories":"cs.IR","license":null,"abstract":"smoke test document","versions":[{"version":"v1","created":"2026-12-06T10:00:00Z"}],"update_date":"2026-12-06","authors_parsed":[["Tester","A.",""]]}
{"id":"test-unknown-1","submitter":"Smoke Test","authors":"A. Tester","title":"Unknown field","comments":null,"journal-ref":null,"doi":null,"report-no":null,"categories":"cs.IR","license":null,"abstract":"smoke test document","versions":[{"version":"v1","created":"Mon, 2 Apr 2007 19:41:34 GMT"}],"update_date":"2026-12-06","authors_parsed":[["Tester","A.",""]],"unexpected_field":"x"}
EOF
jq -r .id "$tmp/sample.ndjson" > "$tmp/ids.txt"
ids_json="$(jq -R . "$tmp/ids.txt" | jq -sc .)"

# Refuse to run if any test id already exists: overwriting and then deleting it would destroy real data.
existing="$(q "/$MAIN,$ROGUE/_search" "$(jq -nc --argjson ids "$ids_json" \
  '{size:0, track_total_hits:true, query:{ids:{values:$ids}}}')" | jq .hits.total.value)"
if [[ "$existing" != "0" ]]; then
  echo "abort: $existing of the test ids already exist in $MAIN/$ROGUE; not touching real data" >&2
  rm -rf "$tmp"; exit 2
fi
before_main="$(count "$MAIN")"; before_rogue="$(count "$ROGUE")"

cleanup() {
  echo "cleanup: deleting $(wc -l < "$tmp/ids.txt") test ids from $MAIN and $ROGUE"
  jq -R -c --arg m "$MAIN" --arg r "$ROGUE" '({delete:{_index:$m,_id:.}}, {delete:{_index:$r,_id:.}})' \
    "$tmp/ids.txt" > "$tmp/delete.ndjson"
  curl -sS -o /dev/null -H 'Content-Type: application/x-ndjson' \
    "$ES_URL/_bulk?refresh=wait_for" --data-binary "@$tmp/delete.ndjson"
  local after_main after_rogue
  after_main="$(count "$MAIN")"; after_rogue="$(count "$ROGUE")"
  if [[ "$after_main" == "$before_main" && "$after_rogue" == "$before_rogue" ]]; then
    echo "  PASS  doc counts restored ($MAIN=$after_main, $ROGUE=$after_rogue)"
  else
    echo "  FAIL  doc counts not restored ($MAIN $before_main->$after_main, $ROGUE $before_rogue->$after_rogue)" >&2
    fails=$((fails + 1))
  fi
  rm -rf "$tmp"
  if [[ $fails -eq 0 ]]; then echo "smoke test: OK"; else echo "smoke test: $fails failure(s)" >&2; exit 1; fi
}
trap cleanup EXIT

# ---- load through the alias --------------------------------------------------------------
echo "loading $N dump lines + 3 test docs into alias arxiv"
jq -c '{index:{_id:.id}}, .' "$tmp/sample.ndjson" > "$tmp/bulk.ndjson"
bulk="$(curl -sS -H 'Content-Type: application/x-ndjson' "$ES_URL/arxiv/_bulk?refresh=wait_for" \
  --data-binary "@$tmp/bulk.ndjson")"
check "bulk has no errors" "$(jq '.errors == false' <<<"$bulk")"
[[ "$(jq .errors <<<"$bulk")" == "false" ]] || jq -c '[.items[].index | select(.error)][:3]' <<<"$bulk" >&2

# ---- assertions --------------------------------------------------------------------------
check "alias arxiv -> $MAIN" "$(q /_alias/arxiv | jq --arg m "$MAIN" 'keys == [$m]')"
check "$MAIN has N+2 new docs" "$(jq -n --argjson a "$(count "$MAIN")" --argjson b "$before_main" --argjson n "$N" '$a - $b == $n + 2')"

check "match on abstract returns hits" "$(q /arxiv/_search \
  '{"size":0,"query":{"match":{"abstract":"galaxy"}}}' | jq '.hits.total.value > 0')"

check "term categories.keyword=cs.CG matches 0704.0002" "$(q /arxiv/_search \
  '{"query":{"bool":{"filter":[{"term":{"categories.keyword":"cs.CG"}},{"ids":{"values":["0704.0002"]}}]}}}' \
  | jq '.hits.total.value == 1')"

check "_source.categories is an array" "$(q /arxiv/_doc/0704.0002 | jq '._source.categories == ["math.CO","cs.CG"]')"

check "terms agg on categories.keyword has no combined values" "$(q /arxiv/_search \
  '{"size":0,"aggs":{"c":{"terms":{"field":"categories.keyword","size":1000}}}}' \
  | jq '(.aggregations.c.buckets | length) > 0 and all(.aggregations.c.buckets[]; (.key | test("\\s")) | not)')"

check "dump docs have versions.created_dt" "$(q /arxiv/_doc/0704.0001 \
  | jq '._source.versions | length > 0 and all(.[]; .created_dt != null and .created_parse_error == false)')"

check "no dump doc has a date parse error" "$(q /arxiv/_search \
  '{"size":0,"query":{"bool":{"filter":[{"term":{"versions.created_parse_error":true}}],"must_not":[{"prefix":{"id.keyword":"test-"}}]}}}' \
  | jq '.hits.total.value == 0')"

for id in test-baddate-1 test-baddate-2; do
  check "$id flagged created_parse_error, no created_dt" "$(q "/arxiv/_doc/$id" \
    | jq '.found and (._source.versions[0] | .created_parse_error == true and has("created_dt") == false)')"
done

check "test-unknown-1 rerouted to $ROGUE with rogue_reason" "$(q "/$ROGUE/_doc/test-unknown-1" \
  | jq '.found and (._source.rogue_reason | test("unexpected_field"))')"
check "test-unknown-1 not in $MAIN" "$(q "/$MAIN/_doc/test-unknown-1" | jq '.found == false')"
