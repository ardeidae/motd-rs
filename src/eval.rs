//! Thresholds → [`Status`]. The only place where a value is judged: collectors
//! report raw facts and renderers only show the status decided here.

use crate::config::{Levels, Thresholds};
use crate::model::{
    RebootCause, Section, SectionId, ServiceState, Status, Value, memory_items, pressure_percent,
    temperature_celsius, usage_percent,
};

/// Which load average decides the status: the 5-minute one. The 1-minute
/// average reacts to short bursts (the login itself makes one), and the
/// 15-minute one lags too much to describe the machine now.
const LOAD_AVERAGE: usize = 1;

/// Sets the status of every evaluated item, then each section's status.
pub fn evaluate(sections: &mut [Section], thresholds: &Thresholds) {
    for section in sections {
        for item in &mut section.items {
            if let Some(status) = judge(section.id, &item.label, &item.value, thresholds) {
                item.status = status;
            }
        }
        section.refresh_status();
    }
}

/// `None` for values that have no threshold (they keep their status). A
/// `Usage` is judged by what it measures: the same value type is used for
/// RAM, swap and disks.
fn judge(
    section: SectionId,
    label: &str,
    value: &Value,
    thresholds: &Thresholds,
) -> Option<Status> {
    match (section, label, value) {
        (_, _, &Value::Load { hundredths, cpus }) => Some(load(hundredths, cpus, &thresholds.load)),
        (SectionId::Memory, memory_items::RAM, &Value::Usage { used, total }) => {
            usage(used, total, thresholds.memory)
        }
        (SectionId::Memory, memory_items::SWAP, &Value::Usage { used, total }) => {
            usage(used, total, thresholds.swap)
        }
        (SectionId::Disks, _, &Value::Usage { used, total }) => usage(used, total, thresholds.disk),
        (_, _, &Value::Inodes { used, total }) => usage(used, total, thresholds.inodes),
        (_, _, &Value::Pressure { some_avg10 }) => Some(level(
            pressure_percent(some_avg10),
            &Levels {
                warn: u32::from(thresholds.pressure.warn),
                crit: u32::from(thresholds.pressure.crit),
            },
        )),
        (_, _, &Value::Temperature { millicelsius }) => Some(level(
            temperature_celsius(millicelsius),
            &Levels {
                warn: i32::from(thresholds.temperature.warn),
                crit: i32::from(thresholds.temperature.crit),
            },
        )),
        (_, _, &Value::State(state)) => Some(watched(state)),
        (_, _, Value::Reboot(cause)) => Some(reboot(cause)),
        (_, _, &Value::Raid { disks, working, .. }) => Some(raid(disks, working)),
        (_, _, &Value::Clock { max_error_us }) => Some(level(
            max_error_us,
            &Levels {
                warn: u64::from(thresholds.clock.warn) * 1_000_000,
                crit: u64::from(thresholds.clock.crit) * 1_000_000,
            },
        )),
        _ => None,
    }
}

/// Something watched is expected to be up: someone asked to be told. A
/// stopped service, a missing process or a port that nothing listens on is
/// as critical as a failed one. A unit systemd does not know is a warning:
/// most often a typo in the config or a package removed on purpose, not an
/// outage.
const fn watched(state: ServiceState) -> Status {
    match state {
        ServiceState::Running | ServiceState::Exited | ServiceState::Listening => Status::Ok,
        ServiceState::Failed | ServiceState::Inactive | ServiceState::Closed => Status::Crit,
        ServiceState::NotFound => Status::Warn,
    }
}

/// A pending reboot is a warning: the machine works, it only runs older
/// code than what is installed. A removed running kernel is critical: a
/// driver that is not loaded yet (a USB disk, a new network card) can no
/// longer be.
const fn reboot(cause: &RebootCause) -> Status {
    match cause {
        RebootCause::Requested { .. } | RebootCause::NewerKernel { .. } => Status::Warn,
        RebootCause::KernelRemoved => Status::Crit,
    }
}

/// A RAID array missing a device is critical, whatever the level: one more
/// failure loses data (or, for RAID 6, the last safety margin), and a
/// rebuild in progress is still that until it ends.
const fn raid(disks: u32, working: u32) -> Status {
    if working < disks {
        Status::Crit
    } else {
        Status::Ok
    }
}

/// The used percentage ([`usage_percent`], rounded up like the display)
/// against percent levels: a row is in warning exactly when its shown
/// number is at or above `warn`. `None` when `total` is 0 (nothing to fill,
/// such as a machine without swap): no threshold applies.
fn usage(used: u64, total: u64, levels: Levels<u8>) -> Option<Status> {
    let percent = usage_percent(used, total)?;
    Some(level(
        percent,
        &Levels {
            warn: u64::from(levels.warn),
            crit: u64::from(levels.crit),
        },
    ))
}

