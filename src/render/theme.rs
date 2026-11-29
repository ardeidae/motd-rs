//! Icons and colours: the only place that knows glyphs and ANSI escapes.
//!
//! Icons go in three places: before each column title (`DISKS`), in place
//! of the header labels (`net`, `users`, `load`, ...) and in place of the
//! `!!` alert marker. In `ascii` mode the header labels are words and the
//! titles have no icon; `nerd` mode only swaps these prefixes, so bars,
//! columns and numbers never move.

use std::ffi::OsString;

use crate::config::{ColorMode, Icons};
use crate::model::Status;

use super::OutputCharset;

/// A place that shows an icon in `nerd` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// Header: default route and addresses.
    Net,
    /// Header: logged-in users.
    Users,
    /// Header: process count.
    Procs,
    /// Header: load average.
    Load,
    /// Header: temperature.
    Temp,
    /// Header: pressure stall information.
    Pressure,
    /// Before each item of the alert line.
    Alert,
    /// Column title `DISKS`.
    Disks,
    /// Column title `MEMORY`.
    Memory,
    /// Column title `SERVICES`.
    Services,
    /// Column title `PORTS`.
    Ports,
}

impl Icon {
    /// Every icon (tests of the glyph table).
    pub const ALL: [Self; 11] = [
        Self::Net,
        Self::Users,
        Self::Procs,
        Self::Load,
        Self::Temp,
        Self::Pressure,
        Self::Alert,
        Self::Disks,
        Self::Memory,
        Self::Services,
        Self::Ports,
    ];

    /// 7-bit prefix: a word and a space, `!! `, or nothing for titles.
    const fn ascii(self) -> &'static str {
        match self {
            Self::Net => "net ",
            Self::Users => "users ",
            Self::Procs => "procs ",
            Self::Load => "load ",
            Self::Temp => "temp ",
            Self::Pressure => "psi ",
            Self::Alert => "!! ",
            Self::Disks | Self::Memory | Self::Services | Self::Ports => "",
        }
    }

    /// Nerd Font prefix: one glyph and a space. Only Font Awesome glyphs
    /// (`nf-fa`, U+F000–U+F2E0): they sit in the BMP Private Use Area, kept
    /// at the same code points by every Nerd Fonts release, and the space
    /// takes the overflow of fonts that draw them wider than one cell.
    const fn nerd(self) -> &'static str {
        match self {
            Self::Net => "\u{f0e8} ",      // nf-fa-sitemap
            Self::Users => "\u{f0c0} ",    // nf-fa-users
            Self::Procs => "\u{f0ae} ",    // nf-fa-tasks
            Self::Load => "\u{f0e4} ",     // nf-fa-tachometer
            Self::Temp => "\u{f2c9} ",     // nf-fa-thermometer_half
            Self::Pressure => "\u{f252} ", // nf-fa-hourglass_half
            Self::Alert => "\u{f071} ",    // nf-fa-warning
            Self::Disks => "\u{f0a0} ",    // nf-fa-hdd_o
            Self::Memory => "\u{f2db} ",   // nf-fa-microchip
            Self::Services => "\u{f085} ", // nf-fa-cogs
            Self::Ports => "\u{f1e6} ",    // nf-fa-plug
        }
    }
}

/// The icon set in use, once the charset is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyphs {
    nerd: bool,
}

impl Glyphs {
    /// `nerd` falls back to `ascii` when the output charset is ASCII: the
    /// glyphs are not 7-bit, and a terminal without UTF-8 would print them
    /// as garbage.
    #[must_use]
    pub const fn new(icons: Icons, charset: OutputCharset) -> Self {
        Self {
            nerd: matches!((icons, charset), (Icons::Nerd, OutputCharset::Utf8)),
        }
    }

    /// Whether Nerd Font glyphs are printed.
    #[must_use]
    pub const fn is_nerd(self) -> bool {
        self.nerd
    }

