//! End-to-end tests: run the real binary against fixture roots.

use std::process::{Command, Output};

#[cfg(test)]
#[path = "../src/render/json_check.rs"]
mod json_check;

use json_check::Json;

const BIN: &str = env!("CARGO_BIN_EXE_motd-rs");

fn run(args: &[&str]) -> Output {
    run_env(args, &[])
}

/// Runs with a clean environment plus `vars`.
fn run_env(args: &[&str], vars: &[(&str, &str)]) -> Output {
    Command::new(BIN)
        .args(args)
        .env_remove("MOTD_RS_CONFIG")
        // The output charset follows the locale: the C locale (ASCII) here,
        // whatever the developer's terminal uses.
        .env_remove("LC_ALL")
        .env_remove("LC_CTYPE")
        .env_remove("LANG")
        // Same for colour: `auto` must not pick up the developer's settings.
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("TERM")
        .envs(vars.iter().copied())
        .output()
        .expect("binary runs")
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("motd-rs-cli-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// `minimal` has no mount table and no meminfo: both columns are unknown.
const MINIMAL: &str = "\
raspberrypi  Debian GNU/Linux 13 (trixie)  6.12.20-v8+ aarch64  up 19d 0h06m
net ?  procs 0  load ?
DISKS         MEMORY
? unreadable  ? unreadable
";

#[test]
fn renders_minimal_fixture() {
    let out = run(&["--sysroot", &fixture("minimal")]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), MINIMAL);
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn missing_root_still_succeeds() {
    let out = run(&["--sysroot", "/nonexistent-motd-rs-root"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "?\nnet ?  procs ?  load ?\nDISKS         MEMORY\n? unreadable  ? unreadable\n"
    );
}

#[test]
fn invalid_fake_toml_exits_1() {
    let dir = std::env::temp_dir().join(format!("motd-rs-bad-fake-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fake.toml"), "bogus = 1\n").unwrap();
    let out = run(&["--sysroot", dir.to_str().unwrap()]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("invalid fake.toml")
    );
}

#[test]
fn version_and_help() {
    let out = run(&["--version"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("motd-rs {}\n", env!("CARGO_PKG_VERSION"))
    );
    let out = run(&["--help"]);
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .starts_with("motd-rs - ")
    );
}

#[test]
fn bad_argument_exits_1_with_message() {
    let out = run(&["--bogus"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("unknown argument '--bogus'")
    );
}

#[test]
fn real_machine_does_not_crash() {
    let out = run(&[]);
    assert!(out.status.success());
    assert_ne!(String::from_utf8_lossy(&out.stdout), "");
}

#[test]
fn print_default_config() {
    let out = run(&["--print-default-config"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("# motd-rs configuration."));
    assert!(text.contains("[thresholds]"));
}

#[test]
fn check_config_without_a_file() {
    // Fixture roots have no /etc/motd-rs and fake root (euid 0) skips the
    // user's own file.
    let out = run(&["--check-config", "--sysroot", &fixture("minimal")]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "no config file found, using the built-in defaults\n"
    );
}

#[test]
fn check_config_good_and_bad_files() {
    let dir = scratch("check");
    let good = dir.join("good.toml");
    let bad = dir.join("bad.toml");
    std::fs::write(&good, "[disks]\nmax_rows = 4\n").unwrap();
    std::fs::write(&bad, "[thresholds]\ndisk = [95, 90]\n").unwrap();

    let out = run(&["--check-config", "--config", good.to_str().unwrap()]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("{}: OK\n", good.display())
    );

    let out = run(&["--check-config", "--config", bad.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("thresholds.disk: warn (95) is above crit (90)"),
        "{err}"
    );

    // The environment variable is used when --config is absent.
    let out = Command::new(BIN)
        .args(["--check-config", "--sysroot", &fixture("minimal")])
        .env("MOTD_RS_CONFIG", &bad)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_broken_config_does_not_stop_the_run() {
    let dir = scratch("broken");
    let bad = dir.join("bad.toml");
    std::fs::write(&bad, "this is not toml").unwrap();
    let out = run(&[
        "--sysroot",
        &fixture("minimal"),
        "--config",
        bad.to_str().unwrap(),
    ]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("raspberrypi "), "{text}");
    assert!(
        text.contains("\n!! config error (motd-rs --check-config)\n"),
        "{text}"
    );
}

#[test]
fn output_writes_the_file_not_stdout() {
    let dir = scratch("output");
    let target = dir.join("50-motd-rs");
    let out = run(&[
        "--sysroot",
        &fixture("minimal"),
        "--output",
        target.to_str().unwrap(),
    ]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), MINIMAL);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn output_error_exits_2_with_message() {
    let dir = scratch("output-missing");
    let target = dir.join("no-such-dir/motd");
    let out = run(&[
        "--sysroot",
        &fixture("minimal"),
        "--output",
        target.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.starts_with(&format!("motd-rs: {}: ", target.display())),
        "{err}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn invalid_option_value_exits_1() {
    let out = run(&["--deadline", "0"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("invalid value '0' for --deadline")
    );
}

#[test]
fn renders_captured_machines() {
    let out = run(&["--sysroot", &fixture("rpi4-ubuntu")]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "\
rpi4-ubuntu  Ubuntu 24.04.4 LTS  6.8.0-1057-raspi aarch64  up 158d 17h47m       Wed 25 Nov 14:01 CET
net eth0 192.0.2.1  users 1 (2 sessions)  procs 98  load 1.56 2.67 3.05 /4  temp 33C
psi cpu 15% mem 0% io 1%
!! reboot required
DISKS                                  MEMORY
/              [##--------]  23% 211G  ram  [#####-----]  55% 4.2G/7.6G
/boot/firmware [####------]  38% 504M  swap none
                                       cache 3.1G  buffers 244M
"
    );
    let out = run(&["--sysroot", &fixture("container")]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "\
container  Debian GNU/Linux 11 (bullseye)  6.8.0-149-generic x86_64  up 18h24m  Wed 25 Nov 12:35 UTC
net eth0 192.0.2.5  procs 1  load 5.60 4.84 4.08 /20  temp 59C  psi cpu 1% mem 0% io 76%
DISKS                     MEMORY
/ [########--]  81%  20G  ram  [#####-----]  54%   12G/23G
                          swap [##--------]  18%  6.9G/40G
                          cache 9.3G  buffers 1.8G
"
    );
}

/// Runs `fixture` with `config` and returns the rows of the grid column
/// titled `title`, without the title.
fn column_rows(fixture_name: &str, config_text: &str, title: &str) -> Vec<String> {
    let dir = scratch(&format!("column-{fixture_name}-{title}"));
    let config = dir.join("config.toml");
    std::fs::write(&config, config_text).unwrap();
    let out = run(&[
        "--sysroot",
        &fixture(fixture_name),
        "--config",
        config.to_str().unwrap(),
    ]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    let text = String::from_utf8(out.stdout).unwrap();
    let mut lines = text.lines();
    let Some(start) = lines.by_ref().find_map(|line| {
        line.split("  ")
            .any(|cell| cell.trim() == title)
            .then(|| line.find(title))
            .flatten()
    }) else {
        return Vec::new();
    };
    lines
        .map(|line| line.get(start..).unwrap_or("").trim().to_owned())
        .take_while(|cell| !cell.is_empty())
        .collect()
}

#[test]
fn watched_ports_column() {
    let config = "[ports]\nwatch = [\"22/tcp\", \"6443/tcp\", \"80/tcp\", \"53/udp\"]\n";
    assert_eq!(
        column_rows("rpi4-ubuntu", config, "PORTS"),
        [
            "22/tcp   listening",
            "6443/tcp listening",
            "80/tcp      closed",
            "53/udp   listening"
        ]
    );
}

#[test]
fn watched_services_column() {
    // `minimal` has a fake systemd that knows ssh.service, and no process.
    assert_eq!(
        column_rows(
            "minimal",
            "[services]\nwatch = [\"ssh\", \"nope.timer\", \"process:sshd\"]\n",
            "SERVICES"
        ),
        [
            "ssh          running",
            "nope.timer not-found",
            "sshd        inactive"
        ]
    );
    // Unit states captured on `rpi4-ubuntu`: apport is masked, auditd has no
    // unit file, nginx was trimmed from the capture.
    assert_eq!(
        column_rows(
            "rpi4-ubuntu",
            "[services]\nwatch = [\"ssh\", \"k3s\", \"ufw\", \"apt-daily\", \"apport\", \"auditd\", \"process:sshd\", \"process:nginx\"]\n",
            "SERVICES"
        ),
        [
            "ssh         running",
            "k3s         running",
            "ufw          exited",
            "apt-daily  inactive",
            "apport     inactive",
            "auditd    not-found",
            "sshd        running",
            "nginx      inactive"
        ]
    );
    // No systemd in the container: units are unknown, processes are still
    // found in /proc.
    assert_eq!(
        column_rows(
            "container",
            "[services]\nwatch = [\"ssh\", \"process:sleep\"]\n",
            "SERVICES"
        ),
        ["ssh         ?", "sleep running"]
    );
    // Nothing watched (the default): no column.
    assert_eq!(column_rows("minimal", "", "SERVICES"), Vec::<String>::new());
}

#[test]
fn alert_line_holds_problems_without_a_column() {
    let watch = "[services]\nwatch = [\"ssh\", \"process:nginx\"]\n[ports]\nwatch = [\"80/tcp\"]\n";
    let render = |extra: &str| {
        let dir = scratch("alerts");
        let config = dir.join("config.toml");
        std::fs::write(&config, format!("{extra}{watch}")).unwrap();
        let out = run(&[
            "--sysroot",
            &fixture("rpi4-ubuntu"),
            "--config",
            config.to_str().unwrap(),
        ]);
        std::fs::remove_dir_all(&dir).unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    // Shown in their columns: not repeated above them. The reboot alert
    // (a newer kernel is installed) has no column.
    let text = render("");
    assert_eq!(text.matches("!!").count(), 1, "{text}");
    assert!(text.contains("\n!! reboot required\n"), "{text}");
    assert!(text.contains("nginx inactive"), "{text}");
    // Their columns left out: the alert line is where they show.
    let text = render("[display]\ncolumns = [\"disks\", \"memory\"]\n");
    assert_eq!(
        text.lines().nth(3),
        Some("!! reboot required   !! nginx inactive   !! 80/tcp closed"),
        "{text}"
    );
}

#[test]
fn width_option_sets_the_layout() {
    let out = run(&["--sysroot", &fixture("container"), "--width", "40"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.lines().all(|l| l.chars().count() <= 40), "{text}");
    assert!(
        text.contains("\nDISKS\n/ [########--]  81%  20G\nMEMORY\n"),
        "{text}"
    );
}

#[test]
fn auto_colour_follows_terminal_and_environment() {
    // A root with only `fake.toml`: stdout is a (fake) terminal.
    let dir = scratch("colour");
    std::fs::write(dir.join("fake.toml"), "[sys]\nstdout_is_terminal = true\n").unwrap();
    let root = dir.to_str().unwrap();
    let escapes = |out: &Output| {
        assert!(out.status.success());
        out.stdout.contains(&0x1b)
    };
    assert!(escapes(&run(&["--sysroot", root])));
    assert!(!escapes(&run_env(
        &["--sysroot", root],
        &[("NO_COLOR", "1")]
    )));
    assert!(!escapes(&run_env(
        &["--sysroot", root],
        &[("TERM", "dumb")]
    )));
    assert!(escapes(&run_env(
        &["--sysroot", root, "--color", "always"],
        &[("NO_COLOR", "1")]
    )));
    assert!(!escapes(&run(&["--sysroot", root, "--color", "never"])));

    // Not a terminal: a pipe gets colour only when forced.
    let pipe = fixture("minimal");
    assert!(!escapes(&run(&["--sysroot", &pipe])));
    assert!(escapes(&run_env(
        &["--sysroot", &pipe],
        &[("CLICOLOR_FORCE", "1")]
    )));

    // A file written with `--output` is not the terminal running the command.
    let target = dir.join("50-motd-rs");
    let out = run(&["--sysroot", root, "--output", target.to_str().unwrap()]);
    assert!(out.status.success());
    assert!(!std::fs::read(&target).unwrap().contains(&0x1b));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Runs with `--format json` plus `args` and parses the document.
fn run_json(args: &[&str]) -> Json {
    let out = run(&[&["--format", "json"], args].concat());
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.ends_with("}\n") && text.matches('\n').count() == 1,
        "{text}"
    );
    json_check::parse(&text).unwrap()
}

/// The document without its timings, which change from run to run.
fn without_timings(doc: &Json) -> Vec<(&str, &Json)> {
    let Json::Object(members) = doc else {
        panic!("not an object");
    };
    members
        .iter()
        .filter(|(key, _)| key != "meta")
        .map(|(key, value)| (key.as_str(), value))
        .chain([("config_error", doc.get("meta").get("config_error"))])
        .collect()
}

#[test]
fn json_clock_of_captured_machines() {
    // The clock as `timedatectl` sees it, and judged by the levels: rpi5
    // drifts for about 3 h (warn), rhel8 just booted and is not synchronised
    // yet (crit).
    for (name, max_error_us, synchronised, status) in [
        ("rpi4-ubuntu", 458_000, true, "ok"),
        ("rpi5", 6_000_000, true, "warn"),
        ("rhel8", 16_000_000, false, "crit"),
    ] {
        let doc = run_json(&["--sysroot", &fixture(name)]);
        let clock = doc.get("sections").get("clock");
        assert_eq!(clock.get("status").str(), status, "{name}");
        let sync = &clock.get("items").items()[0];
        assert_eq!(sync.get("max_error_us").u64(), max_error_us, "{name}");
        assert_eq!(sync.get("synchronised").bool(), synchronised, "{name}");
    }
    // No adjtimex answer: unknown, with the reason.
    let doc = run_json(&["--sysroot", &fixture("minimal")]);
    let clock = doc.get("sections").get("clock");
    assert_eq!(clock.get("status").str(), "unknown");
    assert_eq!(clock.get("error").str(), "unreadable");
}

#[test]
fn json_output_of_captured_machines() {
    for (name, status) in [
        ("minimal", "unknown"),
        // The container sees its host's PSI: 75.92 % I/O pressure.
        ("container", "crit"),
        // 14.68 % CPU pressure.
        ("rpi4-ubuntu", "warn"),
        ("rpi5", "crit"),
    ] {
        let doc = run_json(&["--sysroot", &fixture(name)]);
        assert_eq!(doc.get("schema_version").u64(), 1, "{name}");
        assert_eq!(doc.get("status").str(), status, "{name}");
        assert_eq!(
            doc.get("sections").keys(),
            [
                "load",
                "pressure",
                "temperature",
                "memory",
                "disks",
                "raid",
                "net",
                "users",
                "ports",
                "services",
                "failed_units",
                "reboot",
                "clock"
            ],
            "{name}: every section, whatever the display columns"
        );
        let timings = doc.get("meta").get("timings").items();
        assert_eq!(timings.len(), 13, "{name}");
    }

    // md1 lost one of its two mirrors.
    let doc = run_json(&["--sysroot", &fixture("server")]);
    let raid = doc.get("sections").get("raid");
    assert_eq!(raid.get("status").str(), "crit");
    let arrays = raid.get("items").items();
    assert_eq!(arrays.len(), 2);
    assert_eq!(arrays[0].get("label").str(), "md1");
    assert_eq!(arrays[0].get("level").str(), "raid1");
    assert_eq!(arrays[0].get("disks").u64(), 2);
    assert_eq!(arrays[0].get("working").u64(), 1);
    assert_eq!(arrays[1].get("status").str(), "ok");
    // Four failed units, sorted, `.service` left out like a services row.
    let failed = doc.get("sections").get("failed_units");
    assert_eq!(failed.get("status").str(), "crit");
    let units = failed.get("items").items();
    let labels: Vec<&str> = units.iter().map(|u| u.get("label").str()).collect();
    assert_eq!(
        labels,
        [
            "app-worker@1",
            "app-worker@2",
            "mnt-archives.mount",
            "sauvegarde-nocturne"
        ]
    );
    assert_eq!(units[0].get("type").str(), "state");
    assert_eq!(units[0].get("state").str(), "failed");

    let doc = run_json(&["--sysroot", &fixture("rpi4-ubuntu")]);
    assert_eq!(doc.get("host").get("hostname").str(), "rpi4-ubuntu");
    assert_eq!(doc.get("host").get("uptime_secs").u64(), 13_715_221);
    let root = &doc.get("sections").get("disks").get("items").items()[0];
    assert_eq!(root.get("label").str(), "/");
    assert_eq!(root.get("type").str(), "usage");
    assert_eq!(root.get("used").u64(), 50_833_563_648, "raw bytes");
    assert_eq!(root.get("percent").u64(), 23, "the text output's number");
    let load = &doc.get("sections").get("load").get("items").items()[0];
    let averages: Vec<&str> = load.get("load").items().iter().map(Json::num).collect();
    assert_eq!(averages, ["1.56", "2.67", "3.05"]);
    let cpu = &doc.get("sections").get("pressure").get("items").items()[0];
    assert_eq!(cpu.get("label").str(), "cpu");
    assert_eq!(cpu.get("type").str(), "pressure");
    assert_eq!(cpu.get("avg10").num(), "14.68", "exact");
    assert_eq!(cpu.get("percent").u64(), 15, "the text output's number");
    assert_eq!(cpu.get("status").str(), "warn");
    let temp = &doc.get("sections").get("temperature").get("items").items()[0];
    assert_eq!(temp.get("label").str(), "cpu");
    assert_eq!(temp.get("type").str(), "temperature");
    assert_eq!(temp.get("millicelsius").num(), "33102", "exact");
    assert_eq!(temp.get("celsius").num(), "33", "the text output's number");
    assert_eq!(temp.get("status").str(), "ok");

    let minimal = run_json(&["--sysroot", &fixture("minimal")]);
    let memory = minimal.get("sections").get("memory");
    assert_eq!(memory.get("status").str(), "unknown");
    assert_eq!(memory.get("error").str(), "unreadable");
    assert_eq!(memory.get("items").items(), &[]);
    // No /proc/pressure: an empty section, not a failed one.
    let pressure = minimal.get("sections").get("pressure");
    assert_eq!(pressure.get("status").str(), "ok");
    assert_eq!(pressure.get("error"), &Json::Null);
    assert_eq!(pressure.get("items").items(), &[]);
    // No thermal class either: no item, no `temp` part.
    let temperature = minimal.get("sections").get("temperature");
    assert_eq!(temperature.get("status").str(), "ok");
    assert_eq!(temperature.get("items").items(), &[]);
}

#[test]
fn display_options_do_not_change_json() {
    let root = fixture("rpi4-ubuntu");
    let plain = run_json(&["--sysroot", &root]);
    let styled = run_json(&[
        "--sysroot",
        &root,
        "--width",
        "20",
        "--icons",
        "nerd",
        "--color",
        "always",
        "--charset",
        "ascii",
    ]);
    assert_eq!(without_timings(&plain), without_timings(&styled));
    let forced = run_env(
        &["--sysroot", &root, "--format", "json"],
        &[("CLICOLOR_FORCE", "1")],
    );
    assert!(!String::from_utf8(forced.stdout).unwrap().contains('\x1b'));
}

#[test]
fn json_carries_the_config_error() {
    let dir = scratch("json-broken");
    let bad = dir.join("bad.toml");
    std::fs::write(&bad, "this is not toml").unwrap();
    let doc = run_json(&[
        "--sysroot",
        &fixture("minimal"),
        "--config",
        bad.to_str().unwrap(),
    ]);
    let good = run_json(&["--sysroot", &fixture("minimal")]);
    std::fs::remove_dir_all(&dir).unwrap();
    let error = doc.get("meta").get("config_error").str();
    assert!(error.contains("bad.toml"), "{error}");
    assert_eq!(good.get("meta").get("config_error"), &Json::Null);
}

#[test]
fn json_to_an_output_file() {
    let dir = scratch("json-output");
    let target = dir.join("motd.json");
    let out = run(&[
        "--sysroot",
        &fixture("container"),
        "--format",
        "json",
        "--output",
        target.to_str().unwrap(),
    ]);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    let doc = json_check::parse(&std::fs::read_to_string(&target).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(doc.get("host").get("hostname").str(), "container");
}

#[test]
fn real_machine_json_is_valid() {
    let doc = run_json(&[]);
    assert_eq!(doc.get("schema_version").u64(), 1);
}
