#!/bin/sh
# Turns a THROWAWAY virtual machine into a busy "server" for a motd-rs test
# fixture: software RAID (one healthy array, one degraded), btrfs subvolumes,
# ZFS datasets (when the kernel ships the module, as Ubuntu does), XFS, an NFS
# mount, a bind mount, mount points with spaces, accents and long names, a
# nearly full filesystem, one nearly out of inodes, and failed or
# restarting systemd units with non-ASCII descriptions.
#
# Usage (as root, in the VM):  sh prepare-server-vm.sh --yes
# Then, still in the VM:       sh capture-fixture.sh server
#
# Everything lives on sparse image files under /var/lib/motd-fixture, attached
# as loop devices and mounted by hand: nothing is written to /etc/fstab, so
# the setup does NOT survive a reboot. Capture right after running it. Take a
# VirtualBox snapshot first if you want to run it again.
#
# Debian or Ubuntu only (apt). It refuses to run outside a virtual machine.

set -eu

STATE=/var/lib/motd-fixture

die() {
    printf 'prepare-server-vm: %s\n' "$*" >&2
    exit 1
}
say() {
    printf '\n== %s\n' "$*"
}

[ "${1:-}" = --yes ] || die "this reconfigures the whole machine (packages, RAID, mounts, units). Run it in a throwaway VM with: $0 --yes"
[ "$(id -u)" = 0 ] || die "run it as root"
command -v apt-get >/dev/null 2>&1 || die "Debian or Ubuntu only (apt-get not found)"
virt=$(systemd-detect-virt --vm 2>/dev/null || true)
case $virt in
    '' | none) die "not a virtual machine (systemd-detect-virt --vm says '${virt:-nothing}')" ;;
esac
[ -e "$STATE" ] && die "$STATE exists: already prepared. Restore the snapshot (or reboot and delete it) to start again"

mkdir -p "$STATE"

# Creates a sparse image file of the given size and attaches it as a loop
# device; prints the device.
image() {
    truncate -s "$2" "$STATE/$1.img"
    losetup --find --show "$STATE/$1.img"
}

# Fills a mounted filesystem up to about <percent> of its usable space, the
# way df counts it (used / (used + available)).
fill_space() {
    # shellcheck disable=SC2046 # split df's two numbers into $3 and $4
    set -- "$1" "$2" $(df -B1 --output=used,avail "$1" | tail -n 1)
    want=$(( ($3 + $4) * $2 / 100 - $3 ))
    if [ "$want" -gt 0 ]; then fallocate -l "$want" "$1/remplissage.bin"; fi
}

# Creates empty files until about <percent> of the inodes are used.
fill_inodes() {
    # shellcheck disable=SC2046 # split df's two numbers into $3 and $4
    set -- "$1" "$2" $(df --output=itotal,iused "$1" | tail -n 1)
    n=$(( $3 * $2 / 100 - $4 ))
    mkdir -p "$1/fichiers"
    i=0
    while [ "$i" -lt "$n" ]; do
        : >"$1/fichiers/f$i"
        i=$((i + 1))
    done
}

say "Packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
# No recommends: mdadm would pull a mail server in.
apt-get install -y -q --no-install-recommends \
    mdadm nfs-kernel-server btrfs-progs xfsprogs e2fsprogs nginx
zfs=no
if modinfo zfs >/dev/null 2>&1; then
    apt-get install -y -q --no-install-recommends zfsutils-linux && zfs=yes
fi

say "Software RAID: md0 healthy RAID1 (ext4), md1 degraded RAID1 (xfs)"
a=$(image raid0-a 256M)
b=$(image raid0-b 256M)
mdadm --create /dev/md0 --run --level=1 --raid-devices=2 --metadata=1.2 "$a" "$b"
mdadm --wait /dev/md0 || true   # let the initial resync finish: a clean array
mkfs.ext4 -q -L donnees /dev/md0
mkdir -p /srv/raid
mount /dev/md0 /srv/raid
# XFS wants at least 300 MiB. "missing" = built with one member only.
c=$(image raid1-a 512M)
mdadm --create /dev/md1 --run --level=1 --raid-devices=2 --metadata=1.2 "$c" missing
mkfs.xfs -q -L sauvegardes /dev/md1
mkdir -p /srv/sauvegardes
mount /dev/md1 /srv/sauvegardes

say "Bind mount of a directory of md0"
mkdir -p /srv/raid/www /var/www/site
mount --bind /srv/raid/www /var/www/site

