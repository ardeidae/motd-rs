//! Pressure stall information from `/proc/pressure/{cpu,memory,io}`.

use std::io;

use crate::collect::{CollectError, Collector, Ctx};
use crate::model::{Item, SectionId, Value, pressure_items};
use crate::parse::pressure;

/// The resources shown, in display order, with their file.
const RESOURCES: [(&str, &str); 3] = [
    (pressure_items::CPU, "/proc/pressure/cpu"),
    (pressure_items::MEMORY, "/proc/pressure/memory"),
    (pressure_items::IO, "/proc/pressure/io"),
];

/// The `pressure` section: one item per resource the kernel reports, none
/// without PSI, so the header part is hidden there.
#[derive(Debug)]
pub struct Pressure;

impl Collector for Pressure {
    fn id(&self) -> SectionId {
        SectionId::Pressure
    }

    /// Each file is read on its own: one unreadable resource is `?`, the
    /// others keep their value.
    fn collect(&self, ctx: &Ctx) -> Result<Vec<Item>, CollectError> {
        Ok(RESOURCES
            .iter()
            .filter_map(|&(label, path)| {
                // A PSI file is three short lines: well under 256 bytes.
                value(ctx.sysroot.read_small::<256>(path)).map(|value| Item::new(label, value))
            })
            .collect())
    }
}

/// `None` when the kernel does not report the resource: a kernel before 4.20
/// or built without PSI has no `/proc/pressure` (`ENOENT`); one with PSI
/// turned off at boot (`psi=0`, the default on RHEL 8) either has no
/// directory or answers `EOPNOTSUPP` when the file is opened. Any other
/// failure is a resource that should be there: `Missing`.
fn value(read: io::Result<String>) -> Option<Value> {
    match read {
        Ok(text) => Some(
            pressure::some_avg10(&text)
                .map_or(Value::Missing, |some_avg10| Value::Pressure { some_avg10 }),
        ),
        Err(err)
            if err.kind() == io::ErrorKind::NotFound
                || err.raw_os_error() == Some(libc::EOPNOTSUPP) =>
        {
            None
        }
        Err(_) => Some(Value::Missing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;
    use crate::sysroot::Sysroot;
    use std::path::Path;

    fn collect(root: &Path) -> Vec<(String, Value)> {
        let (sys, systemd) = Fake::load(root).unwrap_or_default().into_backends();
        let ctx = Ctx {
            sysroot: Sysroot::new(root),
            sys,
            systemd,
        };
        Pressure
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

    fn pressures(values: [u32; 3]) -> Vec<(String, Value)> {
        ["cpu", "memory", "io"]
            .into_iter()
            .zip(values)
            .map(|(label, some_avg10)| (label.to_owned(), Value::Pressure { some_avg10 }))
            .collect()
    }

    #[test]
    fn fixtures_with_psi() {
        assert_eq!(fixture("rpi4-ubuntu"), pressures([1468, 0, 4]));
        assert_eq!(fixture("container"), pressures([35, 0, 7592]));
    }

    #[test]
    fn no_psi_hides_the_section() {
        // RHEL 8: PSI built in but off by default, no /proc/pressure.
        assert_eq!(fixture("rhel8"), vec![]);
    }

    #[test]
    fn one_bad_file_is_missing_the_others_stay() {
        let root = std::env::temp_dir().join(format!("motd-rs-pressure-{}", std::process::id()));
        let dir = root.join("proc/pressure");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("cpu"),
            "some avg10=1.50 avg60=0 avg300=0 total=0\n",
        )
        .unwrap();
        std::fs::write(dir.join("memory"), "garbage\n").unwrap();
        // No io file: an old kernel never lacks one alone, but a missing file
        // is never an error.
        let items = collect(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(
            items,
            vec![
                ("cpu".to_owned(), Value::Pressure { some_avg10: 150 }),
                ("memory".to_owned(), Value::Missing),
            ]
        );
    }

    #[test]
    fn psi_turned_off_is_absent_other_errors_are_missing() {
        let err = |code| Err(io::Error::from_raw_os_error(code));
        assert_eq!(value(err(libc::ENOENT)), None);
        assert_eq!(value(err(libc::EOPNOTSUPP)), None);
        assert_eq!(value(err(libc::EACCES)), Some(Value::Missing));
        assert_eq!(value(err(libc::EIO)), Some(Value::Missing));
        assert_eq!(
            value(Ok("some avg10=0.00 avg60=0.00 avg300=0.00 total=0\n".into())),
            Some(Value::Pressure { some_avg10: 0 })
        );
    }
}
