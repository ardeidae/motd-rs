# Changelog

Notable changes of motd-rs, for the people who use it. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The README says
[what a version number promises](README.md#versions).

## [Unreleased]

First complete version, to be released as 1.0.0.

### Added

- **Report**: one compact view of the machine, in columns that adapt to the
  width of the terminal:
  - host, operating system, kernel, uptime and date;
  - network interface and addresses, logged-in users, process count, load
    averages, CPU temperature and pressure stall information (PSI);
  - disks, memory and swap;
  - the systemd units, processes and ports you ask it to watch.
- **Alerts**, shown only when there is something to say: reboot required,
  degraded software RAID, failed systemd units, clock not synchronised, inodes
  running out, rejected config file.
- **Never holds up a login**: every section is collected on its own, and one
  that fails or passes the deadline (250 ms by default) shows `?`.
- **Configuration** in TOML: thresholds, disks to leave out, what to watch, and
  which parts to show. `--print-default-config` lists every key and
  `--check-config` checks a file. A broken file never blocks a login.
- **Output for every terminal**: ASCII by default, Nerd Font icons as an option,
  colours only where they are supported, plain ASCII under a locale that is not
  UTF-8. Control characters and text-direction controls in system names are
  replaced, so a crafted name cannot tamper with the terminal.
- **JSON** with `--format json`, for scripts and monitoring.
- **File output** with `--output`, written atomically.
- **Three ways to show it at login**: an `update-motd.d` script, a `profile.d`
  script, and a systemd service with its timer.
- **Packages**: `.deb` (amd64, arm64, armhf), `.rpm` (x86_64, aarch64) and
  tarballs, all with the same static binary, which needs no library.
- Manual page, and completions for Bash, Zsh and Fish.

### Supported systems

- Debian, Ubuntu, Raspberry Pi OS, Fedora, RHEL and its rebuilds from version 8.
- x86_64, aarch64 and 32-bit ARM (every Raspberry Pi).

## [0.1.0] - 2026-11-24

Published on crates.io to reserve the name. It only prints the host line.

[Unreleased]: https://github.com/ardeidae/motd-rs/commits/main
[0.1.0]: https://crates.io/crates/motd-rs/0.1.0
