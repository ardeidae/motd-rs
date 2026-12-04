//! Pure parsers: `&str` → typed value, no I/O. Each one is tested on real
//! captured input and on malformed input.

use std::fmt;

pub mod comm;
pub mod cpu_list;
pub mod environ;
pub mod if_inet6;
pub mod kernel_release;
pub mod loadavg;
pub mod mdstat;
pub mod meminfo;
pub mod mountinfo;
pub mod net_sockets;
pub mod os_release;
pub mod pid_list;
pub mod pid_stat;
pub mod pressure;
pub mod reboot_pkgs;
pub mod route;
pub mod thermal;
pub mod uptime;
pub mod utmp;

/// A parser failed on its input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// What was being parsed (`"/proc/uptime"`).
    pub source: &'static str,
    /// Why it failed.
    pub reason: String,
}

impl ParseError {
    pub(crate) fn new(source: &'static str, reason: impl Into<String>) -> Self {
        Self {
            source,
            reason: reason.into(),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot parse {}: {}", self.source, self.reason)
    }
}

impl std::error::Error for ParseError {}

/// A decimal with at most two decimals, in hundredths: `"1.56"` → 156,
/// `"12"` → 1200, `"0.5"` → 50. The kernel prints load and pressure averages
/// with exactly two decimals, so integers keep them exact. Digits only: no
/// sign, no exponent. `None` on anything else or on overflow.
pub(crate) fn hundredths(field: &str) -> Option<u32> {
    let (whole, fraction) = field.split_once('.').unwrap_or((field, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(fraction) || fraction.len() > 2 {
        return None;
    }
    let fraction = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u32>().ok()? * 10,
        _ => fraction.parse::<u32>().ok()?,
    };
    whole
        .parse::<u32>()
        .ok()?
        .checked_mul(100)?
        .checked_add(fraction)
}
