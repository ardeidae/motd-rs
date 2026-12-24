# motd-rs

[![CI](https://github.com/ardeidae/motd-rs/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ardeidae/motd-rs/actions/workflows/ci.yml?query=branch%3Amain)
[![coverage](https://raw.githubusercontent.com/ardeidae/motd-rs/badges/coverage.svg)](https://github.com/ardeidae/motd-rs/actions/workflows/ci.yml?query=branch%3Amain)
[![binary size](https://raw.githubusercontent.com/ardeidae/motd-rs/badges/binary-size.svg)](https://github.com/ardeidae/motd-rs/actions/workflows/ci.yml?query=branch%3Amain)

A fast, compact, read-only system status dashboard for the Linux message of
the day.

![motd-rs output: host line, network, load, then disks, memory, watched services and ports side by side, problems in red](.github/screenshot.svg)

<sub>A captured Raspberry Pi 4 (anonymised), rendered by the test suite at 120 columns with `--icons nerd`.</sub>

![motd-rs output in ASCII mode: the icons are replaced by words](.github/screenshot-ascii.svg)

<sub>The same machine with the default ASCII icons, for terminals without a Nerd Font.</sub>

<details>
<summary><b>Full example</b>: a machine with every kind of problem</summary>

![motd-rs output on a machine in trouble: high load and pressure in yellow and red, five alerts, nearly full disks, a full swap, failed and missing services, closed ports](.github/screenshot-showcase.svg)

<sub>An invented machine, to show the alerts and states side by side: [what each line means](#what-it-shows).
The only alert missing is the one about a rejected config file.</sub>

</details>

> **Status: early development.** The output format and the configuration
> keys can still change until 1.0.0. See the [changelog](CHANGELOG.md) and
> [what a version number promises](#versions).

## What it shows

| Line | Content |
|---|---|
| Host | hostname, OS, kernel, architecture, uptime, local date |
| Activity | default-route interface and its addresses, logged-in users and sessions, process count, load average (1, 5, 15 min) per online CPU, CPU temperature (`temp`, in °C: Intel package sensor, AMD/Intel CPU driver, or the CPU zone of an ARM board; hidden without a CPU sensor, as in most virtual machines), pressure stall information (`psi`: share of the last 10 s that tasks spent waiting for CPU, memory and I/O; kernel 4.20 or later, hidden when the kernel does not provide it, as on RHEL 8 by default) |
| Alerts | shown only when something has no row of its own below, each after a `!!` marker (a warning sign with Nerd Font icons): a rejected config file; `reboot required` (yellow) when a package asked for it (`/run/reboot-required`, Debian and Ubuntu) or a newer kernel of the running flavour is installed (any distribution; not checked inside a container, which runs the host's kernel), red with `(running kernel removed)` when the running kernel's modules are gone; a degraded software RAID array (`md1 raid1 degraded 1/2`: working devices out of the array's, from `/proc/mdstat`); the systemd units in the `failed` state that you do not watch (`4 failed units: backup, …`); `clock not synchronised` when no NTP daemon (chrony, ntpd, systemd-timesyncd) has corrected the system clock, read from the kernel like `timedatectl` does: red when the clock is not synchronised (never since boot, or no correction for about 9 hours), yellow with the estimated time (`for about 3h`) when corrections stopped more than about 2 hours ago (`clock` in `[thresholds]`; inside a container, the host's clock); an inode table over its critical threshold, and the critical rows of a column left out of `columns`. Each alert but the config one can be turned off in `alerts` (`[display]`). A problem shown in a column (a full disk, a stopped service, a closed port) is not repeated here: its row is red |
| Disks | one row per real filesystem: usage bar, percentage, size |
| Memory | RAM (from `MemAvailable`, so the cache does not count as used), swap (`none` when there is none), cache, buffers |
| Services | the systemd units and processes you ask it to watch |
| Ports | the TCP and UDP ports you ask it to watch: listening or closed |

Colour carries the status: **green** fine, **yellow** warning, **red**
critical, **grey** `?` unknown. Every section is collected on its own: one
that fails or is too slow shows `?`, and the rest is printed as usual.
Empty sections and lines are hidden. The columns sit side by side when the
terminal is wide enough for them, else in rows of two, else one under the
other. Every watched service and port is shown. The disks, found on their
own, stop at `max_rows` rows with a `+N more` row, and the disks kept are
the ones in trouble first.

## Goals

- **Fast**: a few milliseconds, no subprocesses. It reads `/proc`, `/sys` and systemd over D-Bus.
- **Light**: a single static binary under 2 MiB, with very few dependencies.
- **Compact**: about ten lines, no boxes, colour only where it matters.
- **Clean in every terminal**: ASCII by default, Nerd Font icons as an option, ASCII-only output under a non-UTF-8 locale.
- **Never blocks a login**: a strict time limit, and every section can fail on its own without affecting the others.
- **Read-only**: it changes nothing on the machine, and only asks systemd questions.
- **Wide support**: Debian, Ubuntu, Raspberry Pi OS, RHEL and its rebuilds (8+), Fedora; x86_64, aarch64 and 32-bit ARM.

## Install

> **Before 1.0.0 is released**, the releases page is empty and `cargo install motd-rs` gives
> 0.1.0, which only prints the host line. Until then, sign in to GitHub and take the `packages`
> artifact of the latest [CI run](https://github.com/ardeidae/motd-rs/actions/workflows/ci.yml?query=branch%3Amain)
> (bottom of its summary page), or install the development version with cargo.

Download the file for your machine from the [releases page](https://github.com/ardeidae/motd-rs/releases).
All of them hold the same static binary, which needs no library.

| System | `uname -m` | File |
|---|---|---|
| Debian, Ubuntu, Raspberry Pi OS | `x86_64` | `motd-rs_*_amd64.deb` |
| | `aarch64` | `motd-rs_*_arm64.deb` |
| | `armv6l`, `armv7l` | `motd-rs_*_armhf.deb` |
| Fedora, RHEL and its rebuilds | `x86_64` | `motd-rs-*.x86_64.rpm` |
| | `aarch64` | `motd-rs-*.aarch64.rpm` |
| Any other distribution | all of the above | `motd-rs-*.tar.gz` |

A Raspberry Pi can run a 64-bit kernel with a 32-bit system: there, `dpkg --print-architecture`
gives the right name (`arm64` or `armhf`).

```sh
sha256sum --check --ignore-missing SHA256SUMS    # optional, with SHA256SUMS from the same page

sudo apt install ./motd-rs_*_amd64.deb           # Debian, Ubuntu, Raspberry Pi OS
sudo dnf install ./motd-rs-*.x86_64.rpm          # Fedora, RHEL and its rebuilds
```

The packages are not signed: recent Fedora releases refuse them with `rpm -i`, but accept them with
`dnf install`. They also install the manual page, the shell completions and
`/etc/motd-rs/config.toml`; an upgrade keeps your changes to that file. To upgrade, install the
newer file the same way.

From the tarball, copy the binary, then the other files you want from its `packaging/` directory
as described below:

```sh
tar -xzf motd-rs-*.tar.gz
sudo install -m 755 motd-rs-*/motd-rs /usr/bin/motd-rs
```

With cargo (the binary only, in `~/.cargo/bin`):

```sh
cargo install motd-rs                                       # latest release
cargo install --git https://github.com/ardeidae/motd-rs     # current development version
```

You can also [build the packages](#build-the-packages) yourself.

### Show it at login

The `.deb` turns on the first way below, and the `.rpm` installs the third one turned off:
start it with `systemctl enable --now motd-rs.timer`. Without a package, copy the files from
[`packaging/`](packaging) by hand. Pick **one** of these three ways: with two of them the
report is shown twice at each login.

| Way | Files | Runs | Suits |
|---|---|---|---|
| Live, by `pam_motd` | [`update-motd.d/50-motd-rs`](packaging/update-motd.d/50-motd-rs) | at each login, as root | Debian, Ubuntu, Raspberry Pi OS |
| Live, by the shell | [`profile.d/motd-rs.sh`](packaging/profile.d/motd-rs.sh) | at each interactive login shell, as the user | any distribution |
| Cached file | [`systemd/motd-rs.service`](packaging/systemd/motd-rs.service) + [`systemd/motd-rs.timer`](packaging/systemd/motd-rs.timer) | every 5 minutes, as root | systems whose `pam_motd` reads `/run/motd.d`: Fedora, RHEL 8 and later and its rebuilds, Arch |

- **Live, by `pam_motd`**: copy the script to `/etc/update-motd.d/50-motd-rs` and make it
  executable. `pam_motd` runs it at each login, with colours and UTF-8 (also, without showing
  anything, for each `scp`, `sftp` and `ssh host command`: a few milliseconds on a PC, 20 to
  30 ms on a Raspberry Pi 4). To hide the stock
  messages, `chmod -x` the other scripts there rather than deleting them.
- **Live, by the shell**: copy the script to `/etc/profile.d/motd-rs.sh`. It runs in your
  terminal when an interactive login shell starts, once per session (not again in tmux panes
  or `bash -l`), and stays quiet when `~/.hushlogin` exists. It runs as you, so a
  `~/.config/motd-rs/config.toml` of your own applies.
- **Cached file**: the timer starts the service, which writes the report to
  `/run/motd.d/50-motd-rs.motd` soon after boot, then every 5 minutes; `pam_motd` prints that file
  at login. Copy both files to `/etc/systemd/system/` (the service runs `/usr/bin/motd-rs`:
  edit `ExecStart` if the binary is elsewhere), then enable the timer only:
  `systemctl enable --now motd-rs.timer`. Logins cost nothing, but the report can be up to
  5 minutes old: its time is when it was written. To stop it,
  `systemctl disable --now motd-rs.timer`, then remove the file (or wait for the next boot).
  It shows at ssh logins; at console logins, on Arch and RHEL 9 and later, but not on RHEL 8.

Whichever way you choose, [`packaging/config.toml`](packaging/config.toml) can be copied to
`/etc/motd-rs/config.toml` to change the defaults: it lists every one, commented (the same as
`motd-rs --print-default-config`).

The manual page is [`packaging/motd-rs.1`](packaging/motd-rs.1): copy it to
`/usr/local/share/man/man1/` for `man motd-rs`.

Tab completion of the options and their values is in
[`packaging/completions/`](packaging/completions):

| Shell | Copy | To |
|---|---|---|
| Bash (with the `bash-completion` package) | [`motd-rs.bash`](packaging/completions/motd-rs.bash) | `/usr/local/share/bash-completion/completions/motd-rs` |
| Zsh | [`_motd-rs`](packaging/completions/_motd-rs) | `/usr/local/share/zsh/site-functions/_motd-rs` |
| Fish | [`motd-rs.fish`](packaging/completions/motd-rs.fish) | `/etc/fish/completions/motd-rs.fish` |

## Usage

<!-- begin: motd-rs --help -->
```text
motd-rs - compact system status for the Linux message of the day

Usage: motd-rs [OPTIONS]

Options:
      --config <FILE>           Read this config file instead of searching for one
      --width <auto|N>          Output width in columns (N >= 20); auto = terminal, 100 otherwise
      --icons <ascii|nerd>      Icon set (nerd needs a Nerd Font)
      --color <auto|always|never>
                                When to use colours; auto = terminal (not --output), honours
                                NO_COLOR, CLICOLOR_FORCE and TERM=dumb
      --charset <auto|utf8|ascii>
                                Output character set; auto reads LC_ALL, LC_CTYPE, LANG
      --format <text|json>      Output format; json = the whole report for scripts (raw bytes
                                and seconds; width, icons, colour and charset do not apply)
      --output <FILE>           Write the report to FILE atomically instead of stdout
      --deadline <MS>           Give up on slow sections after MS milliseconds (1-10000, default 250)
      --check-config            Check the config file, print the error if any, exit 1 on error
      --print-default-config    Print the default config file, with comments
  -h, --help                    Print this help
  -V, --version                 Print the version

Config search (first found wins): --config, $MOTD_RS_CONFIG,
$XDG_CONFIG_HOME/motd-rs/config.toml (not for root), /etc/motd-rs/config.toml.
--width, --icons, --color and --charset win over the config file.

This is an early development version: the output format can still change.
```
<!-- end: motd-rs --help -->

### JSON for scripts

`--format json` prints the whole report: raw bytes and seconds rather than
formatted sizes, a status per item and per section, and a `schema_version`
key.

```sh
motd-rs --format json | jq '.sections.memory.items[] | select(.label == "ram") | .percent'
```

## Configuration

Every key is optional. Print the defaults with `motd-rs --print-default-config`,
save them to one of the paths in `--help`, keep what you change, and check
the result with `motd-rs --check-config`. A broken config never blocks a
login: the defaults are used and the error is shown in the alert line.

<details>
<summary>Default configuration</summary>

<!-- begin: motd-rs --print-default-config -->
```toml
# motd-rs configuration. Every key is optional: a missing key keeps the
# default shown here. Search order: --config <file>, $MOTD_RS_CONFIG,
# $XDG_CONFIG_HOME/motd-rs/config.toml (not for root), /etc/motd-rs/config.toml.

[display]
width    = "auto"    # "auto" (terminal width, 100 when not a terminal) or a number >= 20
icons    = "ascii"   # "ascii" | "nerd" (Nerd Font glyphs, same layout)
color    = "auto"    # "auto" (terminal only; NO_COLOR, CLICOLOR_FORCE, TERM=dumb honoured) | "always" | "never"
charset  = "auto"    # "auto" (from LC_ALL / LC_CTYPE / LANG) | "utf8" | "ascii"
header   = ["host", "net", "users", "load", "temp", "pressure", "alerts"]
columns  = ["disks", "memory", "services", "ports"]
alerts   = ["reboot", "raid", "failed_units", "clock", "inodes"]   # a rejected config file is always shown

# [warn, crit]. A value at or above warn is shown as a warning, at or above
# crit as critical. 0 is valid (always at least a warning).
[thresholds]
disk        = [80, 90]      # % of space used
inodes      = [80, 90]      # % of inodes used
memory      = [80, 90]      # % used: (MemTotal - MemAvailable) / MemTotal
swap        = [80, 90]      # % used. Idle pages are swapped out even with RAM to
                            # spare, so a low share is normal: see pressure
load        = [1.0, 2.0]    # load average per online CPU
pressure    = [10, 25]      # PSI "some avg10", %
temperature = [70, 85]      # degrees Celsius
clock       = [4, 16]       # seconds of maximum clock error, at most 16. Without NTP
                            # corrections the kernel adds 1 s every 2000 s (4 = ~2 h);
                            # 16 = not synchronised (also right after boot)

[disks]
exclude         = ["/boot", "/boot/efi", "/snap/*"]   # mount points; globs: ? and * (* also matches /)
include_network = false                               # NFS, CIFS, ... (statvfs can hang)
max_rows        = 8                                   # rows shown; the rest is summarised as "+N more"

[services]
watch = []             # systemd units ("sshd", ".service" implied) or "process:<name>"

[ports]
watch = []             # "22/tcp", "22/tcp6", "53/udp", "53/udp6". Any local address counts;
                       # "22/tcp" is also met by a dual-stack socket on "::" (it accepts IPv4),
                       # unless net.ipv6.bindv6only = 1
```
<!-- end: motd-rs --print-default-config -->

</details>

### What a watched service or port proves

On a machine shared with users you do not trust, two of these checks can be
fooled into showing green while the real service is down:

- `process:<name>` only compares names, and any user can run a program called
  `nginx`. Watch the systemd unit (`nginx`) instead when there is one: its
  state comes from systemd.
- A port only has to be open, whoever opened it, even on `127.0.0.1` alone.
  Any user can open a port from 1024 up (the limit is the sysctl
  `net.ipv4.ip_unprivileged_port_start`); those below need privileges. For a
  service on a high port such as `8080/tcp`, watch its unit too.

## Requirements

- Linux, kernel 4.18 or later (RHEL 8). Newer kernel interfaces are optional:
  their section is hidden when they are missing (pressure stall information
  needs 4.20 and is turned off at boot on RHEL 8).
- systemd (239 or later) for the services section; without it, as in most
  containers, the rest still works and processes can be watched by name.

## FAQ

The configuration examples go in `/etc/motd-rs/config.toml`. Merge them into the sections already
there, since a section can appear only once, then run `motd-rs --check-config`.

### Is something running in the background?

Not with the `.deb`: `pam_motd` starts `motd-rs` at each login, and it exits once the report is
printed. The systemd timer is an alternative, which prepares the report every 5 minutes. Both
packages install it turned off. See [the three ways](#show-it-at-login).

### Ubuntu still shows its own messages. How do I hide them?

They come from other scripts in `/etc/update-motd.d`. Turn off the ones that repeat what
`motd-rs` shows, and keep the others, such as the available updates (names can vary, list them with
`ls -l /etc/update-motd.d`):

```sh
cd /etc/update-motd.d
sudo chmod -x 00-header 50-landscape-sysinfo 98-reboot-required    # chmod +x to undo
```

### The report is shown twice

Two of [the three ways](#show-it-at-login) are active: for example the package's script and a copy
of `motd-rs.sh` in `/etc/profile.d`, or the timer. Keep only one.

### How do I turn it off, or remove it?

On Debian and Ubuntu:

```sh
sudo chmod -x /etc/update-motd.d/50-motd-rs    # no longer shown at login, still installed
sudo apt purge motd-rs                         # removed, configuration included
```

`apt remove` keeps the files in `/etc`. On Fedora and RHEL, use
`systemctl disable --now motd-rs.timer` and `dnf remove motd-rs`.

### How do I hide some disks, such as Kubernetes volumes?

Add their mount points to `exclude`. Your list replaces the default one, so repeat the entries you
want to keep. `*` also matches `/`:

```toml
[disks]
exclude = ["/boot", "/boot/efi", "/snap/*", "/var/lib/kubelet/*"]
```

A disk that is hidden no longer raises an alert when it is full.

### Why do I see fewer disks than at login?

At login the report runs as root. An ordinary user cannot look into some mount points, and they
are left out.

### How do I watch my services and ports?

Nothing is watched by default. For a web server:

```toml
[services]
watch = ["nginx", "postgresql", "process:my-worker"]

[ports]
watch = ["22/tcp", "443/tcp"]
```

### Can I make it shorter?

Choose the parts to show, and their order:

```toml
[display]
header  = ["host", "load", "alerts"]
columns = ["disks", "memory"]
```

### I see empty boxes or odd symbols instead of icons

`icons = "nerd"` needs a [Nerd Font](https://www.nerdfonts.com/) in the terminal you connect
**from**, not on the server. Without one, keep the default:

```toml
[display]
icons = "ascii"
```

### What does `?` mean?

The value could not be read, or not in time. When a whole section failed, the JSON says why:

```sh
motd-rs --format json | jq '.sections | map_values(.error | select(. != null))'
```

### Can I use it in a monitoring script?

Yes, with the JSON. `motd-rs` itself exits with 0 even when something is critical, so test the status:

```sh
motd-rs --format json | jq -e '.status != "crit"' > /dev/null || echo "problem on $(hostname)"
```

## Versions

From 1.0.0 on, versions follow [Semantic Versioning](https://semver.org/). Within a major
version, these stay compatible:

- the command-line options and the exit codes;
- the configuration keys and their meaning: a file that works keeps working;
- the JSON output: new keys can appear, so ignore those you do not know. Removing or renaming
  a key, or changing its meaning, raises `schema_version` and needs a new major version.

The text output is made for people and is **not** covered: its layout, wording and colours can
improve in any version. In a script, use `--format json`. New sections and alerts, and changes to
the default configuration values, can come in a minor version and are listed in the
[changelog](CHANGELOG.md).

## Development

```sh
cargo test                                   # unit, end-to-end and golden-file tests
UPDATE_GOLDEN=1 cargo test                   # rewrite the expected outputs, then review the git diff
cargo fmt --all
cargo clippy --all-targets -- -D warnings
```

The tests run against machines captured into `tests/fixtures/` (an
anonymised copy of `/proc`, `/sys` and `/etc`, plus the answers of the
syscalls and of systemd), so the output is checked at many widths, in colour
and in ASCII, without depending on the machine running them. The screenshot
above and the command outputs in this README are produced by the same tests:
they fail when either is out of date.

### Build the packages

```sh
scripts/package.sh tools                                 # once: cargo-deb and cargo-generate-rpm
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
scripts/smoke-test.sh x86_64-unknown-linux-musl          # run it in every supported distribution (docker, jq)
scripts/bench.sh                                         # time it, fails above 20 ms (hyperfine, jq)
scripts/package.sh x86_64-unknown-linux-musl             # .deb, .rpm and .tar.gz in target/dist/
scripts/test-packages.sh                                 # install and remove them in containers (docker)
```

Pushing a tag that matches the version in `Cargo.toml` (`v1.0.0`) runs the whole CI, then
creates a draft release with the packages and their `SHA256SUMS`, to publish by hand.

## License

MIT, see [LICENSE](LICENSE).
