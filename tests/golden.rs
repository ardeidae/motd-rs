//! Golden files and layout invariants on the captured machines.
//!
//! Every fixture in `tests/fixtures/` is rendered at widths 60, 100 and 140,
//! with and without colour, in ASCII and in nerd mode, and compared with
//! `tests/golden/<machine>-<width>-<icons>[-color].txt`, with the built-in
//! defaults. The default config watches no service and no port, so a fixture
//! may also hold a `golden.toml` (next to its `fake.toml`): the machine is
//! then rendered a second time with it, into `…[-color]-watch.txt`. After a
//! deliberate change, rewrite them with
//! `UPDATE_GOLDEN=1 cargo test --test golden` and review the diff.
//!
//! The runs go through the library rather than the binary: thousands of
//! renders for the invariants, and every display setting is pinned in
//! `Options`, so neither the developer's locale, terminal nor config file
//! can leak in.

use std::path::{Path, PathBuf};
use std::time::Duration;

use motd_rs::cli::{DisplayOverrides, Options};
use motd_rs::config::{Charset, ColorMode, Icons, Width};
use motd_rs::sysroot::Sysroot;

const GOLDEN_WIDTHS: [u16; 3] = [60, 100, 140];
const TITLES: [&str; 4] = ["DISKS", "MEMORY", "SERVICES", "PORTS"];

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// A captured machine with one config.
#[derive(Clone)]
struct Case {
    machine: String,
    config: PathBuf,
    /// Appended to the golden file names: empty for the defaults.
    suffix: &'static str,
}

impl Case {
    fn label(&self) -> String {
        format!("{}{}", self.machine, self.suffix)
    }
}

/// Every captured machine (the directories of `tests/fixtures/` with a
/// `fake.toml`) with the built-in defaults, plus the ones with a
/// `golden.toml` once more with it. Sorted so failures come in a stable
/// order.
fn cases() -> Vec<Case> {
    let fixtures = manifest_dir().join("tests/fixtures");
    let mut machines: Vec<String> = std::fs::read_dir(&fixtures)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("fake.toml").is_file())
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    machines.sort();
    assert!(!machines.is_empty(), "no fixture found");
    let mut cases = Vec::new();
    for machine in machines {
        let watch = fixtures.join(&machine).join("golden.toml");
        cases.push(Case {
            machine: machine.clone(),
            // An empty file: the built-in defaults, whatever is installed on
            // the developer's machine.
            config: PathBuf::from("/dev/null"),
            suffix: "",
        });
        if watch.is_file() {
            // A broken config does not fail a run (defaults + alert line):
            // check it here, or the mistake would end up in the golden files.
            let loaded = motd_rs::config::load(&[motd_rs::config::Candidate {
                path: watch.clone(),
                required: true,
            }]);
            assert!(loaded.error.is_none(), "{:?}", loaded.error);
            cases.push(Case {
                machine,
                config: watch,
                suffix: "-watch",
            });
        }
    }
    cases
}

/// Renders a case as text. Nerd mode needs a UTF-8 output; ASCII mode is
/// rendered with the ASCII charset, so its whole output must be 7-bit.
fn render(case: &Case, width: u16, icons: Icons, color: bool) -> String {
    let options = Options {
        sysroot: Sysroot::new(manifest_dir().join("tests/fixtures").join(&case.machine)),
        config: Some(case.config.clone()),
        display: DisplayOverrides {
            width: Some(Width::Fixed(width)),
            icons: Some(icons),
            color: Some(if color {
                ColorMode::Always
            } else {
                ColorMode::Never
            }),
            charset: Some(match icons {
                Icons::Nerd => Charset::Utf8,
                Icons::Ascii => Charset::Ascii,
            }),
        },
        // The fakes answer at once, but the test threads share the CPU: a
        // collector must never time out here.
        deadline: Duration::from_secs(10),
        ..Options::default()
    };
    motd_rs::run(&options).unwrap()
}

/// The text without its SGR escapes (`ESC [ … m`).
fn strip(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            chars.by_ref().find(|&c| c == 'm');
        } else {
            out.push(c);
        }
    }
    out
}

fn icons_name(icons: Icons) -> &'static str {
    match icons {
        Icons::Ascii => "ascii",
        Icons::Nerd => "nerd",
    }
}

