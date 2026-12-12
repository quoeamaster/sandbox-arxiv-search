#!/usr/bin/env bash
# Apply Elasticsearch schema migrations in order, sqlite-style.
#
#   scripts/es-migrate.sh            apply all pending migrations
#   scripts/es-migrate.sh --status   list applied / pending migrations
#
# Migrations: resources/es-migrations/NNNN_<action>_<index>.json
#   { "id": "NNNN", "description": "...", "steps": [ { "method", "path", "body" }, ... ] }
# Applied migrations are recorded in the ES index `arxiv-migrations` (doc _id = migration id).
# Never edit an applied migration file: add a new numbered one instead.
set -euo pipefail

: "${ES_URL:?ES_URL is not set (e.g. http://elasticsearch:9200)}"
ES_URL="${ES_URL%/}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MIGRATIONS_DIR="${MIGRATIONS_DIR:-$REPO_ROOT/resources/es-migrations}"
TRACKING_INDEX="arxiv-migrations"

# es METHOD PATH [BODY]: prints the response body; returns 1 on a non-2xx status.
es() {
  local method="$1" path="$2" body="${3:-}" out status
  out="$(mktemp)"
  if [[ -n "$body" ]]; then
    status="$(curl -sS -o "$out" -w '%{http_code}' -X "$method" -H 'Content-Type: application/json' \
      "$ES_URL$path" --data-binary "$body")"
  else
    status="$(curl -sS -o "$out" -w '%{http_code}' -X "$method" "$ES_URL$path")"
  fi
  cat "$out"; rm -f "$out"
  [[ "$status" =~ ^2 ]]
}

ensure_tracking_index() {
  if ! curl -sSf -o /dev/null -I "$ES_URL/$TRACKING_INDEX" 2>/dev/null; then
    echo "creating tracking index $TRACKING_INDEX"
    es PUT "/$TRACKING_INDEX" '{
      "settings": { "number_of_shards": 1, "number_of_replicas": 0 },
      "mappings": { "dynamic": "strict", "properties": {
        "id": { "type": "keyword" }, "file": { "type": "keyword" }, "checksum": { "type": "keyword" },
        "description": { "type": "text" }, "applied_at": { "type": "date" } } } }' >/dev/null \
      || { echo "error: cannot create $TRACKING_INDEX" >&2; exit 1; }
  fi
}

# applied_checksum ID: prints the recorded checksum, or nothing if not applied.
applied_checksum() {
  local resp
  resp="$(curl -sS "$ES_URL/$TRACKING_INDEX/_doc/$1")"
  jq -r 'if .found then ._source.checksum else empty end' <<<"$resp"
}

shopt -s nullglob
files=("$MIGRATIONS_DIR"/*.json)
[[ ${#files[@]} -gt 0 ]] || { echo "no migrations in $MIGRATIONS_DIR"; exit 0; }

ensure_tracking_index

mode="${1:-apply}"
applied_count=0
for file in "${files[@]}"; do
  name="$(basename "$file")"
  jq -e '.id and (.steps | type == "array")' "$file" >/dev/null \
    || { echo "error: $name is not a valid migration (needs .id and .steps[])" >&2; exit 1; }
  id="$(jq -r .id "$file")"
  checksum="$(sha256sum "$file" | cut -d' ' -f1)"
  recorded="$(applied_checksum "$id")"

  if [[ -n "$recorded" ]]; then
    [[ "$recorded" == "$checksum" ]] \
      || echo "warning: $name was changed after it was applied (checksum differs); add a new migration instead" >&2
    [[ "$mode" == "--status" ]] && echo "applied  $id  $name"
    continue
  fi
  if [[ "$mode" == "--status" ]]; then echo "pending  $id  $name"; continue; fi

  echo "applying $id  $name"
  steps="$(jq '.steps | length' "$file")"
  for ((i = 0; i < steps; i++)); do
    method="$(jq -r ".steps[$i].method" "$file")"
    path="$(jq -r ".steps[$i].path" "$file")"
    body="$(jq -c ".steps[$i].body // empty" "$file")"
    echo "  step $((i + 1))/$steps: $method $path"
    if ! resp="$(es "$method" "$path" "$body")"; then
      echo "error: step $((i + 1)) of $name failed; migration NOT recorded. Response:" >&2
      jq . <<<"$resp" >&2 2>/dev/null || echo "$resp" >&2
      exit 1
    fi
  done

  record="$(jq -n --arg id "$id" --arg file "$name" --arg checksum "$checksum" \
    --arg description "$(jq -r '.description // ""' "$file")" \
    --arg applied_at "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    '{id: $id, file: $file, checksum: $checksum, description: $description, applied_at: $applied_at}')"
  es PUT "/$TRACKING_INDEX/_doc/$id?refresh=wait_for" "$record" >/dev/null \
    || { echo "error: $name applied but could not be recorded in $TRACKING_INDEX" >&2; exit 1; }
  applied_count=$((applied_count + 1))
done

[[ "$mode" == "--status" ]] || echo "done: $applied_count migration(s) applied"
