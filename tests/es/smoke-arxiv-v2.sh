#!/usr/bin/env bash
# Smoke test for migration 0002 (arxiv-v2 + arxiv-v2-pipeline). Loads the first N lines of the dump
# plus 3 hand-made test docs into INDEX, checks the typed mapping, then deletes EXACTLY the docs it
# inserted (by _id, never match_all), even if an assertion fails. Ids are run-unique
# (`zz-test-smoke2-<uuid>-<original id>`) and every check is scoped to them.
#
#   INDEX=arxiv-v2 tests/es/smoke-arxiv-v2.sh [N=1000]   # before the alias swap
#   tests/es/smoke-arxiv-v2.sh [N=1000]                  # after it (INDEX defaults to alias arxiv)
set -euo pipefail

: "${ES_URL:?ES_URL is not set (e.g. http://elasticsearch:9200)}"
ES_URL="${ES_URL%/}"
DUMP="${ARXIV_DUMP:-/data/arxiv-metadata-oai-snapshot.json}"
N="${1:-1000}"
INDEX="${INDEX:-arxiv}"
MAIN=arxiv-v2
ROGUE=arxiv-rogue-v1

run="zz-test-smoke2-$(cat /proc/sys/kernel/random/uuid)"
tmp="$(mktemp -d)"            # samples go to a temp dir, never to /data
fails=0
pass() { echo "  PASS  $1"; }
fail() { echo "  FAIL  $1" >&2; fails=$((fails + 1)); }
check() { if [[ "$2" == "true" ]]; then pass "$1"; else fail "$1 (got: $2)"; fi; }
q() { curl -sS -H 'Content-Type: application/json' "$ES_URL$1" ${2:+--data-binary "$2"}; }
count() { q "/$1/_count" | jq .count; }
hits() { q "/$INDEX/_search" "$1" | jq .hits.total.value; }

# ---- test data ---------------------------------------------------------------------------
head -n "$N" "$DUMP" | jq -c --arg run "$run" '.id = $run + "-" + .id' > "$tmp/sample.ndjson"
cat > "$tmp/extra.ndjson" <<'EOF'
{"id":"test-baddate-1","submitter":"Smoke Test","authors":"A. Tester","title":"Bad date 1","comments":null,"journal-ref":null,"doi":null,"report-no":null,"categories":"cs.IR","license":null,"abstract":"smoke test document","versions":[{"version":"v1","created":"not a date"}],"update_date":"2026-12-06","authors_parsed":[["Tester","A.",""]]}
{"id":"test-isodate-1","submitter":"Smoke Test","authors":"A. Tester","title":"ISO date 1","comments":null,"journal-ref":null,"doi":null,"report-no":null,"categories":"cs.IR","license":null,"abstract":"smoke test document","versions":[{"version":"v1","created":"2026-12-06T10:00:00Z"}],"update_date":"2026-12-06","authors_parsed":[["Tester","A.",""]]}
{"id":"test-unknown-1","submitter":"Smoke Test","authors":"A. Tester","title":"Unknown field","comments":null,"journal-ref":null,"doi":null,"report-no":null,"categories":"cs.IR","license":null,"abstract":"smoke test document","versions":[{"version":"v1","created":"Mon, 2 Apr 2007 19:41:34 GMT"}],"update_date":"2026-12-06","authors_parsed":[["Tester","A.",""]],"unexpected_field":"x"}
EOF
jq -c --arg run "$run" '.id = $run + "-" + (.id | ltrimstr("test-"))' "$tmp/extra.ndjson" >> "$tmp/sample.ndjson"
jq -r .id "$tmp/sample.ndjson" > "$tmp/ids.txt"
ids_json="$(jq -R . "$tmp/ids.txt" | jq -sc .)"
# Values taken from the sample itself, so the checks don't depend on fixed dump content.
doi="$(jq -rn 'first(inputs | select(.doi != null) | .doi)' "$tmp/sample.ndjson")"
license="$(jq -rn 'first(inputs | select(.license != null) | .license)' "$tmp/sample.ndjson")"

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

# ---- load --------------------------------------------------------------------------------
echo "loading $N dump lines + 3 test docs into $INDEX"
jq -c '{index:{_id:.id}}, .' "$tmp/sample.ndjson" > "$tmp/bulk.ndjson"
bulk="$(curl -sS -H 'Content-Type: application/x-ndjson' "$ES_URL/$INDEX/_bulk?refresh=wait_for" \
  --data-binary "@$tmp/bulk.ndjson")"
