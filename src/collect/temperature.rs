//! CPU temperature from the kernel's thermal zones, or from hwmon when no
//! zone describes the CPU.

use crate::collect::{CollectError, Collector, Ctx};
use crate::model::{Item, SectionId, Value, temperature_items};
use crate::parse::thermal;
use crate::sysroot::Sysroot;

const ZONES: &str = "/sys/class/thermal";
const HWMON: &str = "/sys/class/hwmon";

/// A `type`, `name` or `temp*_label` file: one short word.
const NAME_BYTES: usize = 64;
/// A temperature file: one integer.
const VALUE_BYTES: usize = 32;

/// Thermal zone `type` of Intel's package sensor: one per socket, read from
/// a CPU register.
const PACKAGE_ZONE: &str = "x86_pkg_temp";

/// hwmon drivers of the CPU itself, which read a CPU register (`coretemp`
/// for Intel, `k10temp` and the out-of-tree `zenpower` for AMD).
const CPU_DRIVERS: [&str; 3] = ["coretemp", "k10temp", "zenpower"];

/// hwmon drivers that give `Tctl` (the fan control value, raised by an
/// offset on some Ryzen and Threadripper models) next to `Tdie` (the real
/// die temperature, only on those models). Their labels are read so that
/// `Tctl` is left out when `Tdie` is there.
const OFFSET_DRIVERS: [&str; 2] = ["k10temp", "zenpower"];

/// A thermal zone: its directory name and its `type`.
type Zone = (String, String);

/// Where a temperature comes from, cheapest and most precise first.
type Source = fn(&Sysroot, &[Zone]) -> Vec<Option<i32>>;

/// The `temperature` section: one `cpu` item, the hottest sensor of the
/// first source that answers, or none without a CPU sensor (most virtual
/// machines), so the header part is hidden there.
#[derive(Debug)]
pub struct Temperature;

impl Collector for Temperature {
    fn id(&self) -> SectionId {
        SectionId::Temperature
    }

    /// Sources in order, the first one with a readable sensor wins:
    ///
    /// 1. the `x86_pkg_temp` zones (Intel);
    /// 2. the CPU hwmon drivers (AMD; Intel without the package zone);
    /// 3. the other zones named after the CPU or the system-on-chip (ARM
    ///    boards: `cpu-thermal`, `soc-thermal`).
    ///
    /// Not the hottest of all matching sensors: on x86 laptops the firmware
    /// also defines ACPI zones (`TCPU`, `acpitz`), and each of their reads
    /// runs firmware code that asks the embedded controller, measured at
    /// 6.5 ms per zone on a Dell laptop, against 0.3 ms for `x86_pkg_temp`.
    /// Other hwmon drivers are never read either: some ask the hardware at
    /// each read (an admin command for an `nvme` drive, a sleeping SATA disk
    /// woken up by `drivetemp`).
    fn collect(&self, ctx: &Ctx) -> Result<Vec<Item>, CollectError> {
        const SOURCES: [Source; 3] = [package_readings, driver_readings, zone_readings];
        let zones = zones(&ctx.sysroot);
        let mut found = false;
        for source in SOURCES {
            let readings = source(&ctx.sysroot, &zones);
            if let Some(millicelsius) = hottest(&readings) {
                let value = Value::Temperature { millicelsius };
                return Ok(vec![Item::new(temperature_items::CPU, value)]);
            }
            found |= !readings.is_empty();
        }
        // CPU sensors that all failed: `?`, not a hidden part.
        Ok(if found {
            vec![Item::new(temperature_items::CPU, Value::Missing)]
        } else {
            Vec::new()
        })
    }
}

/// Whether a thermal zone `type` names the CPU or the system-on-chip it sits
/// in. Zones have no common naming scheme: these are the names found on ARM
/// boards (`cpu-thermal`, `cpu0-thermal`, `soc-thermal`) and on x86
/// (`soc_dts0` of Atom chips, the ACPI `TCPU` of some laptops). Motherboard
/// (`acpitz`), chipset (`pch_*`), Wi-Fi and battery zones do not match.
fn is_cpu_zone(kind: &str) -> bool {
    let kind = kind.to_ascii_lowercase();
    kind.contains("cpu") || kind.contains("soc")
}

