#!/usr/bin/env bash
# All backend tests against a finished image. Ends with 0 only if every one of them ran and passed.
#
#   deploy/pods/test.sh IMAGE [TEST…]     which tests, and what else can be set: deploy/pods/run.sh
#
# Without a name it runs what the pod needs to go live with the one copy deploy/pod.yaml asks for.
set -euo pipefail
image=${1:?Which image? Usage: deploy/pods/test.sh IMAGE [TEST…]}
shift
if [ $# = 0 ]; then set -- calls restart upgrade practice; fi
here=$(cd "$(dirname "$0")" && pwd)
docker image inspect "$image" >/dev/null 2>&1 || docker pull "$image"

out=$(mktemp)
trap 'rm -f "$out"' EXIT
all=0
failed=()
for test in "$@"; do
  # As many checks as each has: a test that stops early or tests nothing doesn't count.
  case "$test" in
    calls) least=4 ;;
    restart) least=5 ;;
    upgrade) least=7 ;;
    practice) least=3 ;;
    two-copies) least=12 ;;
    *) echo "there is no test $test"; exit 2 ;;
  esac
  # Keep one stuck part from hiding the result of every other pod check.
  if ! timeout --signal=TERM --kill-after=30s 8m bash "$here/run.sh" "$image" "$test" | tee "$out" || ! tail -1 "$out" | grep -qx "$test: all passed"; then
    failed+=("$test")
    continue
  fi
  passed=$(grep -c '^PASS ' "$out")
  if [ "$passed" -lt "$least" ]; then
    echo "only $passed checks of $test ran"
    failed+=("$test")
  fi
  all=$((all + passed))
done
if [ ${#failed[@]} != 0 ]; then
  echo "FAILED: ${failed[*]}"
  exit 1
fi
echo "all backend tests passed: $all checks in $# tests"
