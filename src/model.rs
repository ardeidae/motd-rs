//! The report model: what collectors and evaluation produce and what renderers
//! consume. Pure data, no I/O and no formatting.
//!
//! Quantities stay raw (bytes, seconds): units and rounding are chosen by the
//! renderer, so text and JSON output never disagree.

use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

/// Health of an item, a section or the whole report.
///
/// The order is severity: `Ok < Unknown < Warn < Crit`. An unreadable value
/// ranks above `Ok` so it is not hidden behind healthy ones, but below real
/// problems so it never masks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Status {
    /// Within thresholds, or informational.
    #[default]
    Ok,
    /// Could not be read or evaluated.
    Unknown,
    /// Past the warning threshold.
    Warn,
    /// Past the critical threshold, or down.
    Crit,
}

impl Status {
    /// The most severe status of `statuses`, `Ok` when there is none.
    #[must_use]
    pub fn worst(statuses: impl IntoIterator<Item = Self>) -> Self {
        statuses.into_iter().max().unwrap_or_default()
    }

    /// Stable lowercase name, used in JSON output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unknown => "unknown",
            Self::Warn => "warn",
            Self::Crit => "crit",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Item labels of the [`SectionId::Load`] section. They are keys, not text:
/// renderers decide how each one is shown.
pub mod load_items {
    /// [`super::Value::Load`].
    pub const LOAD: &str = "load";
    /// Processes, kernel threads excluded ([`super::Value::Count`]).
    pub const PROCS: &str = "procs";
    /// Kernel threads ([`super::Value::Count`]). Not shown in the text
    /// output: their number depends on the hardware, not on what runs.
    pub const KERNEL_THREADS: &str = "kernel_threads";
}

/// Item labels of the [`SectionId::Pressure`] section, all
/// [`super::Value::Pressure`], in display order. A resource the kernel does
/// not report has no item; the section has none without PSI.
pub mod pressure_items {
    /// Tasks waiting for a CPU.
    pub const CPU: &str = "cpu";
    /// Tasks waiting for memory (reclaim, swap-in, thrashing): the sign of a
    /// machine short of RAM, which swap usage alone does not give.
    pub const MEMORY: &str = "memory";
    /// Tasks waiting for block I/O.
    pub const IO: &str = "io";
}

/// Item labels of the [`SectionId::Temperature`] section, all
/// [`super::Value::Temperature`]. The section has no item on a machine
/// without a CPU sensor (most virtual machines).
pub mod temperature_items {
    /// The hottest sensor of the CPU or of the system-on-chip.
    pub const CPU: &str = "cpu";
}

/// Item labels of the [`SectionId::Reboot`] section, all
/// [`super::Value::Reboot`]. Each item is a reason to reboot: the section
/// has none when no reboot is needed.
pub mod reboot_items {
    /// A package asked for it (`/run/reboot-required`, Debian family).
    pub const PACKAGES: &str = "packages";
    /// The running kernel is not the newest installed one of its flavour,
    /// or is no longer installed.
    pub const KERNEL: &str = "kernel";
}

/// Item labels of the [`SectionId::Memory`] section, in display order.
pub mod memory_items {
    /// RAM in use = `MemTotal - MemAvailable` ([`super::Value::Usage`]).
    pub const RAM: &str = "ram";
    /// Swap in use ([`super::Value::Usage`]). `total` 0 = no swap.
    pub const SWAP: &str = "swap";
    /// Page cache plus reclaimable slab ([`super::Value::Bytes`]),
    /// informational: memory the kernel gives back on demand.
    pub const CACHE: &str = "cache";
    /// Block device buffers ([`super::Value::Bytes`]), informational.
    pub const BUFFERS: &str = "buffers";
}

/// Item labels of the [`SectionId::Users`] section, all
/// [`super::Value::Count`]. The section has no item when the system keeps no
/// session record at all (a container without logind or utmp).
pub mod users_items {
    /// Distinct logged-in people.
    pub const USERS: &str = "users";
    /// Their sessions (one person with two ssh logins: 1 user, 2 sessions).
    pub const SESSIONS: &str = "sessions";
    /// Sessions opened over the network.
    pub const REMOTE: &str = "remote";
}

/// Item labels of the [`SectionId::Network`] section. Each item is a
/// [`super::Value::Address`]; a family without a default route has
/// no item.
pub mod net_items {
    /// Interface of the IPv4 default route and its address.
    pub const IPV4: &str = "ipv4";
    /// Interface of the IPv6 default route and its global address.
    pub const IPV6: &str = "ipv6";
}

/// One section of the report. Each collector fills exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SectionId {
    /// Load average, online CPUs, process count.
    Load,
    /// Pressure stall information: time lost waiting for CPU, memory, I/O.
    Pressure,
    /// CPU temperature.
    Temperature,
    /// RAM and swap.
    Memory,
    /// Mounted filesystems.
    Disks,
    /// Software RAID arrays: no row of their own, only the alert line.
    Raid,
    /// Default route and addresses.
    Network,
    /// Logged-in users and sessions.
    Users,
    /// Listening ports.
    Ports,
    /// Watched systemd units and processes.
    Services,
    /// Every failed systemd unit: no row of its own, only the alert line.
    FailedUnits,
    /// Reasons to reboot: no row of its own, only the alert line.
    Reboot,
    /// NTP synchronisation of the system clock: no row of its own, only the
    /// alert line.
    Clock,
}

