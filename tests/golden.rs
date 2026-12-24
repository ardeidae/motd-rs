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

use std::collections::HashMap;
use std::fmt::Write as _;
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
    let charset = match icons {
        Icons::Nerd => Charset::Utf8,
        Icons::Ascii => Charset::Ascii,
    };
    render_with(case, width, icons, charset, color)
}

/// Renders a case with an explicit output charset.
fn render_with(case: &Case, width: u16, icons: Icons, charset: Charset, color: bool) -> String {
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
            charset: Some(charset),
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

/// How many fixed 32-cell grid columns (2 cells apart) fit at `width`: the
/// grid uses at least that many, more when the content is narrower.
fn fixed_columns(width: usize) -> usize {
    ((width + 2) / 34).max(1)
}

/// The number of blocks side by side for `blocks` blocks when `columns` may
/// be: rows of blocks are kept even (4 blocks: 4, 2 + 2 or 1 per row).
fn even_columns(blocks: usize, columns: usize) -> usize {
    blocks.div_ceil(blocks.div_ceil(columns.clamp(1, blocks.max(1))))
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

    // Lines that hold column titles: one per row of blocks.
    let rows: Vec<usize> = lines
        .iter()
        .map(|line| titles_in(line))
        .filter(|&count| count > 0)
        .collect();
    let total: usize = rows.iter().sum();
    if let Some(&first) = rows.first() {
        assert!(
            first >= even_columns(total, fixed_columns(width)),
            "{context}: the grid does not use the columns it may\n{text}"
        );
        assert_eq!(
            first,
            even_columns(total, first),
            "{context}: uneven rows of blocks\n{text}"
        );
        assert!(
            rows.iter().all(|&count| count <= first),
            "{context}: a row of blocks wider than the first\n{text}"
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
    // the grid rows below the titles stay byte for byte the same. Both are
    // rendered in UTF-8: the ASCII charset also transliterates system strings
    // (`é` -> `e`), which is not an icon change.
    for case in cases() {
        for width in GOLDEN_WIDTHS {
            let ascii = render_with(&case, width, Icons::Ascii, Charset::Utf8, false);
            let nerd = render_with(&case, width, Icons::Nerd, Charset::Utf8, false);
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

/// The README screenshots: machines rendered in colour, turned into SVG
/// terminals. A captured one, with Nerd Font icons and in plain ASCII, and
/// `showcase`, made by hand to have every alert and state at once. They are
/// golden files like the others, so a change to the output also shows up
/// (and is reviewed) in the pictures, and they can never fall behind:
/// `UPDATE_GOLDEN=1` rewrites them with the rest.
#[test]
fn readme_screenshots() {
    let glyphs = glyph_outlines();
    let update = std::env::var_os("UPDATE_GOLDEN").is_some_and(|value| !value.is_empty());
    for (machine, icons, name) in [
        ("rpi4-ubuntu", Icons::Nerd, "screenshot.svg"),
        ("rpi4-ubuntu", Icons::Ascii, "screenshot-ascii.svg"),
        ("showcase", Icons::Nerd, "screenshot-showcase.svg"),
    ] {
        let case = Case {
            machine: machine.to_owned(),
            // Watched services and ports: the default config shows neither.
            config: manifest_dir()
                .join("tests/fixtures")
                .join(machine)
                .join("golden.toml"),
            suffix: "-watch",
        };
        let svg = terminal_svg(&render(&case, SCREENSHOT_WIDTH, icons, true), &glyphs);
        let path = manifest_dir().join(".github").join(name);
        if update {
            std::fs::write(&path, svg).unwrap();
        } else {
            assert!(
                std::fs::read_to_string(&path).ok().as_deref() == Some(svg.as_str()),
                "{} differs: rerun with UPDATE_GOLDEN=1 cargo test --test golden, \
                 then review the diff",
                path.display()
            );
        }
    }
}

/// Wide enough for three columns without truncating the labels.
const SCREENSHOT_WIDTH: u16 = 120;
const FONT_SIZE: f64 = 14.0;
/// Advance of one cell: 0.6 em is the width of most monospace fonts.
const CELL: f64 = FONT_SIZE * 0.6;
const LINE: f64 = FONT_SIZE * 1.45;
const PAD: f64 = 16.0;
/// Largest height of an icon: about the capitals, as in a terminal.
const ICON_SIZE: f64 = FONT_SIZE * 0.8;
/// Largest width of an icon, in cells: it may spill a little into the space
/// after it, as Nerd Font glyphs do, but must leave a visible gap.
const ICON_CELLS: f64 = 1.35;
const BACKGROUND: &str = "#1d1f21";
const FOREGROUND: &str = "#d0d0d0";
const GLYPHS_FILE: &str = "tests/screenshot-glyphs.txt";

/// One style of the SGR codes the theme emits. Any other code fails the
/// test: a new style must get its colour here first.
#[derive(Clone, Copy, Default, PartialEq)]
struct Style {
    colour: Option<&'static str>,
    dim: bool,
}

impl Style {
    fn apply(&mut self, code: &str) {
        match code {
            "0" => *self = Self::default(),
            "2" => self.dim = true,
            "31" => self.colour = Some("#f15b5b"),
            "32" => self.colour = Some("#5fd87a"),
            "33" => self.colour = Some("#f0c94a"),
            "90" => self.colour = Some("#8a8a8a"),
            _ => panic!("SGR code {code:?} has no screenshot colour"),
        }
    }

    /// The SVG attributes of the style.
    fn attributes(self) -> String {
        let fill = self
            .colour
            .map(|colour| format!(" fill=\"{colour}\""))
            .unwrap_or_default();
        let dim = if self.dim { " opacity=\"0.55\"" } else { "" };
        fill + dim
    }
}

/// A Nerd Font icon as a vector outline: the viewer of the README may have
/// no Nerd Font, so the icons cannot be drawn as text.
struct Glyph {
    /// Bounding box `x0 y0 x1 y1`, on a 1000-unit em, y down.
    bounds: [f64; 4],
    path: String,
}

fn glyph_outlines() -> HashMap<char, Glyph> {
    std::fs::read_to_string(manifest_dir().join(GLYPHS_FILE))
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.splitn(6, ' ');
            let code = u32::from_str_radix(fields.next().unwrap(), 16).unwrap();
            let mut bounds = [0.0; 4];
            for bound in &mut bounds {
                *bound = fields.next().unwrap().parse().unwrap();
            }
            let path = fields.next().unwrap().to_owned();
            (char::from_u32(code).unwrap(), Glyph { bounds, path })
        })
        .collect()
}

/// Coloured terminal text → SVG. Each word is placed at its own column, so
/// the grid stays aligned even when the viewer's monospace font is not
/// exactly 0.6 em wide; spaces are not drawn at all. Icons (Private Use
/// Area) are drawn from their outline, at the start of their two cells (the
/// glyph and the space that always follows it).
fn terminal_svg(text: &str, glyphs: &HashMap<char, Glyph>) -> String {
    let mut words: Vec<(usize, usize, Style, String)> = Vec::new();
    let mut icons: Vec<(usize, usize, Style, char)> = Vec::new();
    let mut style = Style::default();
    let mut columns = 0;
    for (row, line) in text.lines().enumerate() {
        let mut column = 0;
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                assert_eq!(chars.next(), Some('['), "not an SGR escape");
                let code: String = chars.by_ref().take_while(|&c| c != 'm').collect();
                code.split(';').for_each(|part| style.apply(part));
                continue;
            }
            if ('\u{e000}'..='\u{f8ff}').contains(&c) {
                icons.push((row, column, style, c));
            } else if c != ' ' {
                // Continue the previous word if it ends just here in the same
                // style, otherwise start a new one.
                match words.last_mut() {
                    Some((r, start, s, word))
                        if *r == row && *s == style && *start + word_len(word) == column =>
                    {
                        word.push(c);
                    }
                    _ => words.push((row, column, style, c.to_string())),
                }
            }
            column += 1;
        }
        columns = columns.max(column);
    }
    let rows = text.lines().count();
    let width = 2.0 * PAD + to_f64(columns) * CELL;
    let height = 2.0 * PAD + to_f64(rows) * LINE;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" \
         viewBox=\"0 0 {width:.0} {height:.0}\">\n\
         <rect width=\"100%\" height=\"100%\" rx=\"8\" fill=\"{BACKGROUND}\"/>\n\
         <g font-family=\"ui-monospace, SFMono-Regular, 'DejaVu Sans Mono', Menlo, Consolas, monospace\" \
         font-size=\"{FONT_SIZE}\" fill=\"{FOREGROUND}\">\n"
    );
    for (row, column, style, word) in words {
        let x = PAD + to_f64(column) * CELL;
        writeln!(
            svg,
            "<text x=\"{x:.1}\" y=\"{:.1}\"{}>{}</text>",
            baseline(row),
            style.attributes(),
            xml_escape(&word)
        )
        .unwrap();
    }
    for (row, column, style, icon) in icons {
        let Some(glyph) = glyphs.get(&icon) else {
            panic!(
                "no outline for U+{:04X} in {GLYPHS_FILE}: add it (see the file header)",
                u32::from(icon)
            );
        };
        let [x0, y0, x1, y1] = glyph.bounds;
        let scale = (ICON_SIZE / (y1 - y0)).min(ICON_CELLS * CELL / (x1 - x0));
        // Centred on the icon's own width from the start of its cell, and on
        // the middle of the lowercase letters.
        let cx = PAD + (to_f64(column) + ICON_CELLS / 2.0) * CELL;
        let cy = baseline(row) - FONT_SIZE * 0.3;
        let tx = cx - scale * (x0 + x1) / 2.0;
        let ty = cy - scale * (y0 + y1) / 2.0;
        writeln!(
            svg,
            "<path transform=\"translate({tx:.2} {ty:.2}) scale({scale:.5})\"{} d=\"{}\"/>",
            style.attributes(),
            glyph.path
        )
        .unwrap();
    }
    svg.push_str("</g>\n</svg>\n");
    svg
}

fn baseline(row: usize) -> f64 {
    PAD + (to_f64(row) + 0.75) * LINE
}

fn to_f64(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap())
}

fn word_len(word: &str) -> usize {
    word.chars().count()
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
