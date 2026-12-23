//! `packaging/config.toml` is the file packages install as
//! `/etc/motd-rs/config.toml`. It must be exactly what
//! `motd-rs --print-default-config` prints (itself tested to parse to the
//! built-in defaults), so the installed file documents the real defaults.
//! `UPDATE_GOLDEN=1 cargo test --test packaging` rewrites it.
//!
//! The login scripts and the systemd service are run with a fake or real
//! binary, and the hand-written man page is compared with `--help` and the
//! default config.

use std::path::Path;
use std::process::Command;

#[test]
fn packaged_config_is_the_default_config() {
    let out = Command::new(env!("CARGO_BIN_EXE_motd-rs"))
        .arg("--print-default-config")
        .env_remove("MOTD_RS_CONFIG")
        .output()
        .unwrap();
    assert!(out.status.success(), "--print-default-config failed");
    let default = String::from_utf8(out.stdout).unwrap();

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/config.toml");
    if std::env::var_os("UPDATE_GOLDEN").is_some_and(|value| !value.is_empty()) {
        std::fs::write(&path, default).unwrap();
    } else {
        let packaged = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            packaged == default,
            "packaging/config.toml differs from --print-default-config: rerun with \
             UPDATE_GOLDEN=1 cargo test --test packaging, then review the diff"
        );
    }
}

/// A scratch directory holding a fake `motd-rs` that prints `ran` and the
/// environment variables the scripts set, and a home directory.
struct Scratch {
    dir: std::path::PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("motd-rs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let fake = dir.join("bin/motd-rs");
        std::fs::write(
            &fake,
            "#!/bin/sh\necho \"ran color=${CLICOLOR_FORCE-} lc=${LC_ALL-} \
             shown=${MOTD_RS_SHOWN-}\"\n",
        )
        .unwrap();
        set_executable(&fake);
        Self { dir }
    }