    /// The text written before a header value, an alert or a column title:
    /// empty, or ending with one space. Its width is its `chars().count()`
    /// in both modes (a glyph and its space count as 2 cells).
    #[must_use]
    pub const fn prefix(self, icon: Icon) -> &'static str {
        if self.nerd { icon.nerd() } else { icon.ascii() }
    }
}

/// Colours by status, or none at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    enabled: bool,
}

/// Turns every attribute off.
const RESET: &str = "\x1b[0m";

impl Palette {
    /// `enabled` is the resolved `color` setting.
    #[must_use]
    pub const fn new(enabled: bool) -> Self {
        Self { enabled }
    }

    /// Resolves the `color` setting. `auto` follows, in this order:
    /// `NO_COLOR` set and not empty → off (<https://no-color.org>);
    /// `CLICOLOR_FORCE` set, not empty and not `0` → on, even into a pipe or
    /// a file (<https://bixense.com/clicolors>); `TERM=dumb` → off (the
    /// terminal shows escapes as text); else on only when `to_terminal`.
    /// `always` and `never` ignore the environment: an explicit choice wins.
    ///
    /// `var` reads an environment variable (a parameter so tests do not
    /// touch the process environment).
    #[must_use]
    pub fn resolve(
        mode: ColorMode,
        var: impl Fn(&str) -> Option<OsString>,
        to_terminal: bool,
    ) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.is_empty());
        let enabled = match mode {
            ColorMode::Always => true,
            ColorMode::Never => false,
            ColorMode::Auto if set("NO_COLOR").is_some() => false,
            ColorMode::Auto if set("CLICOLOR_FORCE").is_some_and(|value| value != "0") => true,
            ColorMode::Auto if set("TERM").is_some_and(|value| value == "dumb") => false,
            ColorMode::Auto => to_terminal,
        };
        Self::new(enabled)
    }

    /// Whether escapes are written.
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        self.enabled
    }

    /// `text` in the colour of `status`: green, yellow, red, or grey for
    /// unknown. Only the 8 basic colours (plus bright black), so the
    /// terminal's own theme picks the shades and they stay readable on
    /// light and dark backgrounds.
    #[must_use]
    pub fn status(self, status: Status, text: &str) -> String {
        let code = match status {
            Status::Ok => "32",
            Status::Warn => "33",
            Status::Crit => "31",
            Status::Unknown => "90",
        };
        self.paint(code, text)
    }

    /// `text` dimmed (the empty part of a bar).
    #[must_use]
    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }

    /// Nothing is wrapped around an empty `text`: no escapes for nothing.
    fn paint(self, code: &str, text: &str) -> String {
        if self.enabled && !text.is_empty() {
            format!("\x1b[{code}m{text}{RESET}")
        } else {
            text.to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASCII: Glyphs = Glyphs::new(Icons::Ascii, OutputCharset::Utf8);
    const NERD: Glyphs = Glyphs::new(Icons::Nerd, OutputCharset::Utf8);

    #[test]
    fn nerd_table_follows_the_glyph_rules() {
        let mut seen = Vec::new();
        for icon in Icon::ALL {
            let chars: Vec<char> = NERD.prefix(icon).chars().collect();
            let [glyph, ' '] = chars[..] else {
                panic!("{icon:?}: not one glyph and a space: {chars:?}");
            };
            // BMP Private Use Area only: no Plane 15 (`nf-md`), no emoji,
            // nothing East Asian Wide.
            assert!(('\u{e000}'..='\u{f8ff}').contains(&glyph), "{icon:?}");
            assert!(!seen.contains(&glyph), "{icon:?}: glyph used twice");
            seen.push(glyph);
            assert_eq!(NERD.prefix(icon).chars().count(), 2, "{icon:?}");
        }
    }

    #[test]
    fn ascii_table_is_7_bit() {
        for icon in Icon::ALL {
            let prefix = ASCII.prefix(icon);
            assert!(prefix.is_ascii(), "{icon:?}");
            assert!(
                prefix.is_empty() || (prefix.ends_with(' ') && !prefix.ends_with("  ")),
                "{icon:?}: {prefix:?}"
            );
        }
        assert_eq!(ASCII.prefix(Icon::Alert), "!! ");
        assert_eq!(ASCII.prefix(Icon::Net), "net ");
        assert_eq!(ASCII.prefix(Icon::Disks), "");
    }

    #[test]
    fn nerd_falls_back_to_ascii_without_utf8() {
        assert!(NERD.is_nerd());
        assert!(!ASCII.is_nerd());
        let fallback = Glyphs::new(Icons::Nerd, OutputCharset::Ascii);
        assert_eq!(fallback, Glyphs::new(Icons::Ascii, OutputCharset::Ascii));
        for icon in Icon::ALL {
            assert_eq!(fallback.prefix(icon), ASCII.prefix(icon));
        }
    }

    /// A fake environment from `NAME=value` pairs.
    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|&(name, value)| (name.to_owned(), value.into()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }
    }

    fn auto(pairs: &[(&str, &str)], to_terminal: bool) -> bool {
        Palette::resolve(ColorMode::Auto, env(pairs), to_terminal).is_enabled()
    }

    #[test]
    fn auto_follows_the_terminal() {
        assert!(auto(&[], true));
        assert!(!auto(&[], false));
        assert!(auto(&[("TERM", "xterm-256color")], true));
    }

    #[test]
    fn no_color_wins_over_terminal_and_force() {
        assert!(!auto(&[("NO_COLOR", "1")], true));
        assert!(!auto(&[("NO_COLOR", "1"), ("CLICOLOR_FORCE", "1")], true));
        // Empty means unset.
        assert!(auto(&[("NO_COLOR", "")], true));
    }

    #[test]
    fn clicolor_force_colours_a_pipe() {
        assert!(auto(&[("CLICOLOR_FORCE", "1")], false));
        assert!(auto(&[("CLICOLOR_FORCE", "1"), ("TERM", "dumb")], false));
        assert!(!auto(&[("CLICOLOR_FORCE", "0")], false));
        assert!(!auto(&[("CLICOLOR_FORCE", "")], false));
    }

    #[test]
    fn dumb_terminal_gets_no_colour() {
        assert!(!auto(&[("TERM", "dumb")], true));
    }

    #[test]
    fn explicit_mode_ignores_the_environment() {
        let all = [("NO_COLOR", "1"), ("CLICOLOR_FORCE", "1"), ("TERM", "dumb")];
        assert!(Palette::resolve(ColorMode::Always, env(&all), false).is_enabled());
        assert!(!Palette::resolve(ColorMode::Never, env(&all), true).is_enabled());
    }

    #[test]
    fn palette_off_writes_no_escape() {
        let off = Palette::new(false);
        assert!(!off.is_enabled());
        for status in [Status::Ok, Status::Warn, Status::Crit, Status::Unknown] {
            assert_eq!(off.status(status, "67%"), "67%");
        }
        assert_eq!(off.dim("----"), "----");
    }

    #[test]
    fn palette_on_wraps_and_resets() {
        let on = Palette::new(true);
        assert!(on.is_enabled());
        assert_eq!(on.status(Status::Ok, "ok"), "\x1b[32mok\x1b[0m");
        assert_eq!(on.status(Status::Warn, "81%"), "\x1b[33m81%\x1b[0m");
        assert_eq!(on.status(Status::Crit, "down"), "\x1b[31mdown\x1b[0m");
        assert_eq!(on.status(Status::Unknown, "?"), "\x1b[90m?\x1b[0m");
        assert_eq!(on.dim("---"), "\x1b[2m---\x1b[0m");
        assert_eq!(on.status(Status::Crit, ""), "", "no escapes for nothing");
    }
}
