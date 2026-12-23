# $1 is the number of installed versions: 1 on a first install, 2 on an upgrade.
# The first install follows the system's presets, like any packaged unit:
# Fedora and RHEL leave the timer disabled unless the admin says otherwise.
if [ -d /run/systemd/system ]; then
    systemctl daemon-reload || :
fi
if [ "$1" -eq 1 ] && command -v systemctl >/dev/null 2>&1; then
    systemctl --no-reload preset motd-rs.timer >/dev/null 2>&1 || :
fi