    /// Runs `sh <args>` with only PATH (the fake first) and HOME set.
    fn sh(&self, args: &[&str], path: &str) -> String {
        let out = Command::new("/bin/sh")
            .args(args)
            .env_clear()
            .env(
                "PATH",
                path.replace("FAKE", &self.dir.join("bin").to_string_lossy()),
            )
            .env("HOME", self.dir.join("home"))
            .output()
            .unwrap();
        assert!(out.status.success(), "sh {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn set_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn script(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("packaging")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[test]
fn profile_script_runs_once_in_interactive_shells_only() {
    let scratch = Scratch::new("profile");
    let profile = script("profile.d/motd-rs.sh");
    let path = "FAKE:/usr/bin:/bin";

    // An interactive shell sources it: one run, and the guard is exported.
    let twice = format!(". {profile}; . {profile}; sh -ic '. {profile}' </dev/null");
    let out = scratch.sh(&["-ic", &twice], path);
    assert_eq!(out, "ran color= lc= shown=1\n", "once per session");

    // Scripts and `sh -c` are not interactive: nothing.
    assert_eq!(scratch.sh(&["-c", &format!(". {profile}")], path), "");

    // ~/.hushlogin silences it.
    std::fs::write(scratch.dir.join("home/.hushlogin"), "").unwrap();
    assert_eq!(scratch.sh(&["-ic", &format!(". {profile}")], path), "");
}

#[test]
fn profile_script_is_silent_without_the_binary() {
    let scratch = Scratch::new("profile-missing");
    let profile = script("profile.d/motd-rs.sh");
    let out = scratch.sh(
        &["-ic", &format!(". {profile}; echo done")],
        "/usr/bin:/bin",
    );
    assert_eq!(out, "done\n");
}

#[test]
fn update_motd_script_asks_for_colour_and_utf8() {
    let scratch = Scratch::new("update-motd");
    let hook = script("update-motd.d/50-motd-rs");
    let out = scratch.sh(&[&hook], "FAKE:/usr/bin:/bin");
    assert_eq!(out, "ran color=1 lc=C.UTF-8 shown=\n");
    // Without the binary (package removed, file left behind): no output, success.
    assert_eq!(scratch.sh(&[&hook], "/usr/bin:/bin"), "");
}

#[test]
fn update_motd_script_is_executable() {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(script("update-motd.d/50-motd-rs"))
        .unwrap()
        .permissions()
        .mode();
    assert!(
        mode & 0o111 != 0,
        "run-parts skips files that are not executable"
    );
}

/// The value of the first `key=` line of a systemd unit file.
fn unit_value(unit: &str, key: &str) -> String {
    let prefix = format!("{key}=");
    unit.lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no {key}= line"))
        .to_owned()
}

#[test]
fn systemd_service_command_writes_a_coloured_report() {
    let scratch = Scratch::new("systemd");
    let unit = std::fs::read_to_string(script("systemd/motd-rs.service")).unwrap();
    let exec = unit_value(&unit, "ExecStart");
    let mut words = exec.split_whitespace();
    assert_eq!(words.next(), Some("/usr/bin/motd-rs"));
    // login(1) on RHEL 9 and later only shows the files named *.motd.
    let target = scratch.dir.join("50-motd-rs.motd");
    let args: Vec<String> = words
        .map(|word| match word {
            "/run/motd.d/50-motd-rs.motd" => target.to_string_lossy().into_owned(),
            other => other.to_owned(),
        })
        .collect();
    assert!(args.len() >= 2 && args.contains(&target.to_string_lossy().into_owned()));
    // The directory pam_motd reads, created by the unit when missing.
    assert_eq!(unit_value(&unit, "RuntimeDirectory"), "motd.d");

    let mut command = Command::new(env!("CARGO_BIN_EXE_motd-rs"));
    command
        .args(&args)
        .args([
            "--sysroot",
            "tests/fixtures/minimal",
            "--config",
            "/dev/null",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env_clear();
    for pair in unit_value(&unit, "Environment").split_whitespace() {
        let (key, value) = pair.split_once('=').unwrap();
        command.env(key, value);
    }
    let out = command.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty(), "the report goes to the file only");

    let report = std::fs::read_to_string(&target).unwrap();
    assert!(report.contains("\x1b["), "coloured, though not a terminal");
    assert!(report.lines().count() > 1);
}

/// The man page as plain text: comments dropped, and the few roff escapes
/// it uses replaced by what they print.
fn man_page() -> String {
    let page = std::fs::read_to_string(script("motd-rs.1")).unwrap();
    let mut text = String::new();
    for line in page.lines().filter(|line| !line.starts_with(".\\\"")) {
        text.push_str(line);
        text.push('\n');
    }
    for (escape, printed) in [
        ("\\fB", ""),
        ("\\fI", ""),
        ("\\fR", ""),
        ("\\fP", ""),
        ("\\-", "-"),
    ] {
        text = text.replace(escape, printed);
    }
    text
}

/// The lines of the section `title` (`.SH`), up to the next one.
fn man_section<'a>(page: &'a str, title: &str) -> Vec<&'a str> {
    let heading = format!(".SH {title}");
    let lines: Vec<&str> = page
        .lines()
        .skip_while(|line| *line != heading)
        .skip(1)
        .take_while(|line| !line.starts_with(".SH "))
        .collect();
    assert!(!lines.is_empty(), "no section {title}");
    lines
}

#[test]
fn man_page_lists_the_options_of_help() {
    // `--help`: "  -h, --help   …" or "      --config <FILE>   …".
    let mut expected: Vec<&str> = motd_rs::cli::HELP
        .lines()
        .filter(|line| line.starts_with("  ") && line.trim_start().starts_with('-'))
        .filter_map(|line| line.split_whitespace().find(|word| word.starts_with("--")))
        .collect();
    // The man page: the line after each `.TP`, ".BI --config …".
    let page = man_page();
    let options = man_section(&page, "OPTIONS");
    let mut listed: Vec<&str> = options
        .windows(2)
        .filter(|pair| pair[0] == ".TP")
        .map(|pair| {
            pair[1]
                .split_whitespace()
                .find(|word| word.starts_with("--"))
                .unwrap_or_else(|| panic!("no long option in {:?}", pair[1]))
        })
        .collect();
    assert!(expected.len() > 5, "--help not understood: {expected:?}");
    expected.sort_unstable();
    listed.sort_unstable();
    assert_eq!(listed, expected, "packaging/motd-rs.1 and --help differ");
}

#[test]
fn man_page_lists_the_config_keys_and_defaults() {
    // Both sides become "[table]" and "key = value" lines, in file order.
    let expected: Vec<String> = motd_rs::config::DEFAULT_CONFIG
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default())
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect();
    let page = man_page();
    let listed: Vec<String> = man_section(&page, "CONFIGURATION")
        .windows(2)
        .filter_map(|pair| match pair {
            [".TP" | ".TQ", entry] => Some((*entry).to_owned()),
            [_, entry] => entry.strip_prefix(".SS ").map(str::to_owned),
            _ => None,
        })
        .collect();
    assert_eq!(
        listed, expected,
        "packaging/motd-rs.1 and --print-default-config differ"
    );
}

#[test]
fn man_page_is_ascii_and_names_the_current_version() {
    let page = man_page();
    // Old man(1) versions guess the encoding of anything else.
    assert!(page.is_ascii());
    let version = concat!("\"motd-rs ", env!("CARGO_PKG_VERSION"), "\"");
    let title = page.lines().find(|line| line.starts_with(".TH ")).unwrap();
    assert!(title.contains(version), "{title:?} does not say {version}");
}
