#!/bin/sh
# Time a release binary: fails when a median is above the limit.
#
#   scripts/bench.sh [binary] [max median in ms, default 20]
#                     (default binary: target/x86_64-unknown-linux-musl/release/motd-rs;
#                      needs hyperfine and jq)
#
# The goal is 10 ms on a Raspberry Pi 4. The default limit is looser: shared CI
# machines are noisy, and this has to catch a real slowdown (a section that
# blocks, a scan of every process), not a busy neighbour. The median is judged
# for the same reason; p95 is only shown.
#
# Prints a Markdown table, which CI also shows in the job summary.
set -eu

die() {
    echo "bench.sh: $*" >&2
    exit 1
}

root=$(dirname "$0")/..
bin=${1:-$root/target/x86_64-unknown-linux-musl/release/motd-rs}
max=${2:-20}

[ -x "$bin" ] || die "no executable at $bin"
for tool in hyperfine jq; do
    command -v "$tool" > /dev/null || die "$tool is not installed"
done
jq -en --arg max "$max" '$max | tonumber > 0' > /dev/null 2>&1 || die "not a limit in ms: $max"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# "this machine" covers the real /proc, the syscalls and D-Bus, with the default
# config whatever is installed here. "server" always has the same content: many
# mounts, RAID, failed units. -N: no shell, whose start would be measured too.
# hyperfine also fails if the binary does.
hyperfine -N --style none --warmup 10 --min-runs 200 --export-json "$tmp/bench.json" \
    -n 'this machine' "'$bin' --color never --config '$root/packaging/config.toml'" \
    -n 'server fixture' "'$bin' --color never --sysroot '$root/tests/fixtures/server' --config '$root/tests/fixtures/server/golden.toml'" \
    > /dev/null

# One {name, times} per run, times in ms and sorted. The export of hyperfine 2 is
# laid out differently from the one of 1.x, which distributions still ship.
jq '[.results[] | {
        name: (.name // .command),
        times: ([.times // [.measurements[].time_wall_clock.value] | .[] * 1000] | sort)
    } | . + {median: .times[(.times | length) / 2 | floor], p95: .times[(.times | length) * 0.95 | floor]}]
    ' "$tmp/bench.json" > "$tmp/runs.json"

jq -r --argjson max "$max" '
    def round2: . * 100 | round / 100;
    "| Run | Median (ms) | p95 (ms) | Runs | Limit (ms) |",
    "|---|---|---|---|---|",
    (.[] | "| \(.name) | \(.median | round2) | \(.p95 | round2) | \(.times | length) | \($max) |")
' "$tmp/runs.json"

jq -e --argjson max "$max" 'length == 2 and all(.[]; .median != null and .median <= $max)' \
    "$tmp/runs.json" > /dev/null || die "median above $max ms"
