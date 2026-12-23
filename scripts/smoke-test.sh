#!/bin/sh
# Run a static release binary in containers of every supported distribution:
# it must exit 0, print nothing on stderr, and give a complete report.
#
#   scripts/smoke-test.sh <target> [binary]
#                     (default: target/<target>/release/motd-rs; needs docker and jq,
#                      and a static qemu for the ARM targets: package qemu-user-static,
#                      or qemu-user from Debian 13 and Ubuntu 26.04 on)
#
# Only the files come from the distribution: the kernel is the one of this
# machine, and there is no systemd.
set -eu

die() {
    echo "smoke-test.sh: $*" >&2
    exit 1
}

target=${1-}
bin=${2:-$(dirname "$0")/../target/$target/release/motd-rs}
# The ARM lists use the per-architecture repositories: pulling debian:12 for
# another platform would replace the local debian:12 image.
# One line per image: <image> <start of the expected OS name>
case $target in
    x86_64-unknown-linux-musl)
        platform=linux/amd64 arch=x86_64 qemu=
        images='debian:12 Debian GNU/Linux 12
debian:13 Debian GNU/Linux 13
ubuntu:20.04 Ubuntu 20.04
ubuntu:22.04 Ubuntu 22.04
ubuntu:24.04 Ubuntu 24.04
rockylinux/rockylinux:8 Rocky Linux 8
rockylinux/rockylinux:9 Rocky Linux 9
almalinux:10 AlmaLinux 10
fedora:latest Fedora Linux
alpine:latest Alpine Linux'
        ;;
    aarch64-unknown-linux-musl)
        platform=linux/arm64 arch=aarch64 qemu=qemu-aarch64
        images='arm64v8/debian:12 Debian GNU/Linux 12
arm64v8/debian:13 Debian GNU/Linux 13
arm64v8/ubuntu:24.04 Ubuntu 24.04
arm64v8/almalinux:10 AlmaLinux 10'
        ;;
    arm-unknown-linux-musleabihf)
        platform=linux/arm/v7 arch=arm qemu=qemu-arm
        images='arm32v7/debian:12 Debian GNU/Linux 12
arm32v7/debian:13 Debian GNU/Linux 13'
        ;;
    *) die "usage: smoke-test.sh <target> [binary]" ;;
esac

[ -x "$bin" ] || die "$bin is missing or not executable"
bin=$(realpath "$bin")
command -v jq >/dev/null || die "jq is missing"
if [ -n "$qemu" ]; then
    # It must be static to start in the containers. Older releases have a
    # dynamic qemu-<arch> next to qemu-<arch>-static; newer ones have only the
    # first name, and it is static.
    qemu=$(command -v "$qemu-static" || command -v "$qemu") ||
        die "$qemu is missing: install qemu-user-static or qemu-user"
    qemu=$(realpath "$qemu")
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# motd-rs is the only program run in the container, so the emulator can be
# started by hand: nothing to register in the kernel of this machine.
run() { # <image> <user> <motd-rs options>
    image=$1 user=$2
    shift 2
    # Long deadline: emulation on a busy CI runner is slow.
    set -- --deadline 10000 "$@"
    if [ -n "$qemu" ]; then
        set -- -v "$qemu:/qemu:ro" --entrypoint /qemu "$image" /motd-rs "$@"
    else
        set -- --entrypoint /motd-rs "$image" "$@"
    fi
    # arm1176 is the ARMv6 CPU of the first Raspberry Pi and of the Zero: an
    # ARMv7 instruction in the binary is an error. Other emulators have no such CPU.
    [ "$arch" != arm ] || set -- -e QEMU_CPU=arm1176 "$@"
    docker run --rm --platform "$platform" --network none --read-only \
        --user "$user" -v "$bin:/motd-rs:ro" "$@"
}

check() { # <image> <start of the OS name>
    # Pulled first, so that its progress does not end up in stderr below.
    docker image inspect "$1" >/dev/null 2>&1 ||
        docker pull --quiet --platform "$platform" "$1" >/dev/null || return 1

    run "$1" 0 --format json >"$tmp/json" 2>"$tmp/stderr" || return 1
    [ ! -s "$tmp/stderr" ] || return 1
    jq -e --arg os "$2" --arg arch "$arch" '
        (.host.os | startswith($os))
        and (.host.arch | startswith($arch))
        and ([.sections[].error] | all(. == null))
        and ([.sections[].items[].status] | all(. != "unknown"))
        and ([.sections.load, .sections.memory, .sections.disks] | all(.items | length > 0))
        ' "$tmp/json" >/dev/null || return 1

    # As an ordinary user, like a login shell.
    run "$1" 65534 --color never --charset ascii >"$tmp/text" 2>"$tmp/stderr" || return 1
    [ ! -s "$tmp/stderr" ] || return 1
    grep -qF "$2" "$tmp/text" || return 1
    ! LC_ALL=C grep -q '[^ -~]' "$tmp/text"
}

# Every image is tried, so that one run shows all the failures.
failed=0
while read -r image os; do
    : >"$tmp/json" && : >"$tmp/text" && : >"$tmp/stderr"
    if check "$image" "$os" </dev/null; then
        echo "ok      $image"
    else
        echo "FAILED  $image"
        cat "$tmp/stderr" "$tmp/json" "$tmp/text"
        failed=1
    fi
done <<LIST
$images
LIST
exit "$failed"
