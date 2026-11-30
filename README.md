# motd-rs

A fast, compact, read-only system status dashboard for the Linux message of
the day.

> **Status: early development.** It prints the host line (hostname, OS,
> kernel, architecture, uptime, date), the default-route interface with its
> IPv4 and IPv6 addresses, logged-in users, the process count and load,
> memory (RAM, swap, cache, buffers), disk usage (and inodes, in the alert
> line when nearly exhausted), watched ports and watched
> services (systemd units, or processes by name), laid out in up to three
> columns. `motd-rs --format json` prints the whole report as JSON for
> scripts (raw bytes and seconds, a `schema_version` key). The output format
> can still change.

## Goals

- **Fast**: a few milliseconds, no subprocesses. It reads `/proc`, `/sys` and systemd over D-Bus.
- **Light**: a single static binary with very few dependencies.
- **Compact**: about ten lines, no boxes, colour only where it matters.
- **Clean in every terminal**: ASCII by default, Nerd Font icons as an option.
- **Never blocks a login**: a strict time limit, and every section can fail on its own without affecting the others.
- **Wide support**: Debian, Ubuntu, Raspberry Pi OS, RHEL and its rebuilds (8+), Fedora.

## Install from source

```sh
cargo install motd-rs
motd-rs
```

## License

MIT, see [LICENSE](LICENSE).
