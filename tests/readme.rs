//! The README shows real output of the binary, between markers naming the
//! command that produces it:
//!
//! ````text
//! <!-- begin: motd-rs --help -->
//! ```text
//! …
//! ```
//! <!-- end: motd-rs --help -->
//! ````
//!
//! Each block must be exactly what the command prints today, so the
//! documentation cannot fall behind the code. `UPDATE_GOLDEN=1 cargo test
//! --test readme` rewrites the blocks, like the golden files.

use std::path::Path;
use std::process::Command;

const BEGIN: &str = "<!-- begin: motd-rs";
const END: &str = "<!-- end: motd-rs";

/// The output of `motd-rs <args>`, with no config or locale from the
/// developer's environment.
fn output(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_motd-rs"))
        .args(args)
        .env_remove("MOTD_RS_CONFIG")
        .env_remove("LC_ALL")
        .env_remove("LC_CTYPE")
        .env_remove("LANG")
        .output()
        .unwrap();
    assert!(out.status.success(), "motd-rs {args:?} failed");
    String::from_utf8(out.stdout).unwrap()
}

/// The README with every block replaced by its command's output, and the
/// commands found.
fn refreshed(readme: &str) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut commands = Vec::new();
    let mut lines = readme.split_inclusive('\n');
    while let Some(line) = lines.next() {
        out.push_str(line);
        let Some(rest) = line.trim_end().strip_prefix(BEGIN) else {
            continue;
        };
        let args = rest.strip_suffix("-->").unwrap().trim().to_owned();
        let fence = lines.next().unwrap();
        assert!(fence.starts_with("```"), "no code block after {line:?}");
        out.push_str(fence);
        out.push_str(&output(&args.split_whitespace().collect::<Vec<_>>()));
        // Skip the old content up to the closing fence.
        let closing = lines
            .by_ref()
            .find(|line| line.trim_end() == "```")
            .unwrap_or_else(|| panic!("unclosed code block for {args:?}"));
        out.push_str(closing);
        let end = lines.next().unwrap_or_default();
        assert_eq!(
            end.trim_end(),
            format!("{END} {args} -->"),
            "the block for {args:?} must end with its end marker"
        );
        out.push_str(end);
        commands.push(args);
    }
    (out, commands)
}

#[test]
fn readme_shows_the_current_output() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    let readme = std::fs::read_to_string(&path).unwrap();
    let (fresh, commands) = refreshed(&readme);
    assert!(
        commands.iter().any(|args| args == "--help"),
        "the README must show --help: {commands:?}"
    );
    if std::env::var_os("UPDATE_GOLDEN").is_some_and(|value| !value.is_empty()) {
        std::fs::write(&path, fresh).unwrap();
    } else {
        assert!(
            fresh == readme,
            "README.md shows outdated output: rerun with \
             UPDATE_GOLDEN=1 cargo test --test readme, then review the diff"
        );
    }
}

/// The configuration examples are accepted by the program, so that none can
/// be copied from the README with a key that no longer exists.
#[test]
fn readme_config_examples_are_valid() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    let readme = std::fs::read_to_string(&path).unwrap();
    let examples: Vec<&str> = readme
        .split("\n```toml\n")
        .skip(1)
        .map(|rest| rest.split("\n```").next().unwrap())
        .collect();
    assert!(examples.len() > 1, "no example found");
    for (index, example) in examples.iter().enumerate() {
        let file =
            std::env::temp_dir().join(format!("motd-rs-readme-{}-{index}", std::process::id()));
        std::fs::write(&file, example).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_motd-rs"))
            .arg("--check-config")
            .arg("--config")
            .arg(&file)
            .output()
            .unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(
            out.status.success(),
            "{example}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
