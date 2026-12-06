# Elasticsearch schema migrations

How the Elasticsearch schema (mappings, ingest pipelines, aliases) is stored, applied and changed. It's stored as numbered migrations, sqlite-style, not as a static mapping file.

Supporting files:

| File | Purpose |
|------|---------|
| `resources/es-migrations/*.json` | The schema history, one numbered migration per change |
| `resources/es-migrations/0001_create_arxiv-v1.json` | v1: pipeline `arxiv-v1-pipeline`, indices `arxiv-v1` and `arxiv-rogue-v1`, alias `arxiv` |
| `scripts/es-migrate.sh` | Applies pending migrations and records them in `arxiv-migrations` |
| `tests/es/smoke-arxiv-v1.sh` | Smoke test for v1 on a dump sample. It deletes its own test data. |
| `docs/prd/arxiv-index-schema-v1.md` | PRD behind v1: the decisions, edge cases and acceptance criteria |

---

## 1. Aim / Goal

The schema lives in `resources/es-migrations/` as an ordered series of migrations, and `scripts/es-migrate.sh` applies each one exactly once. The backend reads and writes only through the alias **`arxiv`**. A schema change is a new migration (new index, reindex, alias swap), not a change to backend code.

| Name in ES | Kind | Purpose |
|---|---|---|
| `arxiv` | alias, write index | What the backend (ingest and serve) uses. It points to the current schema version. |
| `arxiv-v1` | index | v1: every field is `text` + `.keyword`, `dynamic: strict`, default pipeline `arxiv-v1-pipeline` |
| `arxiv-v1-pipeline` | ingest pipeline | Splits `categories` into an array, parses `versions[].created` into `created_dt` / `created_parse_error`, and reroutes docs with unknown fields |
| `arxiv-rogue-v1` | index | Docs the pipeline rejected, kept with a `rogue_reason`. It accepts any shape (`dynamic: false`). |
| `arxiv-migrations` | index | One doc per applied migration: `id`, `file`, `checksum`, `description`, `applied_at` |

> Note: **never edit a migration that has been applied.** The runner skips it by id, so your change would never reach Elasticsearch. It only prints a checksum warning. Add a new numbered migration instead.

> Note: v1's `_source.categories` is an **array**, e.g. `["math.CO","cs.CG"]`, not the dump's string separated by spaces.

---

## 2. Plan

### Step 0: Prerequisites

- Run everything inside the `dev` sandbox container, with Elasticsearch healthy (`docker compose up -d`).
- `ES_URL` is set (`http://elasticsearch:9200` in the sandbox). `curl`, `jq` and `sha256sum` are in the image.

### Step 1: Apply the migrations