impl SectionId {
    /// Every section, in a fixed order (tests, JSON, config validation).
    pub const ALL: [Self; 13] = [
        Self::Load,
        Self::Pressure,
        Self::Temperature,
        Self::Memory,
        Self::Disks,
        Self::Raid,
        Self::Network,
        Self::Users,
        Self::Ports,
        Self::Services,
        Self::FailedUnits,
        Self::Reboot,
        Self::Clock,
    ];

    /// Stable lowercase name: the key used in the config file and in JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::Pressure => "pressure",
            Self::Temperature => "temperature",
            Self::Memory => "memory",
            Self::Disks => "disks",
            Self::Raid => "raid",
            Self::Network => "net",
            Self::Users => "users",
            Self::Ports => "ports",
            Self::Services => "services",
            Self::FailedUnits => "failed_units",
            Self::Reboot => "reboot",
            Self::Clock => "clock",
        }
    }

    /// The section with this config/JSON name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.as_str() == name)
    }
}

impl fmt::Display for SectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// State of a watched service, process or port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceState {
    /// Active with a running process (or a `process:` entry that was found).
    Running,
    /// Active without a process: a oneshot unit that has finished.
    Exited,
    /// In systemd's `failed` state.
    Failed,
    /// Loaded but not active (or a `process:` entry that was not found).
    Inactive,
    /// Unknown to systemd.
    NotFound,
    /// A watched port with a listening socket.
    Listening,
    /// A watched port with no listening socket.
    Closed,
}

impl ServiceState {
    /// Stable word shown in the output and in JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Failed => "failed",
            Self::Inactive => "inactive",
            Self::NotFound => "not-found",
            Self::Listening => "listening",
            Self::Closed => "closed",
        }
    }
}

impl fmt::Display for ServiceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why the machine should be rebooted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebootCause {
    /// A package asked for a reboot after its upgrade.
    Requested {
        /// The packages listed in `/run/reboot-required.pkgs`, each once
        /// (empty when that file is missing), raw from the system.
        packages: Vec<String>,
    },
    /// A newer kernel of the running flavour is installed.
    NewerKernel {
        /// Its release (`6.8.0-1068-raspi`), raw from the system.
        installed: String,
    },
    /// The running kernel's modules are gone: it was uninstalled, so a
    /// driver that is not loaded yet can no longer be.
    KernelRemoved,
}

impl RebootCause {
    /// Stable lowercase name, used in JSON output.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Requested { .. } => "requested",
            Self::NewerKernel { .. } => "newer_kernel",
            Self::KernelRemoved => "kernel_removed",
        }
    }
}

