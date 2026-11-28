//! Fixed-width pieces of a row: bar, percentage, size, truncated label.
//!
//! Every function here returns text whose width in cells is known in
//! advance, so the layout can align columns without measuring escapes.

use crate::model::{Status, usage_percent};

use super::{Palette, UNKNOWN};

/// Cells between the brackets of a [`bar`].
pub const BAR_WIDTH: usize = 10;

/// Marks the cut in a [`truncate_middle`] label. 7-bit, so the same in
/// every charset (no `…`).
const CUT: char = '~';

/// `[######----]`: `BAR_WIDTH` cells, `#` for the used part (rounded to the
/// nearest cell) in the colour of `status`, `-` dimmed for the rest. Always
/// `BAR_WIDTH + 2` cells wide. Empty when `total` is 0 (nothing to fill),
/// full when `used` is over `total` (corrupt answer).
#[must_use]
pub fn bar(used: u64, total: u64, status: Status, palette: Palette) -> String {
    let filled = filled_cells(used, total);
    let empty = BAR_WIDTH - filled;
    format!(
        "[{}{}]",
        palette.status(status, &"#".repeat(filled)),
        palette.dim(&"-".repeat(empty))
    )
}

/// `used / total × BAR_WIDTH`, rounded to the nearest cell, at most
/// `BAR_WIDTH`.
fn filled_cells(used: u64, total: u64) -> usize {
    if total == 0 {
        return 0;
    }
    let (used, total) = (u128::from(used.min(total)), u128::from(total));
    // BAR_WIDTH fits in u128; the result is at most BAR_WIDTH.
    let width = BAR_WIDTH as u128;
    let cells = (used * width * 2 + total) / (total * 2);
    usize::try_from(cells).map_or(BAR_WIDTH, |c| c.min(BAR_WIDTH))
}

/// IEC size in at most 4 characters, no locale: `999B`, `1.0K`, `9.9M`,
/// `38G`, `222M`, `16E`. One decimal below 10 units, none from 10 up; a
/// value that would need 4 digits moves to the next unit (`1000M` → `1.0G`).
#[must_use]
pub fn format_size(bytes: u64) -> String {
    const UNITS: [char; 6] = ['K', 'M', 'G', 'T', 'P', 'E'];
    if bytes < 1000 {
        return format!("{bytes}B");
    }
    let bytes = u128::from(bytes);
    let mut divisor: u128 = 1;
    for unit in UNITS {
        divisor *= 1024;
        // Rounded to the nearest tenth, then to the nearest unit.
        let tenths = (bytes * 10 + divisor / 2) / divisor;
        if tenths < 100 {
            return format!("{}.{}{unit}", tenths / 10, tenths % 10);
        }
        let whole = (bytes + divisor / 2) / divisor;
        if whole < 1000 {
            return format!("{whole}{unit}");
        }
    }
    // Unreachable: u64::MAX is 16E.
    UNKNOWN.to_owned()
}

/// `used` as a whole percentage of `total` ([`usage_percent`]: rounded up,
/// like `df` and like the thresholds). `?` when `total` is 0.
#[must_use]
pub fn format_percent(used: u64, total: u64) -> String {
    usage_percent(used, total).map_or_else(|| UNKNOWN.to_owned(), |percent| format!("{percent}%"))
}

