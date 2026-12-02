//! Kernel release strings, as in `/proc/sys/kernel/osrelease` (`uname -r`)
//! and in the names of the `/lib/modules/<release>/` directories:
//! `6.8.0-1057-raspi`, `4.18.0-553.el8_10.x86_64`, `6.12.20+rpt-rpi-2712`.
//!
//! A release is split in two: the **version**, the leading run of digits and
//! `.`, `-`, `+` (`6.8.0-1057-`), and the **flavour**, the rest with its
//! digits dropped (`raspi`). Two releases are only compared when their
//! flavours match, so a newer `-lowlatency` kernel says nothing about a
//! running `-generic` one, and a Raspberry Pi 5 running the `2712` kernel
//! ignores the `v8` kernel installed next to it. Digits are dropped from the
//! flavour because some flavours carry the distribution release, which
//! changes when the system is upgraded: `el8_9` → `el8_10`, `fc39` → `fc40`.

use std::cmp::Ordering;

use super::ParseError;

const SOURCE: &str = "kernel release";

/// A parsed kernel release. Borrows the version from the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelRelease<'a> {
    /// The leading version part, compared in natural order.
    pub version: &'a str,
    /// What is left once the version is taken off, without its digits.
    pub flavour: String,
}

impl KernelRelease<'_> {
    /// Same flavour and a higher version.
    #[must_use]
    pub fn is_newer_than(&self, other: &KernelRelease<'_>) -> bool {
        self.flavour == other.flavour && natural_cmp(self.version, other.version).is_gt()
    }
}

/// Splits a release into version and flavour.
///
/// # Errors
///
/// Empty, or not starting with a digit (every kernel release does), or
/// holding whitespace or `/` (not a single directory name).
pub fn parse(input: &str) -> Result<KernelRelease<'_>, ParseError> {
    let text = input.trim();
    if !text.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(ParseError::new(
            SOURCE,
            format!("'{text}' does not start with a digit"),
        ));
    }
    if text.contains(|c: char| c.is_whitespace() || c == '/') {
        return Err(ParseError::new(
            SOURCE,
            format!("'{text}' is not one release"),
        ));
    }
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(text.len());
    let (version, rest) = text.split_at_checked(end).unwrap_or((text, ""));
    Ok(KernelRelease {
        version,
        flavour: rest.chars().filter(|c| !c.is_ascii_digit()).collect(),
    })
}

/// Natural order, as `sort -V` does: runs of digits compare as numbers,
/// other runs as text. In text order `6.8.0-999` would come after
/// `6.8.0-1068` (`9` > `1`), and `10.1` before `5.15`. A digit run sorts
/// before a text run at the same place. Numbers of any length are compared
/// without converting them, so nothing can overflow.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        let (Some(&first_a), Some(&first_b)) = (a.first(), b.first()) else {
            return a.len().cmp(&b.len());
        };
        let (run_a, rest_a) = run(a);
        let (run_b, rest_b) = run(b);
        let order = match (first_a.is_ascii_digit(), first_b.is_ascii_digit()) {
            (true, true) => number_cmp(run_a, run_b),
            (false, false) => run_a.cmp(run_b),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
        };
        if order.is_ne() {
            return order;
        }
        (a, b) = (rest_a, rest_b);
    }
}

/// The leading run of digits, or of non-digits, and the rest.
fn run(bytes: &[u8]) -> (&[u8], &[u8]) {
    let digit = bytes.first().is_some_and(u8::is_ascii_digit);
    let end = bytes
        .iter()
        .position(|b| b.is_ascii_digit() != digit)
        .unwrap_or(bytes.len());
    bytes.split_at_checked(end).unwrap_or((bytes, &[]))
}

