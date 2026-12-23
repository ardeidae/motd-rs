if [ -d /run/systemd/system ]; then
    systemctl daemon-reload || :
fi
# The package does not own its directories (cargo-generate-rpm cannot declare
# them): remove those left empty. A config.toml.rpmsave keeps its own.
if [ "$1" -eq 0 ]; then
    for dir in /etc/motd-rs /usr/share/licenses/motd-rs \
        /usr/share/doc/motd-rs/examples /usr/share/doc/motd-rs; do
        rmdir "$dir" 2>/dev/null || :
    done
fi