/// The load average per online CPU against the levels. Unknown when the CPU
/// count is: guessing 1 would raise false alarms on big machines.
fn load(hundredths: [u32; 3], cpus: u32, levels: &Levels<f64>) -> Status {
    let Some(&average) = hundredths.get(LOAD_AVERAGE) else {
        return Status::Unknown;
    };
    if cpus == 0 {
        return Status::Unknown;
    }
    level(f64::from(average) / 100.0 / f64::from(cpus), levels)
}

/// At or above `crit` → Crit, at or above `warn` → Warn, else Ok. So a level
/// of 0 always gives at least a warning, as the config file says.
fn level<T: PartialOrd + Copy>(value: T, levels: &Levels<T>) -> Status {
    if value >= levels.crit {
        Status::Crit
    } else if value >= levels.warn {
        Status::Warn
    } else {
        Status::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Item, SectionId};

    fn levels(warn: f64, crit: f64) -> Levels<f64> {
        Levels { warn, crit }
    }

    #[test]
    fn load_is_per_cpu_on_the_5_minute_average() {
        let l = levels(1.0, 2.0);
        // rpi4-ubuntu: 2.67 over 4 CPUs = 0.67.
        assert_eq!(load([156, 267, 305], 4, &l), Status::Ok);
        // A burst in the last minute alone does not warn.
        assert_eq!(load([900, 100, 100], 2, &l), Status::Ok);
        assert_eq!(load([0, 400, 0], 4, &l), Status::Warn, "exactly warn");
        assert_eq!(load([0, 799, 0], 4, &l), Status::Warn);
        assert_eq!(load([0, 800, 0], 4, &l), Status::Crit, "exactly crit");
        assert_eq!(
            load([0, 100, 0], 0, &l),
            Status::Unknown,
            "unknown CPU count"
        );
    }

    #[test]
    fn zero_levels_always_warn() {
        assert_eq!(load([0, 0, 0], 4, &levels(0.0, 5.0)), Status::Warn);
        assert_eq!(load([0, 0, 0], 4, &levels(0.0, 0.0)), Status::Crit);
    }

    #[test]
    fn usage_is_rounded_up_percent() {
        let l = Levels { warn: 80, crit: 90 };
        assert_eq!(usage(0, 100, l), Some(Status::Ok));
        assert_eq!(usage(7900, 10_000, l), Some(Status::Ok), "79.00 %");
        assert_eq!(
            usage(7901, 10_000, l),
            Some(Status::Warn),
            "79.01 % shows 80"
        );
        assert_eq!(
            usage(8901, 10_000, l),
            Some(Status::Crit),
            "89.01 % shows 90"
        );
        assert_eq!(usage(80, 100, l), Some(Status::Warn), "exactly warn");
        assert_eq!(usage(90, 100, l), Some(Status::Crit), "exactly crit");
        assert_eq!(usage(150, 100, l), Some(Status::Crit), "over 100 %");
        assert_eq!(usage(u64::MAX, u64::MAX, l), Some(Status::Crit));
        assert_eq!(usage(0, 0, l), None, "nothing to fill");
        assert_eq!(usage(0, 1, Levels { warn: 0, crit: 0 }), Some(Status::Crit));
    }

    #[test]
    fn pressure_is_the_rounded_up_percent_against_its_levels() {
        let thresholds = Thresholds {
            pressure: Levels { warn: 10, crit: 25 },
            ..Thresholds::default()
        };
        let judge = |some_avg10| {
            judge(
                SectionId::Pressure,
                "cpu",
                &Value::Pressure { some_avg10 },
                &thresholds,
            )
        };
        assert_eq!(judge(0), Some(Status::Ok));
        assert_eq!(judge(900), Some(Status::Ok), "9.00 %");
        assert_eq!(judge(901), Some(Status::Warn), "9.01 % shows 10");
        // rpi4-ubuntu's CPU: 14.68 %.
        assert_eq!(judge(1468), Some(Status::Warn));
        assert_eq!(judge(2401), Some(Status::Crit), "24.01 % shows 25");
        assert_eq!(judge(10_000), Some(Status::Crit));
    }

    #[test]
    fn temperature_is_the_rounded_degree_against_its_levels() {
        let thresholds = Thresholds {
            temperature: Levels { warn: 70, crit: 85 },
            ..Thresholds::default()
        };
        let judge = |millicelsius| {
            judge(
                SectionId::Temperature,
                "cpu",
                &Value::Temperature { millicelsius },
                &thresholds,
            )
        };
        assert_eq!(judge(-10_000), Some(Status::Ok));
        assert_eq!(judge(33_102), Some(Status::Ok));
        assert_eq!(judge(69_499), Some(Status::Ok), "shows 69");
        assert_eq!(judge(69_500), Some(Status::Warn), "shows 70");
        assert_eq!(judge(84_499), Some(Status::Warn));
        assert_eq!(judge(84_500), Some(Status::Crit), "shows 85");
        assert_eq!(judge(150_000), Some(Status::Crit));
    }

    #[test]
    fn memory_rows_use_their_own_levels() {
        // Distinct levels, so that a swap row judged with the RAM ones fails.
        let thresholds = Thresholds {
            memory: Levels { warn: 80, crit: 90 },
            swap: Levels { warn: 10, crit: 20 },
            ..Thresholds::default()
        };
        let mut sections = [Section::new(
            SectionId::Memory,
            vec![
                Item::new(
                    "ram",
                    Value::Usage {
                        used: 50,
                        total: 100,
                    },
                ),
                Item::new(
                    "swap",
                    Value::Usage {
                        used: 15,
                        total: 100,
                    },
                ),
                Item::new("cache", Value::Bytes(u64::MAX)),
                Item::new("buffers", Value::Missing),
            ],
        )];
        evaluate(&mut sections, &thresholds);
        let [section] = &sections;
        let statuses: Vec<Status> = section.items.iter().map(|i| i.status).collect();
        assert_eq!(
            statuses,
            [Status::Ok, Status::Warn, Status::Ok, Status::Unknown]
        );
        assert_eq!(section.status, Status::Warn);
    }

    /// 7.7G of 40G swap (shown as 20%) with plenty of RAM left is idle pages
    /// swapped out, not an emergency: the default levels must not flag it.
    #[test]
    fn default_swap_levels_ignore_a_fifth_used() {
        const GIB: u64 = 1 << 30;
        let mut sections = [Section::new(
            SectionId::Memory,
            vec![Item::new(
                "swap",
                Value::Usage {
                    used: 77 * GIB / 10,
                    total: 40 * GIB,
                },
            )],
        )];
        evaluate(&mut sections, &Thresholds::default());
        let [section] = &sections;
        assert_eq!(section.status, Status::Ok);
    }

    #[test]
    fn disks_use_the_disk_levels() {
        let mut sections = [Section::new(
            SectionId::Disks,
            vec![
                Item::new(
                    "/",
                    Value::Usage {
                        used: 79,
                        total: 100,
                    },
                ),
                Item::new(
                    "/home",
                    Value::Usage {
                        used: 91,
                        total: 100,
                    },
                ),
                Item::new("/srv", Value::Missing),
            ],
        )];
        evaluate(&mut sections, &Thresholds::default()); // disk 80/90
        let statuses: Vec<Status> = sections[0].items.iter().map(|i| i.status).collect();
        assert_eq!(statuses, [Status::Ok, Status::Crit, Status::Unknown]);
        assert_eq!(sections[0].status, Status::Crit);
    }

    #[test]
    fn inodes_use_their_own_levels() {
        let thresholds = Thresholds {
            inodes: Levels { warn: 50, crit: 60 },
            ..Thresholds::default()
        };
        let mut sections = [Section::new(
            SectionId::Disks,
            vec![
                Item::new(
                    "/",
                    Value::Usage {
                        used: 55,
                        total: 100,
                    },
                ),
                Item::new(
                    "/",
                    Value::Inodes {
                        used: 55,
                        total: 100,
                    },
                ),
                Item::new(
                    "/var",
                    Value::Inodes {
                        used: 60,
                        total: 100,
                    },
                ),
            ],
        )];
        evaluate(&mut sections, &thresholds); // disk 80/90
        let statuses: Vec<Status> = sections[0].items.iter().map(|i| i.status).collect();
        assert_eq!(
            statuses,
            [Status::Ok, Status::Warn, Status::Crit],
            "the space row of / stays Ok: its own number is under the disk levels"
        );
        assert_eq!(sections[0].status, Status::Crit);
    }

    #[test]
    fn no_swap_is_ok() {
        let mut sections = [Section::new(
            SectionId::Memory,
            vec![Item::new("swap", Value::Usage { used: 0, total: 0 })],
        )];
        evaluate(&mut sections, &Thresholds::default());
        assert_eq!(sections[0].status, Status::Ok);
    }

    #[test]
    fn usage_outside_memory_is_not_judged_as_memory() {
        // The label alone does not pick the levels: a row called "ram" in
        // another section is not RAM.
        assert_eq!(
            judge(
                SectionId::Users,
                "ram",
                &Value::Usage {
                    used: 99,
                    total: 100
                },
                &Thresholds::default()
            ),
            None
        );
    }

    #[test]
    fn evaluate_sets_items_and_section() {
        let mut sections = [Section::new(
            SectionId::Load,
            vec![
                Item::new(
                    "load",
                    Value::Load {
                        hundredths: [0, 900, 0],
                        cpus: 4,
                    },
                ),
                Item::new("procs", Value::Count(98)),
                Item::new("kernel_threads", Value::Missing),
            ],
        )];
        evaluate(&mut sections, &Thresholds::default());
        let [section] = &sections;
        assert_eq!(section.items[0].status, Status::Crit);
        assert_eq!(section.items[1].status, Status::Ok, "no threshold");
        assert_eq!(
            section.items[2].status,
            Status::Unknown,
            "missing stays unknown"
        );
        assert_eq!(section.status, Status::Crit);
    }

    #[test]
    fn service_states() {
        let states = [
            (ServiceState::Running, Status::Ok),
            (ServiceState::Exited, Status::Ok),
            (ServiceState::Failed, Status::Crit),
            (ServiceState::Inactive, Status::Crit),
            (ServiceState::NotFound, Status::Warn),
        ];
        let mut sections = [Section::new(
            SectionId::Services,
            states
                .iter()
                .map(|&(state, _)| Item::new(state.as_str(), Value::State(state)))
                .chain([Item::new("cron", Value::Missing)])
                .collect(),
        )];
        evaluate(&mut sections, &Thresholds::default());
        let [section] = &sections;
        let statuses: Vec<Status> = section.items.iter().map(|i| i.status).collect();
        let mut expected: Vec<Status> = states.iter().map(|&(_, status)| status).collect();
        expected.push(Status::Unknown);
        assert_eq!(statuses, expected);
        assert_eq!(section.status, Status::Crit);
    }

    #[test]
    fn reboot_warns_unless_the_kernel_is_gone() {
        let judged = |cause| {
            judge(
                SectionId::Reboot,
                "kernel",
                &Value::Reboot(cause),
                &Thresholds::default(),
            )
        };
        assert_eq!(
            judged(RebootCause::Requested { packages: vec![] }),
            Some(Status::Warn)
        );
        assert_eq!(
            judged(RebootCause::NewerKernel {
                installed: "6.8.0-1068-raspi".into()
            }),
            Some(Status::Warn)
        );
        assert_eq!(judged(RebootCause::KernelRemoved), Some(Status::Crit));
    }

    #[test]
    fn raid_missing_a_device_is_critical() {
        let judged = |disks, working| {
            judge(
                SectionId::Raid,
                "md0",
                &Value::Raid {
                    level: "raid6".into(),
                    disks,
                    working,
                },
                &Thresholds::default(),
            )
        };
        assert_eq!(judged(4, 4), Some(Status::Ok));
        assert_eq!(judged(4, 3), Some(Status::Crit));
        assert_eq!(judged(2, 0), Some(Status::Crit));
    }

    #[test]
    fn clock_error_in_whole_seconds_against_its_levels() {
        let judged = |max_error_us| {
            judge(
                SectionId::Clock,
                "sync",
                &Value::Clock { max_error_us },
                &Thresholds::default(),
            )
        };
        assert_eq!(judged(0), Some(Status::Ok));
        assert_eq!(judged(3_999_999), Some(Status::Ok));
        assert_eq!(judged(4_000_000), Some(Status::Warn));
        assert_eq!(judged(15_999_999), Some(Status::Warn));
        // The kernel's limit, and its value at boot: not synchronised.
        assert_eq!(judged(16_000_000), Some(Status::Crit));
    }

    #[test]
    fn closed_port_is_critical() {
        let mut sections = [Section::new(
            SectionId::Ports,
            vec![
                Item::new("22/tcp", Value::State(ServiceState::Listening)),
                Item::new("80/tcp", Value::State(ServiceState::Closed)),
                Item::new("53/udp", Value::Missing),
            ],
        )];
        evaluate(&mut sections, &Thresholds::default());
        let [section] = &sections;
        let statuses: Vec<Status> = section.items.iter().map(|i| i.status).collect();
        assert_eq!(statuses, [Status::Ok, Status::Crit, Status::Unknown]);
        assert_eq!(section.status, Status::Crit);
    }
}
