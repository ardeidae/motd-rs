//! `/proc/mdstat`: the Linux software RAID (md) arrays.
//!
//! ```text
//! Personalities : [raid1] [raid6] [raid5] [raid4]
//! md1 : active raid1 sdb1[1](F) sda1[0]
//!       523264 blocks super 1.2 [2/1] [U_]
//!
//! md0 : active raid5 sdd1[3] sdc1[1] sdb1[0]
//!       1953260544 blocks super 1.2 level 5, 512k chunk, algorithm 2 [3/3] [UUU]
//!       bitmap: 0/8 pages [0KB], 65536KB chunk
//!
//! unused devices: <none>
//! ```
//!
//! One block per array: a header line at the start of a line (`name : state
//! level members`), then indented lines. `[3/2]` is the number of devices
//! the array is made of, then how many of them work: fewer working devices
//! is a degraded array. Levels without redundancy (`raid0`, `linear`) have
//! no such field: the kernel stops them when a device fails.

use super::ParseError;

const SOURCE: &str = "/proc/mdstat";

/// One array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Array {
    /// Kernel name (`md0`, `md127`), raw from the file.
    pub name: String,
    /// What the file says about it.
    pub state: ArrayState,
}

/// The state of one [`Array`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArrayState {
    /// Running.
    Active {
        /// RAID level (`raid1`, `raid10`, `linear`), raw from the file.
        level: String,
        /// Devices the array is made of, spares not counted.
        disks: u32,
        /// Devices that work, at most `disks`.
        working: u32,
    },
    /// Not running: an array being assembled, or the container of an
    /// external metadata format (Intel RST/IMSM, DDF), which is inactive by
    /// design while the arrays inside it run as their own `md` device.
    Inactive,
    /// The header or the device count could not be read.
    Unparsable,
}

/// Every array, in file order.
///
/// # Errors
///
/// The input does not start with the `Personalities` line: it is not an
/// mdstat file (or is empty). A single unreadable array is
/// [`ArrayState::Unparsable`] instead, so the others are still shown.
pub fn arrays(input: &str) -> Result<Vec<Array>, ParseError> {
    let mut lines = input.lines().filter(|line| !line.trim().is_empty());
    if !lines
        .next()
        .is_some_and(|line| line.starts_with("Personalities :"))
    {
        return Err(ParseError::new(SOURCE, "no 'Personalities' line"));
    }
    let mut arrays: Vec<Array> = Vec::new();
    let mut header: Option<(&str, &str)> = None;
    let mut status: Option<(u32, u32)> = None;
    for line in lines {
        if line.starts_with(char::is_whitespace) {
            if header.is_some() && status.is_none() {
                status = disk_counts(line);
            }
            continue;
        }
        if let Some((name, rest)) = header.take() {
            arrays.push(array(name, rest, status.take()));
        }
        // `unused devices: <none>` has no space before its colon.
        header = line.split_once(" : ");
    }
    if let Some((name, rest)) = header {
        arrays.push(array(name, rest, status));
    }
    Ok(arrays)
}

/// One array from its header (`active (auto-read-only) raid1 sdb[1] sda[0]`)
/// and the `[n/m]` field found below it, if any.
fn array(name: &str, rest: &str, counts: Option<(u32, u32)>) -> Array {
    let mut words = rest.split_ascii_whitespace();
    let state = match words.next() {
        Some("inactive") => ArrayState::Inactive,
        Some("active") => {
            // Read-only flags come between the state and the level.
            let mut words = words.skip_while(|word| word.starts_with('('));
            match words.next() {
                Some(level) => active(level, &words.collect::<Vec<_>>(), counts),
                None => ArrayState::Unparsable,
            }
        }
        _ => ArrayState::Unparsable,
    };
    Array {
        name: name.trim().to_owned(),
        state,
    }
}

/// An active array. The device counts come from `[n/m]`; a level without
/// that field counts its members: spares `(S)` are not part of the array,
/// failed `(F)` devices are part of it but do not work.
fn active(level: &str, members: &[&str], counts: Option<(u32, u32)>) -> ArrayState {
    let (disks, working) = counts.unwrap_or_else(|| {
        let count = |keep: &dyn Fn(&&str) -> bool| {
            u32::try_from(members.iter().filter(|m| keep(m)).count()).unwrap_or(u32::MAX)
        };
        (
            count(&|m| !m.ends_with("(S)")),
            count(&|m| !m.ends_with("(S)") && !m.ends_with("(F)")),
        )
    });
    if disks == 0 {
        return ArrayState::Unparsable;
    }
    ArrayState::Active {
        level: level.to_owned(),
        disks,
        working,
    }
}

