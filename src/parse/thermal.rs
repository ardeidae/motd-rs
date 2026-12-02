//! Temperature files of the kernel's thermal and hwmon classes:
//! `/sys/class/thermal/thermal_zone*/temp` and
//! `/sys/class/hwmon/hwmon*/temp*_input`. Both hold one integer in
//! millidegrees Celsius and a newline (`33102\n` = 33.102 °C).

use super::ParseError;

const SOURCE: &str = "temperature file";

/// Readings outside this range, in millidegrees, come from a broken or
/// unconnected sensor, not from hardware that is running: silicon sensors
/// are specified from -55 °C, and a CPU shuts down well before 150 °C. Some
/// drivers report such values instead of an error (`-273000`, `255000`).
const PLAUSIBLE: std::ops::RangeInclusive<i32> = -55_000..=150_000;

/// The temperature in millidegrees Celsius.
///
/// # Errors
///
/// Not a single integer (surrounding whitespace allowed), or a value outside
/// what a working sensor reports (-55 to 150 °C).
pub fn millicelsius(input: &str) -> Result<i32, ParseError> {
    let text = input.trim();
    let value = text
        .parse::<i32>()
        .map_err(|_| ParseError::new(SOURCE, format!("'{text}' is not an integer")))?;
    if PLAUSIBLE.contains(&value) {
        Ok(value)
    } else {
        Err(ParseError::new(
            SOURCE,
            format!("{value} is not a plausible temperature"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_input() {
        // rpi4-ubuntu's cpu-thermal zone, container's x86_pkg_temp zone.
        assert_eq!(millicelsius("33102\n"), Ok(33_102));
        assert_eq!(millicelsius("59000\n"), Ok(59_000));
    }

    #[test]
    fn bounds_and_negative_values() {
        assert_eq!(millicelsius("-5250\n"), Ok(-5_250));
        assert_eq!(millicelsius("0"), Ok(0));
        assert_eq!(millicelsius("-55000"), Ok(-55_000));
        assert_eq!(millicelsius("150000"), Ok(150_000));
    }

    #[test]
    fn malformed_or_implausible_input() {
        for bad in [
            "",
            "\n",
            "abc\n",
            "33.1\n",
            "33102 33102\n",
            "+",
            "99999999999\n",
            "-273000\n",
            "255000\n",
            "150001",
            "-55001",
        ] {
            assert!(millicelsius(bad).is_err(), "{bad:?}");
        }
    }
}