/// The value of one row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A filled capacity, in bytes. Rendered as bar, percent, size.
    Usage {
        /// Amount in use.
        used: u64,
        /// Capacity. `0` means unknown or empty: no percentage can be shown.
        total: u64,
    },
    /// Inodes of a filesystem, in the disks section after the space row of
    /// the same mount point. A row of its own rather than a second value of
    /// the space row, so each row's status describes the one number it has:
    /// a disk with free space but no inode left is not shown as a full disk.
    /// Not a grid row: the text output shows it only in the alert line.
    Inodes {
        /// Inodes in use.
        used: u64,
        /// Inodes of the filesystem, never 0 (no row without an inode table).
        total: u64,
    },
    /// Load averages over 1, 5 and 15 minutes, in hundredths (`1.56` → 156:
    /// the kernel prints two decimals, so this is exact), and the number of
    /// online CPUs (`0` = unknown).
    Load {
        /// 1, 5 and 15 minutes.
        hundredths: [u32; 3],
        /// Online CPUs.
        cpus: u32,
    },
    /// Pressure stall information: the share of the last 10 seconds during
    /// which at least one task waited for the resource (`some avg10`), in
    /// hundredths of a percent (`14.68` % → 1468: exact, the kernel prints
    /// two decimals).
    Pressure {
        /// `some avg10`, 0 to 10 000.
        some_avg10: u32,
    },
    /// A temperature in millidegrees Celsius (`33102` = 33.102 °C), as the
    /// kernel reports it: exact, and below 0 on a cold outdoor board.
    Temperature {
        /// Millidegrees Celsius.
        millicelsius: i32,
    },
    /// A number of things (processes, …).
    Count(u64),
    /// An amount of bytes with no capacity to compare it with (cache, …).
    /// Informational: no threshold applies.
    Bytes(u64),
    /// An interface and its address: where the machine is reached from.
    Address {
        /// Interface name, raw from the system (`eth0`).
        interface: String,
        /// Its address. `None`: the interface carries the default route but
        /// has no usable address of that family.
        addr: Option<IpAddr>,
    },
    /// State of a watched service or port.
    State(ServiceState),
    /// A reason to reboot.
    Reboot(RebootCause),
    /// A running software RAID array, labelled with its kernel name (`md0`).
    Raid {
        /// RAID level (`raid1`, `linear`), raw from the system.
        level: String,
        /// Devices the array is made of, spares not counted.
        disks: u32,
        /// Devices that work: fewer than `disks` is a degraded array.
        working: u32,
    },
    /// The kernel's maximum error of the system clock. It says how long ago
    /// an NTP daemon last corrected the clock, not how wrong the clock is:
    /// see [`CLOCK_UNSYNC_US`] and [`clock_unsynced_secs`].
    Clock {
        /// Microseconds, at most [`CLOCK_UNSYNC_US`].
        max_error_us: u64,
    },
    /// Free text taken from the system. Renderers sanitise it.
    Text(String),
    /// Expected but could not be read: rendered as `?`.
    Missing,
}

/// `used` as a whole percentage of `total` (bytes or inodes), **rounded up**,
/// as POSIX requires for `df`: usage is never under-reported (99.01 % is 100), and the
/// number matches what `df` prints. Thresholds and display both use this
/// function, so a row's colour always agrees with its number. `None` when
/// `total` is 0: nothing to fill, no percentage.
#[must_use]
pub fn usage_percent(used: u64, total: u64) -> Option<u64> {
    let total = u128::from(total);
    if total == 0 {
        return None;
    }
    let percent = (u128::from(used) * 100).div_ceil(total);
    // At most u64::MAX * 100: fits in u64 only when used ≤ total, so clamp
    // the absurd case (used > total from a corrupt answer) instead.
    Some(u64::try_from(percent).unwrap_or(u64::MAX))
}

/// A pressure in hundredths of a percent as a whole percentage, **rounded
/// up** like [`usage_percent`]: thresholds and display both use it, so the
/// colour agrees with the number, and a pressure is never shown as 0 % when
/// tasks did wait.
#[must_use]
pub const fn pressure_percent(hundredths: u32) -> u32 {
    hundredths.div_ceil(100)
}

/// A temperature in millidegrees as whole degrees Celsius, rounded to the
/// nearest (half up: 69.5 °C is 70). Thresholds and display both use it, so
/// the colour agrees with the number. Not rounded up like a usage: a sensor
/// reading carries no "never under-report" rule, and the nearest degree is
/// what a person expects.
#[must_use]
pub const fn temperature_celsius(millicelsius: i32) -> i32 {
    // `div_euclid` floors, also below 0: -0.6 °C is -1, -0.4 °C is 0. The
    // sum cannot overflow for any reading the parser accepts, and saturates
    // for any other.
    millicelsius.saturating_add(500).div_euclid(1000)
}

/// Maximum clock error at which the kernel declares the clock not
/// synchronised (`NTP_PHASE_LIMIT`, 16 s), and its value at boot: the error
/// never goes above it. Below it, `timedatectl` reports the clock as
/// synchronised, whatever `STA_UNSYNC` says (chrony sets that flag on a
/// synchronised clock to keep the kernel from writing the hardware clock).
pub const CLOCK_UNSYNC_US: u64 = 16_000_000;

/// How fast the kernel raises the maximum clock error when no NTP daemon
/// corrects it: 500 µs a second, the worst drift it allows (500 ppm).
pub const CLOCK_DRIFT_US_PER_SEC: u64 = 500;

