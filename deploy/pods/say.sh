#!/usr/bin/env bash
# For GitHub: runs a command, and when it fails puts its error lines on the run's first page.
#
#   deploy/pods/say.sh COMMAND…
set -o pipefail
said=$(mktemp)
"$@" 2>&1 | tee "$said"
code=$?
if [ "$code" != 0 ]; then
  errors=$(sed 's/\x1b\[[0-9;]*m//g' "$said" |
    grep -E -A7 '^(error|Error|FAIL|failures:|---- |the upload|copy [12] ended|.*panicked at|test .* FAILED)' |
    grep -vE '^( *\||--| *$)' | cut -c1-420)
  if [ -z "$errors" ]; then errors=$(tail -12 "$said" | cut -c1-300); fi
  for part in 0 1 2; do
    text=$(printf '%s' "$errors" | tr '\n' ' ' | cut -c$((part * 1450 + 1))-$((part * 1450 + 1450)))
    if [ -n "$text" ]; then echo "::error::$text"; fi
  done
  # The run's first page shows only the newest: the last step repeats them all at the end.
  if [ -n "${RUNNER_TEMP:-}" ]; then printf '%s\n' "== ${SAY_AS:-$*}" "$errors" >>"$RUNNER_TEMP/failed"; fi
fi
exit "$code"