#[test]
fn golden_files() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some_and(|value| !value.is_empty());
    let dir = manifest_dir().join("tests/golden");
    if update {
        std::fs::create_dir_all(&dir).unwrap();
    }
    let mut expected_files = Vec::new();
    let mut mismatches = Vec::new();
    for case in cases() {
        for width in GOLDEN_WIDTHS {
            for icons in [Icons::Ascii, Icons::Nerd] {
                for color in [false, true] {
                    let name = format!(
                        "{}-{width}-{}{}{}.txt",
                        case.machine,
                        icons_name(icons),
                        if color { "-color" } else { "" },
                        case.suffix
                    );
                    let path = dir.join(&name);
                    let actual = render(&case, width, icons, color);
                    expected_files.push(name.clone());
                    if update {
                        std::fs::write(&path, &actual).unwrap();
                    } else if std::fs::read_to_string(&path).ok().as_deref() != Some(&actual) {
                        mismatches.push(name);
                    }
                }
            }
        }
    }
    // A golden file whose machine, config or mode is gone would otherwise stay
    // around unchecked.
    let mut stale: Vec<String> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_owned())
                .filter(|name| !expected_files.contains(name))
                .collect()
        })
        .unwrap_or_default();
    stale.sort();
    if update {
        for name in &stale {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        return;
    }
    assert!(
        mismatches.is_empty() && stale.is_empty(),
        "golden files differ: {mismatches:?}, stale: {stale:?}\n\
         rerun with UPDATE_GOLDEN=1 cargo test --test golden, then review the diff"
    );
}

/// How many grid columns fit side by side at `width`.
fn columns_allowed(width: usize) -> usize {
    match width {
        100.. => 3,
        66.. => 2,
        _ => 1,
    }
}

/// The column titles a plain line holds (a title is a cell of its own,
/// maybe after a nerd icon).
fn titles_in(line: &str) -> usize {
    line.split("  ")
        .map(|cell| cell.trim().rsplit(' ').next().unwrap_or(""))
        .filter(|word| TITLES.contains(word))
        .count()
}

fn check_layout(label: &str, width: usize, icons: Icons, text: &str) {
    let context = format!("{label} at {width} columns, {}", icons_name(icons));
    assert!(text.ends_with('\n'), "{context}: no final newline");
    let lines: Vec<&str> = text.lines().collect();
    for line in &lines {
        assert!(
            line.chars().count() <= width,
            "{context}: line too wide:\n{line}"
        );
        assert!(!line.is_empty(), "{context}: blank line\n{text}");
        assert!(!line.ends_with(' '), "{context}: trailing space:\n{line}|");
    }
    if icons == Icons::Ascii {
        assert!(text.is_ascii(), "{context}: not 7-bit:\n{text}");
    }

    let per_line: Vec<usize> = lines.iter().map(|line| titles_in(line)).collect();
    let total: usize = per_line.iter().sum();
    let allowed = columns_allowed(width);
    assert!(
        per_line.iter().all(|&count| count <= allowed),
        "{context}: more than {allowed} columns side by side\n{text}"
    );
    if let Some(&first) = per_line.iter().find(|&&count| count > 0) {
        assert_eq!(
            first,
            total.min(allowed),
            "{context}: the grid does not use the columns it may\n{text}"
        );
    }
}

fn check_every_width(case: &Case) {
    let label = case.label();
    for width in 20..=300 {
        for icons in [Icons::Ascii, Icons::Nerd] {
            let plain = render(case, width, icons, false);
            check_layout(&label, usize::from(width), icons, &plain);
            // Colour only adds escapes: same text, same layout.
            let coloured = render(case, width, icons, true);
            assert_eq!(
                strip(&coloured),
                plain,
                "{label} at {width} columns, {}: colour changes the text",
                icons_name(icons)
            );
        }
    }
}

#[test]
fn layout_invariants_at_every_width() {
    // About a thousand runs per case: one thread each.
    std::thread::scope(|scope| {
        for case in cases() {
            scope.spawn(move || check_every_width(&case));
        }
    });
}

#[test]
fn nerd_mode_keeps_the_ascii_grid() {
    // Only the icons differ: the column titles and header labels change,
    // the grid rows below the titles stay byte for byte the same.
    for case in cases() {
        for width in GOLDEN_WIDTHS {
            let ascii = render(&case, width, Icons::Ascii, false);
            let nerd = render(&case, width, Icons::Nerd, false);
            let grid = |text: &str| -> Vec<String> {
                text.lines()
                    .skip_while(|line| titles_in(line) == 0)
                    .filter(|line| titles_in(line) == 0)
                    .map(str::to_owned)
                    .collect()
            };
            assert_eq!(
                grid(&ascii),
                grid(&nerd),
                "{} at {width} columns: nerd mode moves the grid",
                case.label()
            );
        }
    }
}