# Exactly one item may fail: baddate-1 (S5).
check "bulk: only $run-baddate-1 rejected" "$(jq --arg id "$run-baddate-1" \
  '[.items[].index | select(.error) | ._id] == [$id]' <<<"$bulk")"
check "$MAIN has N+1 new docs (N dump lines + isodate-1)" \
  "$(jq -n --argjson a "$(count "$MAIN")" --argjson b "$before_main" --argjson n "$N" '$a - $b == $n + 1')"

# S1 mapping types
check "S1 mapping types" "$(q "/$MAIN/_mapping" | jq --arg m "$MAIN" '.[$m].mappings.properties as $p | [
  ($p.id.type == "keyword"), ($p.categories.type == "keyword"), ($p.license.type == "keyword"),
  ($p.authors_parsed.type == "keyword"), ($p.versions.properties.version.type == "keyword"),
  ($p.submitter.type == "text" and $p.submitter.fields.keyword.type == "keyword"),
  ([$p.authors, $p["report-no"], $p.title, $p.comments, $p["journal-ref"], $p.doi, $p.abstract]
     | all(.type == "text" and (has("fields") | not))),
  ($p.update_date.type == "date"), ($p.versions.properties.created.type == "date")] | all')"

# S2 term on keyword fields (scoped by ids)
f() { jq -nc --argjson ids "$ids_json" --argjson t "$1" '{size:0, track_total_hits:true, query:{bool:{filter:[$t, {ids:{values:$ids}}]}}}'; }
check "S2 term id" "$(jq -n --argjson h "$(hits "$(f "{\"term\":{\"id\":\"$run-0704.0002\"}}")")" '$h == 1')"
check "S2 term categories=cs.CG" "$(jq -n --argjson h "$(hits "$(f '{"term":{"categories":"cs.CG"}}')")" '$h >= 1')"
check "S2 term versions.version=v2" "$(jq -n --argjson h "$(hits "$(f '{"term":{"versions.version":"v2"}}')")" '$h >= 1')"
check "S2 term license=$license" "$(jq -n --argjson h "$(hits "$(f "$(jq -nc --arg l "$license" '{term:{license:$l}}')")")" '$h >= 1')"
check "S2 term submitter.keyword" "$(jq -n --argjson h "$(hits "$(f '{"term":{"submitter.keyword":"Smoke Test"}}')")" '$h == 1')"

# S3 full text
check "S3 match title" "$(jq -n --argjson h "$(hits "$(f '{"match":{"title":"ISO date"}}')")" '$h >= 1')"
check "S3 match_phrase doi=$doi" "$(jq -n --argjson h "$(hits "$(f "$(jq -nc --arg d "$doi" '{match_phrase:{doi:$d}}')")")" '$h >= 1')"

# S4 date ranges on the real record 0704.0002 (update_date 2008-12-13, v1 created 2007-03-31)
check "S4 range update_date" "$(jq -n --argjson h "$(hits "$(f "{\"bool\":{\"filter\":[{\"range\":{\"update_date\":{\"gte\":\"2008-12-13\",\"lte\":\"2008-12-13\"}}},{\"term\":{\"id\":\"$run-0704.0002\"}}]}}")")" '$h == 1')"
check "S4 range versions.created" "$(jq -n --argjson h "$(hits "$(f "{\"bool\":{\"filter\":[{\"range\":{\"versions.created\":{\"gte\":\"2007-03-31\",\"lt\":\"2007-04-01\"}}},{\"term\":{\"id\":\"$run-0704.0002\"}}]}}")")" '$h == 1')"

# S5 bad created -> rejected by the mapping (400), not stored; ISO created is accepted
check "S5 $run-baddate-1 rejected with 400" "$(jq --arg id "$run-baddate-1" \
  '[.items[].index | select(._id == $id) | .status] == [400]' <<<"$bulk")"
check "S5 $run-baddate-1 not in $MAIN" "$(q "/$MAIN/_doc/$run-baddate-1" | jq '.found == false')"
check "S5 $run-isodate-1 (ISO created) stored" "$(q "/$MAIN/_doc/$run-isodate-1" | jq '.found')"

# S6 unknown field -> rogue
check "S6 $run-unknown-1 in $ROGUE with rogue_reason" "$(q "/$ROGUE/_doc/$run-unknown-1" \
  | jq '.found and (._source.rogue_reason | test("unexpected_field"))')"
check "S6 $run-unknown-1 not in $MAIN" "$(q "/$MAIN/_doc/$run-unknown-1" | jq '.found == false')"
