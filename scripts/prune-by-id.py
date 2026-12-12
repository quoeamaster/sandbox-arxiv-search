#!/usr/bin/env python3
"""Delete exactly the docs that `arxiv-search ingest FILE` created, by _id.

    scripts/prune-by-id.py FILE [--yes]

- Deletes from the alias `arxiv` (its write index, where ingest writes) and
  `arxiv-rogue-v1`, by _id only: never match_all or
  delete-by-query (AGENTS.md test-data rule). Ids not present are skipped.
- _id per line: the record's `id` (non-blank string), else `<file name>#L<N>`.
  Must stay the same rule as backend/src/ingest/line.rs (`parse_line`, `rogue_line_id`).
- Needs ES_URL in the environment (set from .env in the dev container).
- Asks for `yes` first; `--yes` skips the question (scripted runs).

When to run:
- A load of FILE failed or warned: prune before the next run.
- You need a clean baseline to re-run a load of FILE (e.g. to re-check `overwrite`).
- After a manual sample load into the real index.
Then wait 60 s before ingesting the same ids again (ES keeps delete versions for
`index.gc_deletes`, 60 s, and the versioned ingest would get conflicts).

Not for test fixtures (tests clean up themselves), and not a way to reset the index:
it only deletes ids derived from FILE.
"""
import json
import os
import sys
import urllib.request

INDICES = ("arxiv", "arxiv-rogue-v1")  # alias: bulk delete goes to its write index
BATCH_LINES = 2500


def ids_of(path):
    """Yield the _id each non-blank line of `path` was stored under."""
    source = os.path.basename(path)
    with open(path, "rb") as f:
        for n, raw in enumerate(f, 1):
            text = raw.decode("utf-8", "replace").rstrip("\r\n")
            if not text.strip():
                continue
            try:
                doc = json.loads(text)
                doc_id = doc.get("id") if isinstance(doc, dict) else None
            except ValueError:
                doc_id = None
            if isinstance(doc_id, str) and doc_id.strip():
                yield n, doc_id
            else:
                yield n, f"{source}#L{n}"


def delete(es, ids, counts):
    body = "".join(
        json.dumps({"delete": {"_index": ix, "_id": i}}) + "\n" for i in ids for ix in INDICES
    ).encode()
    req = urllib.request.Request(
        es + "/_bulk", data=body, method="POST",
        headers={"Content-Type": "application/x-ndjson"},
    )
    resp = json.load(urllib.request.urlopen(req, timeout=120))
    for item in resp["items"]:
        status = item["delete"]["status"]
        if status == 200:
            counts["deleted"] += 1
        elif status == 404:
            counts["not_found"] += 1
        else:
            sys.exit(f"delete failed, stopping: {item}")


def main():
    args = [a for a in sys.argv[1:] if a != "--yes"]
    if len(args) != 1:
        sys.exit(__doc__)
    path = args[0]
    es = os.environ.get("ES_URL", "").rstrip("/")
    if not es:
        sys.exit("ES_URL is not set (e.g. http://elasticsearch:9200)")
    if not os.path.isfile(path):
        sys.exit(f"cannot read {path}")

    if "--yes" not in sys.argv[1:]:
        print(f"Delete every doc that ingesting {path} created, from {', '.join(INDICES)} at {es}?")
        if input("Type yes to continue: ").strip() != "yes":
            sys.exit("aborted, nothing deleted")

    counts = {"lines": 0, "deleted": 0, "not_found": 0}
    batch = []
    for n, doc_id in ids_of(path):
        counts["lines"] = n
        batch.append(doc_id)
        if len(batch) >= BATCH_LINES:
            delete(es, batch, counts)
            batch = []
            if n % 250_000 < BATCH_LINES:
                print(f"{n} lines pruned", file=sys.stderr, flush=True)
    if batch:
        delete(es, batch, counts)
    urllib.request.urlopen(
        urllib.request.Request(es + "/" + ",".join(INDICES) + "/_refresh", method="POST")
    )
    # Each id is deleted in both indices, so most ids also report one not_found.
    print(json.dumps({"file": os.path.basename(path), **counts}))
    print("wait 60 s before ingesting the same ids again (index.gc_deletes)", file=sys.stderr)


if __name__ == "__main__":
    main()
