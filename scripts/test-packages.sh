#!/bin/sh
# Install, run and remove the x86_64 packages of a directory in containers of
# the oldest supported Debian and RHEL families.
#
#   scripts/test-packages.sh [dir]      (default: target/dist; needs docker)
# The commands in single quotes are expanded in the containers.
# shellcheck disable=SC2016
set -eu

dir=$(cd "${1:-target/dist}" && pwd)

check() { # <image> <shell commands, run with the packages in /pkg>
    echo "== $1"
    docker run --rm --network none -v "$dir:/pkg:ro" "$1" sh -euc "$2"
}

check debian:12 '
    dpkg -i /pkg/motd-rs_*_amd64.deb
    motd-rs --check-config
    test -n "$(run-parts /etc/update-motd.d)"
    test ! -e /etc/systemd/system/timers.target.wants/motd-rs.timer
    dpkg -P motd-rs
    test ! -e /usr/bin/motd-rs
    test ! -e /etc/motd-rs'

check rockylinux/rockylinux:8 '
    rpm -i /pkg/motd-rs-*.x86_64.rpm
    rpm -V motd-rs
    motd-rs --check-config
    test -n "$(motd-rs)"
    test ! -e /etc/systemd/system/timers.target.wants/motd-rs.timer
    rpm -e motd-rs
    test ! -e /usr/bin/motd-rs
    test ! -e /etc/motd-rs'

echo "packages OK"