/// `text` cut to at most `width` characters by removing its middle, so both
/// ends stay readable: `/var/lib/docker/overlay2` → `/var/lib/~overlay2`.
/// The head keeps the extra character when the split is odd. `text` must
/// already be sanitised: one character is then one cell (except wide CJK
/// characters, an accepted limit).
#[must_use]
pub fn truncate_middle(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.to_owned();
    }
    let Some(kept) = width.checked_sub(1) else {
        return String::new();
    };
    let tail = kept / 2;
    let head = kept - tail;
    let mut out: String = text.chars().take(head).collect();
    out.push(CUT);
    out.extend(text.chars().skip(count - tail));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Palette = Palette::new(false);

    #[test]
    fn bar_rounds_to_the_nearest_cell() {
        let cases: [(u64, u64, &str); 9] = [
            (0, 100, "[----------]"),
            (4, 100, "[----------]"),
            (5, 100, "[#---------]"),
            (67, 100, "[#######---]"),
            (91, 100, "[#########-]"),
            (95, 100, "[##########]"),
            (100, 100, "[##########]"),
            (150, 100, "[##########]"),
            (1, 0, "[----------]"),
        ];
        for (used, total, text) in cases {
            assert_eq!(bar(used, total, Status::Ok, PLAIN), text, "{used}/{total}");
        }
        assert_eq!(bar(u64::MAX, u64::MAX, Status::Ok, PLAIN), "[##########]");
        assert_eq!(
            bar(u64::MAX / 2, u64::MAX, Status::Ok, PLAIN),
            "[#####-----]"
        );
    }

    #[test]
    fn bar_width_is_fixed() {
        for used in 0..=1000 {
            let text = bar(used, 1000, Status::Warn, PLAIN);
            assert_eq!(text.chars().count(), BAR_WIDTH + 2, "{used}");
            assert!(text.is_ascii());
        }
    }

    #[test]
    fn bar_colours_only_the_cells() {
        let on = Palette::new(true);
        assert_eq!(
            bar(70, 100, Status::Crit, on),
            format!("[{}{}]", on.status(Status::Crit, "#######"), on.dim("---"))
        );
        // No escapes around an empty part.
        assert_eq!(
            bar(100, 100, Status::Ok, on),
            format!("[{}]", on.status(Status::Ok, "##########"))
        );
        assert_eq!(
            bar(0, 100, Status::Ok, on),
            format!("[{}]", on.dim("----------"))
        );
    }

    #[test]
    fn size_formats() {
        let cases: [(u64, &str); 16] = [
            (0, "0B"),
            (999, "999B"),
            (1000, "1.0K"),
            (1024, "1.0K"),
            (1536, "1.5K"),
            (10_188, "9.9K"),
            (10_189, "10K"),
            (222 * 1024 * 1024, "222M"),
            (1023 * 1024 * 1024, "1.0G"),
            (999 * 1024 * 1024, "999M"),
            (999 * 1024 * 1024 + 512 * 1024, "1.0G"),
            (38 * (1 << 30), "38G"),
            (1_288_490_189, "1.2G"),
            (3_624_796 * 1024, "3.5G"),
            (1 << 60, "1.0E"),
            (u64::MAX, "16E"),
        ];
        for (bytes, text) in cases {
            assert_eq!(format_size(bytes), text, "{bytes}");
            assert!(format_size(bytes).len() <= 4, "{bytes}");
        }
        // Every power of two and its neighbours stay within 4 characters.
        for shift in 0..64 {
            for bytes in [(1_u64 << shift) - 1, 1 << shift, (1 << shift) + 1] {
                assert!(format_size(bytes).len() <= 4, "{bytes}");
            }
        }
    }

    #[test]
    fn percent_formats() {
        assert_eq!(format_percent(0, 10), "0%");
        assert_eq!(format_percent(7900, 10_000), "79%");
        assert_eq!(format_percent(7901, 10_000), "80%");
        assert_eq!(format_percent(1, 10_000), "1%");
        assert_eq!(format_percent(10, 10), "100%");
        assert_eq!(format_percent(u64::MAX, u64::MAX), "100%");
        assert_eq!(format_percent(1, 0), "?");
    }

    #[test]
    fn truncation_keeps_both_ends() {
        let path = "/var/lib/docker/overlay2";
        assert_eq!(truncate_middle(path, 24), path, "fits");
        assert_eq!(truncate_middle(path, 100), path);
        assert_eq!(truncate_middle(path, 18), "/var/lib/~overlay2");
        assert_eq!(truncate_middle(path, 17), "/var/lib~overlay2");
        assert_eq!(truncate_middle(path, 3), "/~2");
        assert_eq!(truncate_middle(path, 2), "/~");
        assert_eq!(truncate_middle(path, 1), "~");
        assert_eq!(truncate_middle(path, 0), "");
        assert_eq!(truncate_middle("", 0), "");
        // Counted in characters, not bytes: no cut inside a character.
        assert_eq!(truncate_middle("/média/données", 9), "/méd~nées");
    }

    #[test]
    fn truncation_never_exceeds_the_width() {
        let text = "/srv/données/archives-2026/été";
        for width in 0..40 {
            let cut = truncate_middle(text, width);
            assert_eq!(
                cut.chars().count(),
                width.min(text.chars().count()),
                "{width}: {cut}"
            );
        }
    }
}