/// Seconds without an NTP correction that a maximum clock error stands for,
/// as an upper bound: the daemon leaves a small error after each correction
/// (a few ms to a few hundred), so the real time is shorter by at most a few
/// minutes.
#[must_use]
pub const fn clock_unsynced_secs(max_error_us: u64) -> u64 {
    max_error_us / CLOCK_DRIFT_US_PER_SEC
}

/// One row of a section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Row label (mount point, unit name, `ram`, …), raw from the system.
    pub label: String,
    /// What is measured.
    pub value: Value,
    /// Set by evaluation; `Ok` until then.
    pub status: Status,
}

impl Item {
    /// An item not evaluated yet (`Ok`, or `Unknown` for [`Value::Missing`]).
    #[must_use]
    pub fn new(label: impl Into<String>, value: Value) -> Self {
        let status = if value == Value::Missing {
            Status::Unknown
        } else {
            Status::Ok
        };
        Self {
            label: label.into(),
            value,
            status,
        }
    }
}

/// One section: a titled column or header line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// Which section.
    pub id: SectionId,
    /// Rows, in display order.
    pub items: Vec<Item>,
    /// Worst status of the items, or `Unknown` when the collector failed.
    pub status: Status,
    /// Why the collector produced nothing (`"timeout"`, …). A failed collector
    /// only affects its own section.
    pub error: Option<&'static str>,
}

impl Section {
    /// A section whose status is the worst of its items.
    #[must_use]
    pub fn new(id: SectionId, items: Vec<Item>) -> Self {
        let status = Status::worst(items.iter().map(|item| item.status));
        Self {
            id,
            items,
            status,
            error: None,
        }
    }

    /// A section whose collector failed or timed out.
    #[must_use]
    pub fn failed(id: SectionId, error: &'static str) -> Self {
        Self {
            id,
            items: Vec::new(),
            status: Status::Unknown,
            error: Some(error),
        }
    }

    /// Recomputes `status` after items were evaluated. A failed section stays
    /// `Unknown`.
    pub fn refresh_status(&mut self) {
        self.status = if self.error.is_some() {
            Status::Unknown
        } else {
            Status::worst(self.items.iter().map(|item| item.status))
        };
    }
}

/// Raw host facts. `None` = could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Host {
    /// Kernel hostname.
    pub hostname: Option<String>,
    /// `PRETTY_NAME` from os-release.
    pub os: Option<String>,
    /// Running kernel release.
    pub kernel: Option<String>,
    /// Hardware name of the running kernel (`uname -m`), not the build target:
    /// a 32-bit binary may run on a 64-bit kernel.
    pub arch: Option<String>,
    /// Seconds since boot.
    pub uptime_secs: Option<u64>,
    /// Local date and time with the time zone (`Tue 24 Nov 10:26 CET`), at
    /// [`Report::generated_at`].
    pub local_time: Option<String>,
}

/// How long one collector took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Which collector.
    pub section: SectionId,
    /// Wall time until its answer, or until the deadline if it timed out.
    pub elapsed: Duration,
}

/// Facts about the run itself, not the system.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Meta {
    /// One entry per collector that was started.
    pub timings: Vec<Timing>,
    /// Why the config file was rejected (the defaults were used instead).
    /// Shown as an alert, so a broken file is noticed without blocking login.
    pub config_error: Option<String>,
}

/// Everything one run collected.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// When the report was made, in seconds since the Unix epoch (file mode
    /// shows the data age from it).
    pub generated_at: i64,
    /// Host identity, always shown.
    pub host: Host,
    /// Sections, in collection order.
    pub sections: Vec<Section>,
    /// Run timings.
    pub meta: Meta,
}

impl Report {
    /// The worst status of all sections.
    #[must_use]
    pub fn status(&self) -> Status {
        Status::worst(self.sections.iter().map(|section| section.status))
    }

    /// The section with this id, if it was collected.
    #[must_use]
    pub fn section(&self, id: SectionId) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_order_is_severity() {
        assert!(Status::Ok < Status::Unknown);
        assert!(Status::Unknown < Status::Warn);
        assert!(Status::Warn < Status::Crit);
        assert_eq!(Status::worst([]), Status::Ok);
        assert_eq!(
            Status::worst([Status::Warn, Status::Ok, Status::Unknown]),
            Status::Warn
        );
        assert_eq!(Status::worst([Status::Unknown, Status::Crit]), Status::Crit);
    }

