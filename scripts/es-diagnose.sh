#!/usr/bin/env bash
# Why did Elasticsearch stop? Run on the HOST (the dev container has no docker CLI), from the repo root.
# Prints the container state with a verdict, recent docker events, memory use, and the tail of
# the ES logs that compose.yml mounts at ./logs/es. Read-only.
# Keep it bash 3.2 compatible (macOS /bin/bash).
#
#   scripts/es-diagnose.sh [CONTAINER]        # default: arxiv-es
#   SINCE=72h scripts/es-diagnose.sh          # docker events window (default 24h)

# classify_exit STATUS_OR_EXIT_CODE OOMKILLED -> one-line verdict (pure; unit-tested)
classify_exit() {
  local code="$1" oom="$2"
  case "$code" in
    running) echo "running: ES is up" ;;
    137)
      if [ "$oom" = "true" ]; then
        echo "container OOM: the mem_limit in compose.yml was hit (raise mem_limit, or lower the heap)"
      else
        echo "SIGKILL from outside: Docker VM out of memory, or docker kill (check the 'kill' events and the Docker Desktop memory size)"
      fi ;;
    143) echo "stopped normally (SIGTERM: docker stop / compose down)" ;;
    0) echo "clean exit" ;;
    *) echo "crash (exit $code): see logs/es/hs_err_pid*.log and the server log" ;;
  esac
}

section() { printf '\n== %s ==\n' "$1"; }

main() {
  local name="${1:-arxiv-es}" since="${SINCE:-24h}"
  local root logs state status code oom f found
  root="$(cd "$(dirname "$0")/.." && pwd)"
  logs="$root/logs/es"

  command -v docker >/dev/null 2>&1 || { echo "docker not found: run this on the host, not in dev" >&2; return 1; }
  if ! state="$(docker inspect "$name" --format \
      '{{.State.Status}}|{{.State.ExitCode}}|{{.State.OOMKilled}}|{{.State.StartedAt}}|{{.State.FinishedAt}}|{{.RestartCount}}' 2>/dev/null)"; then
    echo "container '$name' not found (docker compose up -d elasticsearch)" >&2
    return 1
  fi
  IFS='|' read -r status code oom started finished restarts <<EOF
$state
EOF

  section "state ($name)"
  echo "Status=$status ExitCode=$code OOMKilled=$oom RestartCount=$restarts"
  echo "StartedAt=$started FinishedAt=$finished"
  if [ "$status" = "running" ]; then
    echo "verdict: $(classify_exit running "$oom")"
  else
    echo "verdict: $(classify_exit "$code" "$oom")"
  fi

  section "docker events, last $since (oom / die / kill)"
  docker events --since "$since" --until "$(date +%s)" \
    --filter "container=$name" --filter event=oom --filter event=die --filter event=kill \
    --format '{{.Time}} {{.Action}} exitCode={{index .Actor.Attributes "exitCode"}}' 2>/dev/null \
    | while read -r t rest; do echo "$(date -r "$t" 2>/dev/null || date -d "@$t") $rest"; done
  echo "(end of events)"

  section "memory now"
  docker stats --no-stream --format 'table {{.Name}}\t{{.MemUsage}}\t{{.MemPerc}}' 2>/dev/null || echo "n/a"

  section "server log tail ($logs)"
  found=""
  for f in "$logs"/*_server.json; do
    [ -f "$f" ] || continue
    found=1
    echo "-- $f"
    tail -n 50 "$f"
  done
  [ -n "$found" ] || echo "none"

  section "JVM crash files / heap dumps"
  found=""
  for f in "$logs"/hs_err_pid*.log "$logs"/*.hprof; do
    [ -f "$f" ] || continue
    found=1
    ls -l "$f"
  done
  [ -n "$found" ] || echo "none in logs/es (heap dumps go to the esdata volume: docker exec $name ls /usr/share/elasticsearch/data)"
}

# Run only when executed, not when sourced by tests/es/test-es-diagnose.sh
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  main "$@"
fi
