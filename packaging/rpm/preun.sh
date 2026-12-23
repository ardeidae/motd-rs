# $1 is 0 on removal: an upgrade must leave an enabled timer alone.
if [ "$1" -eq 0 ]; then
    if command -v systemctl >/dev/null 2>&1; then
        systemctl --no-reload disable --now motd-rs.timer >/dev/null 2>&1 || :
    fi
    # Otherwise pam_motd would go on showing the last report until a reboot.
    rm -f /run/motd.d/50-motd-rs.motd
fi
