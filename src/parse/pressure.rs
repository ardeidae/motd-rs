//! `/proc/pressure/{cpu,memory,io}` (pressure stall information, kernel 4.20+):
//!
//! ```text
//! some avg10=14.68 avg60=15.93 avg300=15.55 total=2844723374648
//! full avg10=0.00 avg60=0.00 avg300=0.00 total=0
//! ```
//!
//! `some` is the share of time at least one task waited for the resource,
//! over the last 10, 60 and 300 seconds, in percent with two decimals.
//! `full` (all tasks waiting at once) is absent from `cpu` before 5.13.

use super::{ParseError, hundredths};

const SOURCE: &str = "/proc/pressure";

/// The `some avg10` value in hundredths of a percent (`14.68` → 1468).
///
/// # Errors
///
/// No `some` line, no `avg10=` field on it, or a value that is not a
/// percentage with at most two decimals (over 100 included).
pub fn some_avg10(input: &str) -> Result<u32, ParseError> {
    let line = input
        .lines()
        .find_map(|line| line.strip_prefix("some "))
        .ok_or_else(|| ParseError::new(SOURCE, "no 'some' line"))?;
    let field = line
        .split_ascii_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))
        .ok_or_else(|| ParseError::new(SOURCE, "no 'avg10' field"))?;
    hundredths(field)
        .filter(|&value| value <= 10_000)
        .ok_or_else(|| ParseError::new(SOURCE, format!("'{field}' is not a percentage")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_input() {
        // rpi4-ubuntu cpu, then container io.
        assert_eq!(
            some_avg10(
                "some avg10=14.68 avg60=15.93 avg300=15.55 total=2844723374648\n\
                 full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n"
            ),
            Ok(1468)
        );
        assert_eq!(
            some_avg10(
                "some avg10=75.92 avg60=74.52 avg300=79.03 total=56691039808\n\
                 full avg10=65.31 avg60=63.38 avg300=67.99 total=53933360789\n"
            ),
            Ok(7592)
        );
    }

    #[test]
    fn cpu_without_full_line_and_full_first() {
        // Kernels before 5.13 print no `full` line for the CPU.
        assert_eq!(
            some_avg10("some avg10=0.12 avg60=0.19 avg300=0.14 total=47765141943\n"),
            Ok(12)
        );
        assert_eq!(
            some_avg10("full avg10=9.00 avg60=0 avg300=0 total=0\nsome avg10=1.50 total=0"),
            Ok(150)
        );
        assert_eq!(some_avg10("some avg10=100.00"), Ok(10_000));
    }

    #[test]
    fn malformed_input() {
        for bad in [
            "",
            "\n",
            "full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
            "some avg60=0.00 avg300=0.00 total=0\n",
            "some avg10= avg60=0.00\n",
            "some avg10=x avg60=0.00\n",
            "some avg10=-1.00\n",
            "some avg10=100.01\n",
            "some avg10=1.234\n",
            "some avg10",
            "somE avg10=1.00\n",
        ] {
            assert!(some_avg10(bad).is_err(), "{bad:?}");
        }
    }
}
