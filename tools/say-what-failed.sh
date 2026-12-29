#!/usr/bin/env bash
# Repeats in the summary of a run on GitHub what has gone wrong, so that nobody has to look for it
# in the log.
#
#   tools/say-what-failed.sh <file with the output>
#
# From the output of cargo test this is the part about the failed tests, from any other the end.
set -euo pipefail

text="$(tr -d '\r' < "$1" | awk '
  /^---- .* stdout ----$/ { inside = 1 }
  /^failures:$/ || /^test result:/ { inside = 0 }
  inside && NF { print }')"
[ -n "$text" ] || text="$(tail -n 30 "$1" | tr -d '\r')"
# The characters with a meaning of their own, and what fits into one message.
text="$(head -c 30000 <<< "$text" | sed 's/%/%25/g' | awk '{ printf "%s%%0A", $0 }')"
echo "::error title=What has failed::$text"