say "btrfs with two subvolumes mounted separately"
d=$(image btrfs 512M)
mkfs.btrfs -q -L volumes "$d"
mkdir -p /mnt/btrfs-top /srv/btrfs/data /srv/btrfs/instantanes
mount "$d" /mnt/btrfs-top
btrfs subvolume create /mnt/btrfs-top/@data >/dev/null
btrfs subvolume create /mnt/btrfs-top/@instantanes >/dev/null
umount /mnt/btrfs-top
rmdir /mnt/btrfs-top
mount -o subvol=@data "$d" /srv/btrfs/data
mount -o subvol=@instantanes "$d" /srv/btrfs/instantanes

say "Mount points with spaces, accents and a long name"
e=$(image partage 256M)
mkfs.ext4 -q -L partage "$e"
mkdir -p "/srv/Données partagées"
mount "$e" "/srv/Données partagées"
long="/srv/archives/projets-clients-2026/exercice-comptable-clôturé-version-définitive"
f=$(image archives 128M)
mkfs.ext4 -q -L archives "$f"
mkdir -p "$long"
mount "$f" "$long"
fill_space "$long" 88

say "A filesystem nearly out of inodes (space mostly free)"
g=$(image inodes 64M)
mkfs.ext4 -q -N 2048 -L petits-fichiers "$g"
mkdir -p /srv/cache-vignettes
mount "$g" /srv/cache-vignettes
fill_inodes /srv/cache-vignettes 97

say "NFS: this machine exports a directory to itself"
mkdir -p /srv/export /mnt/nfs
mkdir -p /etc/exports.d
echo '/srv/export 127.0.0.1(rw,sync,no_subtree_check)' >/etc/exports.d/motd-fixture.exports
systemctl enable --now nfs-server
exportfs -ra
mount -t nfs -o vers=4.2 127.0.0.1:/srv/export /mnt/nfs

if [ "$zfs" = yes ]; then
    say "ZFS pool with two datasets"
    truncate -s 512M "$STATE/zfs.img"
    zpool create -f -m none reserve "$STATE/zfs.img"
    zfs create -o mountpoint=/srv/zfs/projets reserve/projets
    zfs create -o mountpoint=/srv/zfs/utilisateurs reserve/utilisateurs
else
    say "ZFS skipped: this kernel has no zfs module"
fi

say "systemd units: failed, restarting, running with a long name"
u=/etc/systemd/system
cat >"$u/sauvegarde-nocturne.service" <<'EOF'
[Unit]
Description=Sauvegarde nocturne — base de données « clients »

[Service]
Type=oneshot
ExecStart=/bin/sh -c 'echo "disque de sauvegarde absent" >&2; exit 3'
EOF
cat >"$u/app-worker@.service" <<'EOF'
[Unit]
Description=Worker de l'application, instance %i

[Service]
ExecStart=/bin/false
EOF
# Fails, then waits an hour before the next try: stays "activating (auto-restart)".
cat >"$u/agent-supervision.service" <<'EOF'
[Unit]
Description=Agent de supervision (redémarre en boucle)

[Service]
ExecStart=/bin/false
Restart=always
RestartSec=1h
EOF
cat >"$u/collecte-des-indicateurs-de-performance-du-serveur-principal.service" <<'EOF'
[Unit]
Description=Collecte des indicateurs de performance du serveur principal

[Service]
ExecStart=/bin/sleep infinity
EOF
# A network mount whose export does not exist: a failed .mount unit.
cat >"$u/mnt-archives.mount" <<'EOF'
[Unit]
Description=Archives sur le NAS

[Mount]
What=127.0.0.1:/srv/inexistant
Where=/mnt/archives
Type=nfs
Options=vers=4.2,soft,timeo=10,retrans=1
EOF
systemctl daemon-reload
for unit in sauvegarde-nocturne.service app-worker@1.service app-worker@2.service \
    agent-supervision.service collecte-des-indicateurs-de-performance-du-serveur-principal.service \
    mnt-archives.mount; do
    systemctl start "$unit" 2>/dev/null || true
done
systemctl start nginx 2>/dev/null || true

say "Result"
cat /proc/mdstat
df -hT -x tmpfs -x devtmpfs -x squashfs -x overlay
df -i /srv/cache-vignettes
systemctl list-units --state=failed --no-pager --plain --no-legend || true
systemctl list-units --state=activating --no-pager --plain --no-legend || true

printf '\nprepare-server-vm: done. Capture now (it does not survive a reboot):\n  sh capture-fixture.sh server\n'
