//! `packaging/config.toml` is the file packages install as
//! `/etc/motd-rs/config.toml`. It must be exactly what
//! `motd-rs --print-default-config` prints (itself tested to parse to the
//! built-in defaults), so the installed file documents the real defaults.
//! `UPDATE_GOLDEN=1 cargo test --test packaging` rewrites it.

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
