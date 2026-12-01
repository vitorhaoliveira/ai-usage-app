#!/usr/bin/env bash
# Checks an installed build: the status line answers and the app stays open.
set -euo pipefail
exe="$1"
# Never touch the data of an installed app.
export AI_USAGE_DATA_DIR="${AI_USAGE_DATA_DIR:-$(mktemp -d)}"
resets=$(($(date +%s) + 3600))
out=$(echo "{\"rate_limits\":{\"five_hour\":{\"used_percentage\":42,\"resets_at\":$resets}}}" | "$exe" statusline)
echo "status line: $out"
[[ "$out" == *"5h 58% left"* ]]
"$exe" &
pid=$!
sleep 10
kill -0 "$pid"
echo "app still running after 10 s"
kill "$pid"