/// The highest readable value, `None` when there is none.
fn hottest(readings: &[Option<i32>]) -> Option<i32> {
    readings.iter().flatten().copied().max()
}

/// Sorted entries of `dir` named `prefix` + digits (`thermal_zone3`), not
/// the `cooling_device*` entries of the thermal class. No directory: none.
fn numbered(sysroot: &Sysroot, dir: &str, prefix: &str) -> Vec<String> {
    let mut names: Vec<String> = sysroot
        .read_dir_names(dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|name| {
            name.strip_prefix(prefix)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    names.sort_unstable();
    names
}

/// A short file, trimmed; `None` when unreadable.
fn read_name(sysroot: &Sysroot, path: &str) -> Option<String> {
    let text = sysroot.read_small::<NAME_BYTES>(path).ok()?;
    Some(text.trim().to_owned())
}

/// `None` when unreadable: a zone may answer `ENODATA` or `EAGAIN` while its
/// sensor is not ready.
fn read_value(sysroot: &Sysroot, path: &str) -> Option<i32> {
    let text = sysroot.read_small::<VALUE_BYTES>(path).ok()?;
    thermal::millicelsius(&text).ok()
}

/// Every thermal zone with a readable `type` (a plain attribute: no sensor
/// is asked).
fn zones(sysroot: &Sysroot) -> Vec<Zone> {
    numbered(sysroot, ZONES, "thermal_zone")
        .into_iter()
        .filter_map(|zone| {
            let kind = read_name(sysroot, &format!("{ZONES}/{zone}/type"))?;
            Some((zone, kind))
        })
        .collect()
}

fn zone_values(sysroot: &Sysroot, zones: &[Zone], keep: impl Fn(&str) -> bool) -> Vec<Option<i32>> {
    zones
        .iter()
        .filter(|(_, kind)| keep(kind))
        .map(|(zone, _)| read_value(sysroot, &format!("{ZONES}/{zone}/temp")))
        .collect()
}

/// One entry per Intel package zone.
fn package_readings(sysroot: &Sysroot, zones: &[Zone]) -> Vec<Option<i32>> {
    zone_values(sysroot, zones, |kind| kind == PACKAGE_ZONE)
}

/// One entry per other CPU-like zone.
fn zone_readings(sysroot: &Sysroot, zones: &[Zone]) -> Vec<Option<i32>> {
    zone_values(sysroot, zones, |kind| {
        kind != PACKAGE_ZONE && is_cpu_zone(kind)
    })
}

/// One entry per temperature input of the CPU hwmon drivers.
fn driver_readings(sysroot: &Sysroot, _: &[Zone]) -> Vec<Option<i32>> {
    let mut readings = Vec::new();
    for device in numbered(sysroot, HWMON, "hwmon") {
        let Some(name) = read_name(sysroot, &format!("{HWMON}/{device}/name")) else {
            continue;
        };
        if !CPU_DRIVERS.contains(&name.as_str()) {
            continue;
        }
        let dir = format!("{HWMON}/{device}");
        let mut inputs: Vec<String> = sysroot
            .read_dir_names(&dir)
            .unwrap_or_default()
            .into_iter()
            .filter(|file| {
                file.strip_prefix("temp")
                    .and_then(|rest| rest.strip_suffix("_input"))
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect();
        inputs.sort_unstable();
        if OFFSET_DRIVERS.contains(&name.as_str()) {
            let labelled: Vec<(String, String)> = inputs
                .into_iter()
                .map(|input| {
                    let label = format!("{dir}/{}_label", input.trim_end_matches("_input"));
                    let label = read_name(sysroot, &label).unwrap_or_default();
                    (input, label)
                })
                .collect();
            let has_tdie = labelled.iter().any(|(_, label)| label == "Tdie");
            inputs = labelled
                .into_iter()
                .filter(|(_, label)| !(has_tdie && label == "Tctl"))
                .map(|(input, _)| input)
                .collect();
        }
        readings.extend(
            inputs
                .iter()
                .map(|input| read_value(sysroot, &format!("{dir}/{input}"))),
        );
    }
    readings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;
    use std::path::{Path, PathBuf};

    fn collect(root: &Path) -> Vec<(String, Value)> {
        let (sys, systemd) = Fake::load(root).unwrap_or_default().into_backends();
        let ctx = Ctx {
            sysroot: Sysroot::new(root),
            sys,
            systemd,
        };
        Temperature
            .collect(&ctx)
            .unwrap()
            .into_iter()
            .map(|i| (i.label, i.value))
            .collect()
    }

    fn fixture(name: &str) -> Vec<(String, Value)> {
        collect(Path::new(&format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        )))
    }

    fn cpu(millicelsius: i32) -> Vec<(String, Value)> {
        vec![("cpu".to_owned(), Value::Temperature { millicelsius })]
    }

    /// A scratch root, removed when dropped.
    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("motd-rs-temperature-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }

        fn file(&self, path: &str, content: &str) -> &Self {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
            self
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn fixtures() {
        // Raspberry Pis: one `cpu-thermal` zone.
        assert_eq!(fixture("rpi4-ubuntu"), cpu(33_102));
        assert_eq!(fixture("rpi5"), cpu(58_400));
        // A Dell laptop: `x86_pkg_temp` (59.0) is read, not the hotter but
        // slow ACPI zones `TCPU_PCI` (60.0) or `TGPU` (60.05), nor the
        // `coretemp` cores (61.0 at most).
        assert_eq!(fixture("container"), cpu(59_000));
    }

    #[test]
    fn no_cpu_sensor_hides_the_section() {
        // A VPS and a VM: no thermal class at all.
        assert_eq!(fixture("debian12"), vec![]);
        assert_eq!(fixture("rhel8"), vec![]);
        // Only AC and battery hwmon devices, which are never read.
        assert_eq!(fixture("server"), vec![]);
    }

    #[test]
    fn cpu_like_zones() {
        for kind in [
            "cpu-thermal",
            "cpu_thermal",
            "cpu0-thermal",
            "TCPU",
            "soc-thermal",
            "soc_dts0",
        ] {
            assert!(is_cpu_zone(kind), "{kind:?}");
        }
        for kind in [
            "acpitz",
            "INT3400 Thermal",
            "pch_cannonlake",
            "iwlwifi_1",
            "TGPU",
            "",
        ] {
            assert!(!is_cpu_zone(kind), "{kind:?}");
        }
    }

    #[test]
    fn first_source_with_a_value_wins() {
        let root = Root::new("order");
        root.file("sys/class/thermal/thermal_zone0/type", "TCPU\n")
            .file("sys/class/thermal/thermal_zone0/temp", "70000\n")
            .file("sys/class/hwmon/hwmon0/name", "coretemp\n")
            .file("sys/class/hwmon/hwmon0/temp1_input", "50000\n");
        // The CPU driver before the ACPI zone, even though cooler.
        assert_eq!(collect(&root.0), cpu(50_000));
        root.file("sys/class/thermal/thermal_zone1/type", "x86_pkg_temp\n")
            .file("sys/class/thermal/thermal_zone1/temp", "48000\n");
        // The package zone before both.
        assert_eq!(collect(&root.0), cpu(48_000));
        // An unreadable source gives way to the next one.
        root.file("sys/class/thermal/thermal_zone1/temp", "x\n");
        assert_eq!(collect(&root.0), cpu(50_000));
        // Every zone of the last source counts: the hottest one.
        let root = Root::new("arm");
        root.file("sys/class/thermal/thermal_zone0/type", "cpu0-thermal\n")
            .file("sys/class/thermal/thermal_zone0/temp", "41000\n")
            .file("sys/class/thermal/thermal_zone1/type", "cpu1-thermal\n")
            .file("sys/class/thermal/thermal_zone1/temp", "43500\n")
            .file("sys/class/thermal/thermal_zone2/type", "gpu-thermal\n")
            .file("sys/class/thermal/thermal_zone2/temp", "52000\n");
        assert_eq!(collect(&root.0), cpu(43_500));
    }

    #[test]
    fn hwmon_when_no_zone_answers() {
        let root = Root::new("hwmon");
        root.file("sys/class/thermal/thermal_zone0/type", "acpitz\n")
            .file("sys/class/thermal/thermal_zone0/temp", "27800\n")
            .file("sys/class/thermal/cooling_device0/type", "Processor\n")
            // An Intel CPU without the x86_pkg_temp module.
            .file("sys/class/hwmon/hwmon0/name", "coretemp\n")
            .file("sys/class/hwmon/hwmon0/temp1_input", "61000\n")
            .file("sys/class/hwmon/hwmon0/temp1_label", "Package id 0\n")
            .file("sys/class/hwmon/hwmon0/temp2_input", "63000\n")
            .file("sys/class/hwmon/hwmon0/temp2_crit", "100000\n")
            // Never read: an unlisted driver, even hotter.
            .file("sys/class/hwmon/hwmon1/name", "nvme\n")
            .file("sys/class/hwmon/hwmon1/temp1_input", "70000\n");
        assert_eq!(collect(&root.0), cpu(63_000));
    }

    #[test]
    fn amd_tctl_is_left_out_when_tdie_is_there() {
        let root = Root::new("tdie");
        root.file("sys/class/hwmon/hwmon2/name", "k10temp\n")
            .file("sys/class/hwmon/hwmon2/temp1_input", "77000\n")
            .file("sys/class/hwmon/hwmon2/temp1_label", "Tctl\n")
            .file("sys/class/hwmon/hwmon2/temp2_input", "50000\n")
            .file("sys/class/hwmon/hwmon2/temp2_label", "Tdie\n")
            .file("sys/class/hwmon/hwmon2/temp3_input", "48000\n")
            .file("sys/class/hwmon/hwmon2/temp3_label", "Tccd1\n");
        assert_eq!(collect(&root.0), cpu(50_000));
        // Without Tdie (most Ryzen models: no offset), Tctl counts.
        let root = Root::new("tctl");
        root.file("sys/class/hwmon/hwmon0/name", "k10temp\n")
            .file("sys/class/hwmon/hwmon0/temp1_input", "45250\n")
            .file("sys/class/hwmon/hwmon0/temp1_label", "Tctl\n")
            .file("sys/class/hwmon/hwmon0/temp3_input", "43000\n")
            .file("sys/class/hwmon/hwmon0/temp3_label", "Tccd1\n");
        assert_eq!(collect(&root.0), cpu(45_250));
    }

    #[test]
    fn unreadable_sensors_are_missing_bad_ones_are_skipped() {
        let root = Root::new("missing");
        root.file("sys/class/thermal/thermal_zone0/type", "cpu-thermal\n")
            .file("sys/class/thermal/thermal_zone0/temp", "garbage\n")
            .file("sys/class/thermal/thermal_zone1/type", "soc-thermal\n");
        // thermal_zone1 has no temp file: unreadable too.
        assert_eq!(collect(&root.0), vec![("cpu".to_owned(), Value::Missing)]);
        // One good zone is enough; a broken sensor's -273 °C is not a value.
        root.file("sys/class/thermal/thermal_zone1/temp", "-273000\n")
            .file("sys/class/thermal/thermal_zone2/type", "cpu1-thermal\n")
            .file("sys/class/thermal/thermal_zone2/temp", "-5000\n");
        assert_eq!(collect(&root.0), cpu(-5_000));
    }

    #[test]
    fn numbered_entries_only() {
        let root = Root::new("numbered");
        root.file("sys/class/thermal/thermal_zone10/type", "x")
            .file("sys/class/thermal/thermal_zone2/type", "x")
            .file("sys/class/thermal/thermal_zone/type", "x")
            .file("sys/class/thermal/thermal_zonex/type", "x")
            .file("sys/class/thermal/cooling_device0/type", "x");
        let sysroot = Sysroot::new(&root.0);
        assert_eq!(
            numbered(&sysroot, ZONES, "thermal_zone"),
            ["thermal_zone10", "thermal_zone2"]
        );
        assert_eq!(numbered(&sysroot, HWMON, "hwmon"), Vec::<String>::new());
    }
}
