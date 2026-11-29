//! Rendering: pure functions from collected facts to text or JSON.

mod json;
#[cfg(test)]
pub(crate) mod json_check;
mod sanitize;
mod text;
mod theme;
mod widgets;

pub use json::{SCHEMA_VERSION, render as json};
pub use sanitize::{OutputCharset, sanitize};
pub use text::{TextOptions, render as text};
pub use theme::{Glyphs, Icon, Palette};
pub use widgets::{BAR_WIDTH, bar, format_percent, format_size, truncate_middle};

/// Shown when a value could not be read.
pub const UNKNOWN: &str = "?";

/// Compact uptime: `42m`, `5h07m`, `19d 0h06m`.
#[must_use]
pub fn format_uptime(secs: u64) -> String {
    let minutes = secs / 60 % 60;
    let hours = secs / 3600 % 24;
    let days = secs / 86_400;
    if days > 0 {
        format!("{days}d {hours}h{minutes:02}m")
    } else if hours > 0 {
        format!("{hours}h{minutes:02}m")
    } else {
        format!("{minutes}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uptime_formats() {
        assert_eq!(format_uptime(0), "0m");
        assert_eq!(format_uptime(59), "0m");
        assert_eq!(format_uptime(42 * 60), "42m");
        assert_eq!(format_uptime(5 * 3600 + 7 * 60), "5h07m");
        assert_eq!(format_uptime(1_642_000), "19d 0h06m");
        assert_eq!(format_uptime(u64::MAX), "213503982334601d 7h00m");
    }
}
