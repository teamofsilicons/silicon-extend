#!/usr/bin/env bash
# All backend tests against a finished image. Ends with 0 only if every one of them ran and passed.
#
#   deploy/pods/test.sh IMAGE
set -euo pipefail
image=${1:?Which image? Usage: deploy/pods/test.sh IMAGE}
here=$(cd "$(dirname "$0")" && pwd)
docker image inspect "$image" >/dev/null 2>&1 || docker pull "$image"

out=$(mktemp)
trap 'rm -f "$out"' EXIT
bash "$here/two-copies.sh" "$image" | tee "$out"
# Its last line, and as many checks as it has: a test that stops early or tests nothing doesn't count.
tail -1 "$out" | grep -qx 'two copies: all passed'
passed=$(grep -c '^PASS ' "$out")
[ "$passed" -ge 15 ] || { echo "only $passed checks ran"; exit 1; }
echo "all backend tests passed: $passed checks"
