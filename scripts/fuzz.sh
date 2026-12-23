#!/bin/sh
# Fuzzes the parsers, the config loader and the text helpers.
#
#   scripts/fuzz.sh [seconds per target, default 60] [target...]
#
# Needs cargo-fuzz (cargo install --locked cargo-fuzz) and a C++ compiler.
# Stops at the first crash. Its input is left in fuzz/artifacts/<target>/; add
# it to the tests of the function at fault along with the fix.
set -eu

cd "$(dirname "$0")/.."

seconds=${1:-60}
[ $# -eq 0 ] || shift
[ $# -gt 0 ] || set -- parsers config text

for target; do
    # New inputs are saved in the first directory. The others only give the
    # seeds: the captured machines, plus the default config.
    mkdir -p "fuzz/corpus/$target"
    echo "== $target: ${seconds}s"
    # No sanitizer: they look for memory errors, which safe Rust does not have,
    # and they need a nightly toolchain. Panics, integer overflows (cargo-fuzz
    # turns debug assertions on), hangs and memory blow-ups are still caught.
    cargo fuzz run --sanitizer none "$target" \
        "fuzz/corpus/$target" tests/fixtures packaging -- \
        -max_total_time="$seconds" -timeout=5 -rss_limit_mb=1024 -print_final_stats=1
done
