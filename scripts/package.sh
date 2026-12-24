#!/bin/sh
# Package a release binary that is already built, as a tarball, a .deb and
# a .rpm (the last two only for the architectures that have one).
#
#   scripts/package.sh tools               install the packaging tools
#   scripts/package.sh <target> [out-dir]  package target/<target>/release/motd-rs
#                                          into out-dir (default: target/dist)
#
# The CI, the release workflow and a developer run this same script.
set -eu

# Pinned, so that a new version of a tool cannot change or break a release.
CARGO_DEB=3.8.0
CARGO_GENERATE_RPM=0.21.1

die() {
    echo "package.sh: $*" >&2
    exit 1
}

cd "$(dirname "$0")/.."

case ${1-} in
    tools)
        cargo install --locked "cargo-deb@$CARGO_DEB" "cargo-generate-rpm@$CARGO_GENERATE_RPM"
        exit
        ;;
    x86_64-unknown-linux-musl | aarch64-unknown-linux-musl) formats="deb rpm" ;;
    # No rpm: no supported rpm distribution has a 32-bit ARM port.
    arm-unknown-linux-musleabihf) formats="deb" ;;
    *) die "usage: package.sh tools | <target> [out-dir]" ;;
esac

target=$1
out=${2:-target/dist}
bin=target/$target/release/motd-rs
[ -f "$bin" ] || die "$bin is missing: build it first (cargo build --release --target $target)"

need() { # <tool> <version>
    found=$("$1" --version 2>/dev/null) || found=none
    [ "${found##* }" = "$2" ] || die "$1 $2 needed (found: $found): run scripts/package.sh tools"
}
need cargo-deb "$CARGO_DEB"
case $formats in *rpm*) need cargo-generate-rpm "$CARGO_GENERATE_RPM" ;; esac

mkdir -p "$out"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)

# Same layout as the repository, so that the links of the README work.
name=motd-rs-$version-$target
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name/packaging"
install -m 755 "$bin" "$stage/$name/motd-rs"
install -m 644 README.md CHANGELOG.md LICENSE "$stage/$name/"
for item in packaging/*; do
    case $item in
        packaging/deb | packaging/rpm) ;; # package scripts, of no use by hand
        *) cp -R "$item" "$stage/$name/packaging/" ;;
    esac
done
tar -C "$stage" --sort=name --owner=0 --group=0 --numeric-owner --mode=u=rwX,go=rX \
    -czf "$out/$name.tar.gz" "$name"

for format in $formats; do
    case $format in
        # The release profile has stripped the binary already.
        deb) cargo deb --quiet --no-build --no-strip --target "$target" -o "$out/" ;;
        # An rpm version cannot hold a "-". "~" sorts before the final
        # version (1.0.0~rc1 < 1.0.0); cargo-deb does the same by itself.
        rpm)
            cargo generate-rpm --target "$target" -o "$out/" \
                --set-metadata "version = \"$(echo "$version" | sed 's/-/~/')\""
            ;;
    esac
done
# GitHub renames release files with a "~", and they would no longer match
# SHA256SUMS. Only the file name changes, not the version inside.
for file in "$out"/*~*; do
    [ -e "$file" ] || continue # no match: not a pre-release
    mv "$file" "$out/$(basename "$file" | tr '~' '.')"
done
ls -l "$out"