Run `scripts/es-migrate.sh` ([Resources § 3.2](#32-scriptses-migratesh)). The first time, it creates the tracking index `arxiv-migrations`. It then applies each pending file in `resources/es-migrations/` in file-name order:

1. **Steps run in order.** Each step is one HTTP call (`method`, `path`, `body`).
2. **It stops at the first failure.** On a non-2xx response the runner prints the ES error and exits. The migration isn't recorded, so after fixing the problem you rerun it.
3. **Running it again is safe.** Applied ids are skipped.

### Step 2: Add a new migration (e.g. v2 after the v1 data analysis)

1. Create `resources/es-migrations/NNNN_<action>_<index>.json` with the next number, e.g. `0002_create_arxiv-v2.json`. The format is in [Resources § 3.1](#31-resourceses-migrations0001_create_arxiv-v1json).
2. Typical steps for a new schema version:
   - `PUT /_ingest/pipeline/arxiv-v2-pipeline`, if the pipeline changes
   - `PUT /arxiv-v2` with the new mapping, `_meta.schema_version: 2` and `index.default_pipeline`
   - `POST /_reindex?wait_for_completion=true` from `arxiv-v1` to `arxiv-v2`. Reindex sends docs through the destination's default pipeline. For a full dump, consider `wait_for_completion=false` and tracking the task instead.
   - `POST /_aliases` with `remove` (`arxiv-v1` → `arxiv`) and `add` (`arxiv-v2` → `arxiv`, `is_write_index: true`) in a **single** call, so the swap is atomic.
3. Write a PRD and a smoke test for the new version under `tests/es/`.
4. Delete the old index only in a later migration, once v2 is confirmed.

### Step 3: Test against a real index without leaving data behind

Every test that writes to a real index must delete **exactly** the docs it inserted: by `_id`, never with `match_all`, and from a `trap`/teardown so the cleanup also runs on failure. This avoids duplicates and surprising query results. `tests/es/smoke-arxiv-v1.sh` is the reference ([Resources § 3.3](#33-testsessmoke-arxiv-v1sh)). It also refuses to run if any of its ids already exist, so it can never overwrite and then delete real data.

### Step 4: Verify

```bash
scripts/es-migrate.sh --status            # → applied  0001  0001_create_arxiv-v1.json
curl -s "$ES_URL/_alias/arxiv"            # → {"arxiv-v1":{"aliases":{"arxiv":{"is_write_index":true}}}}
tests/es/smoke-arxiv-v1.sh                # → every line PASS, "doc counts restored", "smoke test: OK"
```

---

## 3. Resources

### 3.1 `resources/es-migrations/0001_create_arxiv-v1.json`

Every migration file has this shape. The full v1 mapping and pipeline are in the file itself and are explained in the [PRD](prd/arxiv-index-schema-v1.md#3-inputs-and-outputs).

```json
{
  "id": "0001",
  "description": "Create arxiv-v1 (all fields text + .keyword), its ingest pipeline, the rogue index arxiv-rogue-v1 and the alias arxiv -> arxiv-v1",
  "steps": [
    { "method": "PUT",  "path": "/_ingest/pipeline/arxiv-v1-pipeline", "body": { "processors": ["..."], "on_failure": ["..."] } },
    { "method": "PUT",  "path": "/arxiv-rogue-v1", "body": { "settings": { "...": "..." }, "mappings": { "dynamic": false, "...": "..." } } },
    { "method": "PUT",  "path": "/arxiv-v1",       "body": { "settings": { "index.default_pipeline": "arxiv-v1-pipeline", "...": "..." }, "mappings": { "dynamic": "strict", "...": "..." } } },
    { "method": "POST", "path": "/_aliases",       "body": { "actions": [ { "add": { "index": "arxiv-v1", "alias": "arxiv", "is_write_index": true } } ] } }
  ]
}
```

What v1 does with each field:

| Field(s) | Mapping | Pipeline |
|---|---|---|
| `id`, `submitter`, `authors`, `title`, `comments`, `journal-ref`, `doi`, `report-no`, `license`, `update_date`, `authors_parsed` | `text` + `.keyword` (`ignore_above: 256`) | none |
| `categories` | `text` + `.keyword` | `trim`, then `split` on `\s+`, so `.keyword` is an array of single categories |
| `abstract` | `text` only | none |
| `versions.version`, `versions.created` | `text` + `.keyword` | none |
| `versions.created_dt` | `date` | parsed from `created` with `EEE, d MMM yyyy HH:mm:ss z` (en, UTC); left out if parsing fails |
| `versions.created_parse_error` | `boolean` | `true` if `created` is missing or can't be parsed |
| any other field | rejected (`dynamic: strict`) | the doc goes to `arxiv-rogue-v1` with `rogue_reason: "unknown fields: [...]"` |

> Note: the pipeline can't catch a mapping error at index time, e.g. `title` arriving as an object. The ingest CLI has to send those bulk-item failures to `arxiv-rogue-v1` itself.

### 3.2 `scripts/es-migrate.sh`

See the file. Usage:

```bash
scripts/es-migrate.sh            # apply all pending migrations
scripts/es-migrate.sh --status   # list applied / pending
MIGRATIONS_DIR=/other/dir scripts/es-migrate.sh   # use a different migrations folder
```

### 3.3 `tests/es/smoke-arxiv-v1.sh`

See the file. It takes the first N lines of the dump (default 1000) plus 3 test docs: 2 with bad dates and 1 with an unknown field. It loads them through the alias `arxiv`, checks search, filter, aggregation, date parsing and rogue routing, and then deletes every inserted `_id` from `arxiv-v1` and `arxiv-rogue-v1`.

---

## 4. Scripts / Commands

All commands run **inside the `dev` container**, from `/workspace`.

### 4.1 Apply or inspect migrations

```bash
scripts/es-migrate.sh
scripts/es-migrate.sh --status
curl -s "$ES_URL/arxiv-migrations/_search?pretty"
```

### 4.2 Inspect the live schema

```bash
curl -s "$ES_URL/arxiv/_mapping" | jq .
curl -s "$ES_URL/_ingest/pipeline/arxiv-v1-pipeline" | jq .
curl -s "$ES_URL/_cat/indices/arxiv*?v"
```

### 4.3 Try the pipeline without indexing anything

```bash
curl -s -H 'Content-Type: application/json' "$ES_URL/_ingest/pipeline/arxiv-v1-pipeline/_simulate" -d '{
  "docs": [ { "_index": "arxiv-v1", "_source": { "id": "x", "categories": "math.CO cs.CG",
    "versions": [ { "version": "v1", "created": "Mon, 2 Apr 2007 19:41:34 GMT" } ] } } ] }' | jq .
```

### 4.4 Look at rogue documents

```bash
curl -s "$ES_URL/arxiv-rogue-v1/_search?size=20" | jq '.hits.hits[]._source | {id, rogue_reason}'
```

### 4.5 Run the smoke test

```bash
tests/es/smoke-arxiv-v1.sh          # 1000 dump lines
tests/es/smoke-arxiv-v1.sh 100000   # larger sample; still cleans up after itself
```

### 4.6 Start over on a local dev cluster (destructive)

```bash
curl -X DELETE "$ES_URL/arxiv-v1,arxiv-rogue-v1,arxiv-migrations"
curl -X DELETE "$ES_URL/_ingest/pipeline/arxiv-v1-pipeline"
scripts/es-migrate.sh
```

This deletes all indexed data. Use it only on the local sandbox cluster.
