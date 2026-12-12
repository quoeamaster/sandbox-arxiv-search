#!/usr/bin/env bash
# Run every backend test on its own and keep its stdout + stderr as evidence.
#
#   scripts/test-output.sh
#
# Output: backend/tests/output/<test-file.rs>-<test-fn-name>.out (git-ignored), one per test,
# ending with `exit: <code>`. Unit tests use the source path with `/` → `-`
# (e.g. src-ingest-line.rs-<fn>.out); integration tests use the file name (ingest_es.rs-<fn>.out).
# Prints PASS / FAIL per test and a total; exits 1 if any test failed.
#
# When to run: as the last step of a backend change, after `cargo fmt`, `cargo clippy` and
# `cargo test` pass. Not for edit–test loops (use `cargo test`). Needs Elasticsearch up
# (`ES_URL`), because the integration tests use it.
#
# Only the per-test files are replaced; `cli-*.out` (load / prune runs) are kept.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT/backend"
out=tests/output
mkdir -p "$out"
find "$out" -maxdepth 1 -name '*.out' ! -name 'cli-*' -delete
pass=0
fail=0

run_one() { # $1 = cargo target flags, $2 = full test path, $3 = output file name
  local file="$out/$3" rc status
  # shellcheck disable=SC2086 # $1 holds several flags on purpose
  cargo test -q $1 -- --exact "$2" --nocapture --test-threads 1 >"$file" 2>&1
  rc=$?
  echo "exit: $rc" >>"$file"
  if [ "$rc" -eq 0 ]; then pass=$((pass + 1)); status=PASS; else fail=$((fail + 1)); status=FAIL; fi
  printf '%s  %s\n' "$status" "$file"
}

list_tests() { # $@ = cargo target flags
  cargo test -q "$@" -- --list --format terse 2>/dev/null | sed -n 's/: test$//p'
}

# Unit tests: module path a::b::tests::fn → src/a/b.rs
while read -r t; do
  mod=${t%::tests::*}
  fn=${t##*::}
  src="src/${mod//:://}.rs"
  [ -f "$src" ] || src="src/lib.rs"
  run_one "--lib" "$t" "${src//\//-}-$fn.out"
done < <(list_tests --lib)

# Integration tests: tests/<name>.rs
for f in tests/*.rs; do
  name=$(basename "$f" .rs)
  while read -r t; do
    run_one "--test $name" "$t" "$name.rs-$t.out"
  done < <(list_tests --test "$name")
done

echo "passed: $pass  failed: $fail"
[ "$fail" -eq 0 ]