/// The `[n/m]` field of a status line: `n` devices, `m` working, `m <= n`.
/// `None` when the line has none (a `bitmap:` or `recovery` line).
fn disk_counts(line: &str) -> Option<(u32, u32)> {
    line.split_ascii_whitespace().find_map(|word| {
        let (disks, working) = word.strip_prefix('[')?.strip_suffix(']')?.split_once('/')?;
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(disks) || !digits(working) {
            return None;
        }
        let (disks, working) = (disks.parse().ok()?, working.parse().ok()?);
        (working <= disks).then_some((disks, working))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active(name: &str, level: &str, disks: u32, working: u32) -> Array {
        Array {
            name: name.into(),
            state: ArrayState::Active {
                level: level.into(),
                disks,
                working,
            },
        }
    }

    #[test]
    fn captured_server_with_a_degraded_mirror() {
        let input = "Personalities : [raid1] \n\
                     md1 : active raid1 loop5[0]\n      \
                     523264 blocks super 1.2 [2/1] [U_]\n      \n\
                     md0 : active raid1 loop4[1] loop3[0]\n      \
                     261120 blocks super 1.2 [2/2] [UU]\n      \n\
                     unused devices: <none>\n";
        assert_eq!(
            arrays(input),
            Ok(vec![
                active("md1", "raid1", 2, 1),
                active("md0", "raid1", 2, 2)
            ])
        );
    }

    #[test]
    fn no_array() {
        let input = "Personalities : [raid0] [raid1] [raid6] [raid5] [raid4] [raid10] \n\
                     unused devices: <none>\n";
        assert_eq!(arrays(input), Ok(vec![]));
        assert_eq!(
            arrays("Personalities : \nunused devices: <none>\n"),
            Ok(vec![])
        );
    }

    #[test]
    fn rebuilding_raid5_with_bitmap() {
        let input = "Personalities : [raid6] [raid5] [raid4] \n\
            md0 : active raid5 sdd1[3] sdc1[1] sdb1[0]\n      \
            1953260544 blocks super 1.2 level 5, 512k chunk, algorithm 2 [3/2] [UU_]\n      \
            [==>..................]  recovery = 12.6% (123456/976630272) finish=80.1min speed=100000K/sec\n      \
            bitmap: 0/8 pages [0KB], 65536KB chunk\n\n\
            unused devices: <none>\n";
        assert_eq!(arrays(input), Ok(vec![active("md0", "raid5", 3, 2)]));
    }

    #[test]
    fn read_only_raid10_and_raid0_without_counts() {
        let input = "Personalities : [raid0] [raid10] \n\
            md0 : active (auto-read-only) raid10 sdd[3] sdc[2] sdb[1] sda[0]\n      \
            2093056 blocks super 1.2 512K chunks 2 near-copies [4/4] [UUUU]\n\n\
            md2 : active raid0 sdf[1] sde[0] sdg[2](S)\n      \
            2095104 blocks super 1.2 512k chunks\n\n\
            md3 : active linear sdh[0] sdi[1](F)\n      \
            2095104 blocks super 1.2 0k rounding\n\n\
            unused devices: <none>\n";
        assert_eq!(
            arrays(input),
            Ok(vec![
                active("md0", "raid10", 4, 4),
                active("md2", "raid0", 2, 2),
                active("md3", "linear", 2, 1),
            ])
        );
    }

    #[test]
    fn imsm_container_is_inactive() {
        let input = "Personalities : [raid1] \n\
            md126 : active raid1 sda[1] sdb[0]\n      \
            976759808 blocks super external:/md127/0 [2/2] [UU]\n\n\
            md127 : inactive sdb[1](S) sda[0](S)\n      \
            5288 blocks super external:imsm\n\n\
            unused devices: <none>\n";
        assert_eq!(
            arrays(input),
            Ok(vec![
                active("md126", "raid1", 2, 2),
                Array {
                    name: "md127".into(),
                    state: ArrayState::Inactive
                },
            ])
        );
    }

    #[test]
    fn malformed_and_truncated() {
        assert!(arrays("").is_err());
        assert!(arrays("garbage\n").is_err());
        assert!(arrays("unused devices: <none>\n").is_err());
        let unparsable = |name: &str| Array {
            name: name.into(),
            state: ArrayState::Unparsable,
        };
        // Cut after the state, or with an unknown state.
        assert_eq!(
            arrays("Personalities : \nmd0 : active\nmd1 : clean raid1 sda[0]\n"),
            Ok(vec![unparsable("md0"), unparsable("md1")])
        );
        // Cut before the status line: the members are counted instead.
        assert_eq!(
            arrays("Personalities : [raid1]\nmd0 : active raid1 sdb[1] sda[0]"),
            Ok(vec![active("md0", "raid1", 2, 2)])
        );
        // Neither members nor counts.
        assert_eq!(
            arrays("Personalities : [raid1]\nmd0 : active raid1\n"),
            Ok(vec![unparsable("md0")])
        );
        // Impossible or garbled counts are ignored.
        assert_eq!(
            arrays(
                "Personalities : \nmd0 : active raid1 sda[0]\n  1 blocks [2/3] [x/1] [/] [UU]\n"
            ),
            Ok(vec![active("md0", "raid1", 1, 1)])
        );
        assert_eq!(
            arrays("Personalities : \nmd0 : active raid1 sda[0]\n  1 blocks [99999999999/1]\n"),
            Ok(vec![active("md0", "raid1", 1, 1)])
        );
    }
}