    #[test]
    fn section_names_round_trip_and_are_unique() {
        for id in SectionId::ALL {
            assert_eq!(SectionId::from_name(id.as_str()), Some(id));
        }
        let mut names: Vec<_> = SectionId::ALL.iter().map(|id| id.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SectionId::ALL.len());
        assert_eq!(SectionId::from_name("network"), None);
        assert_eq!(SectionId::from_name(""), None);
    }

    #[test]
    fn usage_percent_rounds_up() {
        assert_eq!(usage_percent(0, 100), Some(0));
        assert_eq!(usage_percent(1, 10_000), Some(1), "0.01 % is not empty");
        assert_eq!(usage_percent(7900, 10_000), Some(79), "exact stays");
        assert_eq!(usage_percent(7901, 10_000), Some(80));
        assert_eq!(usage_percent(9901, 10_000), Some(100));
        assert_eq!(usage_percent(10, 10), Some(100));
        assert_eq!(usage_percent(u64::MAX, u64::MAX), Some(100));
        assert_eq!(usage_percent(u64::MAX, 1), Some(u64::MAX), "clamped");
        assert_eq!(usage_percent(1, 0), None);
        assert_eq!(usage_percent(0, 0), None);
    }

    #[test]
    fn pressure_percent_rounds_up() {
        assert_eq!(pressure_percent(0), 0);
        assert_eq!(pressure_percent(1), 1, "0.01 % of waiting is not none");
        assert_eq!(pressure_percent(900), 9, "exact stays");
        assert_eq!(pressure_percent(901), 10);
        assert_eq!(pressure_percent(10_000), 100);
        assert_eq!(pressure_percent(u32::MAX), 42_949_673);
    }

    #[test]
    fn temperature_rounds_to_the_nearest_degree() {
        assert_eq!(temperature_celsius(33_102), 33);
        assert_eq!(temperature_celsius(69_499), 69);
        assert_eq!(temperature_celsius(69_500), 70, "half up");
        assert_eq!(temperature_celsius(0), 0);
        assert_eq!(temperature_celsius(-400), 0);
        assert_eq!(temperature_celsius(-500), 0, "half up below 0 too");
        assert_eq!(temperature_celsius(-501), -1);
        assert_eq!(temperature_celsius(-55_000), -55);
        assert_eq!(temperature_celsius(i32::MAX), 2_147_483);
        assert_eq!(temperature_celsius(i32::MIN), -2_147_484);
    }

    #[test]
    fn missing_item_starts_unknown() {
        assert_eq!(Item::new("ram", Value::Missing).status, Status::Unknown);
        let usage = Value::Usage { used: 1, total: 2 };
        assert_eq!(Item::new("/", usage).status, Status::Ok);
    }

    #[test]
    fn section_status_is_worst_item() {
        let mut warn = Item::new("/home", Value::Usage { used: 9, total: 10 });
        warn.status = Status::Warn;
        let items = vec![Item::new("/", Value::Usage { used: 1, total: 10 }), warn];
        let mut section = Section::new(SectionId::Disks, items);
        assert_eq!(section.status, Status::Warn);
        assert!(section.error.is_none());

        if let Some(first) = section.items.first_mut() {
            first.status = Status::Crit;
        }
        section.refresh_status();
        assert_eq!(section.status, Status::Crit);

        assert_eq!(Section::new(SectionId::Ports, vec![]).status, Status::Ok);
    }

    #[test]
    fn failed_section_stays_unknown() {
        let mut section = Section::failed(SectionId::Services, "timeout");
        assert_eq!(section.status, Status::Unknown);
        assert_eq!(section.error, Some("timeout"));
        section.refresh_status();
        assert_eq!(section.status, Status::Unknown);
    }

    #[test]
    fn report_status_and_lookup() {
        let mut crit = Item::new("httpd", Value::State(ServiceState::Failed));
        crit.status = Status::Crit;
        let report = Report {
            sections: vec![
                Section::failed(SectionId::Load, "timeout"),
                Section::new(SectionId::Services, vec![crit]),
            ],
            ..Report::default()
        };
        assert_eq!(report.status(), Status::Crit);
        assert_eq!(
            report.section(SectionId::Load).and_then(|s| s.error),
            Some("timeout")
        );
        assert!(report.section(SectionId::Disks).is_none());
        assert_eq!(Report::default().status(), Status::Ok);
    }

    #[test]
    fn display_names() {
        assert_eq!(Status::Crit.to_string(), "crit");
        assert_eq!(SectionId::Network.to_string(), "net");
        assert_eq!(ServiceState::NotFound.to_string(), "not-found");
        assert_eq!(RebootCause::KernelRemoved.as_str(), "kernel_removed");
    }
}