/// Two runs of ASCII digits as numbers: without leading zeros, the longer
/// one is bigger, and equal lengths compare digit by digit.
fn number_cmp(a: &[u8], b: &[u8]) -> Ordering {
    let strip = |s: &'_ [u8]| -> usize { s.iter().take_while(|&&d| d == b'0').count() };
    let a = a.get(strip(a)..).unwrap_or_default();
    let b = b.get(strip(b)..).unwrap_or_default();
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(input: &str) -> (&str, String) {
        let release = parse(input).unwrap();
        (release.version, release.flavour)
    }

    fn newer(a: &str, b: &str) -> bool {
        parse(a).unwrap().is_newer_than(&parse(b).unwrap())
    }

    #[test]
    fn splits_real_releases() {
        assert_eq!(split("6.8.0-1057-raspi\n"), ("6.8.0-1057-", "raspi".into()));
        assert_eq!(
            split("4.18.0-553.el8_10.x86_64"),
            ("4.18.0-553.", "el_.x_".into())
        );
        assert_eq!(
            split("4.18.0-553.16.1.el8_10.x86_64"),
            ("4.18.0-553.16.1.", "el_.x_".into())
        );
        assert_eq!(
            split("6.12.109+rpt-rpi-2712"),
            ("6.12.109+", "rpt-rpi-".into())
        );
        assert_eq!(
            split("6.12.109+rpt-rpi-v8"),
            ("6.12.109+", "rpt-rpi-v".into())
        );
        assert_eq!(
            split("6.1.0-50-cloud-amd64"),
            ("6.1.0-50-", "cloud-amd".into())
        );
        assert_eq!(split("6.12.20-v8+"), ("6.12.20-", "v+".into()));
        assert_eq!(split("6.1.21+"), ("6.1.21+", String::new()));
        assert_eq!(split("6.6.1-arch1-1"), ("6.6.1-", "arch-".into()));
    }

    #[test]
    fn rejects_what_is_not_one_release() {
        assert!(parse("").is_err());
        assert!(parse("\n").is_err());
        assert!(parse("generic").is_err());
        assert!(parse(".gitkeep").is_err());
        assert!(parse("6.8.0 generic").is_err());
        assert!(parse("6.8.0/../x").is_err());
    }

    #[test]
    fn natural_order() {
        use Ordering::{Equal, Greater, Less};
        assert_eq!(natural_cmp("6.8.0-999-", "6.8.0-1068-"), Less);
        assert_eq!(natural_cmp("10.1.0-", "5.15.0-"), Greater);
        assert_eq!(natural_cmp("6.8.0-1057-", "6.8.0-1057-"), Equal);
        assert_eq!(natural_cmp("4.18.0-553.", "4.18.0-553.16.1."), Less);
        assert_eq!(natural_cmp("1.007", "1.7"), Equal, "leading zeros");
        assert_eq!(natural_cmp("1.08", "1.7"), Greater);
        assert_eq!(natural_cmp("1a", "1.2"), Greater, "byte order of text");
        assert_eq!(natural_cmp("1", "a"), Less, "digits first");
        assert_eq!(natural_cmp("", ""), Equal);
        assert_eq!(natural_cmp("", "1"), Less);
        let huge = "99999999999999999999999999999999999999999";
        assert_eq!(natural_cmp(huge, "1"), Greater, "no overflow");
    }

    #[test]
    fn newer_only_within_a_flavour() {
        assert!(newer("6.8.0-1068-raspi", "6.8.0-1057-raspi"));
        assert!(!newer("6.8.0-1047-raspi", "6.8.0-1057-raspi"));
        assert!(!newer("6.8.0-1057-raspi", "6.8.0-1057-raspi"));
        assert!(!newer("6.8.0-1068-lowlatency", "6.8.0-1057-generic"));
        // Raspberry Pi OS installs both, same version: neither is newer.
        assert!(!newer("6.12.109+rpt-rpi-v8", "6.12.109+rpt-rpi-2712"));
        assert!(newer("6.12.109+rpt-rpi-2712", "6.12.93+rpt-rpi-2712"));
        // A RHEL minor upgrade changes the dist tag.
        assert!(newer(
            "4.18.0-553.el8_10.x86_64",
            "4.18.0-513.5.1.el8_9.x86_64"
        ));
        assert!(newer(
            "4.18.0-553.16.1.el8_10.x86_64",
            "4.18.0-553.el8_10.x86_64"
        ));
        assert!(!newer("4.18.0-544.el8.x86_64", "4.18.0-553.el8_10.x86_64"));
        assert!(newer("6.8.5-301.fc40.x86_64", "6.5.6-300.fc39.x86_64"));
        assert!(!newer("6.1.0-57-amd64", "6.1.0-50-cloud-amd64"));
    }
}
