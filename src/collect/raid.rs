//! Linux software RAID (md) arrays from `/proc/mdstat`.

use std::io;

use crate::collect::{CollectError, Collector, Ctx};
use crate::model::{Item, SectionId, Value};
use crate::parse::mdstat::{self, ArrayState};

const MDSTAT: &str = "/proc/mdstat";

/// The `raid` section: one item per running array, none without md.
#[derive(Debug)]
pub struct Raid;

impl Collector for Raid {
    fn id(&self) -> SectionId {
        SectionId::Raid
    }

    /// No `/proc/mdstat` is a kernel without the md driver loaded: no array,
    /// so no item rather than an error. Inactive arrays are left out: the
    /// container of an Intel RST (IMSM) or DDF set is inactive for good while
    /// its arrays run as their own device, so it would be a warning forever.
    fn collect(&self, ctx: &Ctx) -> Result<Vec<Item>, CollectError> {
        let text = match ctx.sysroot.read_lossy(MDSTAT) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(CollectError::Io {
                    path: MDSTAT,
                    source,
                });
            }
        };
        Ok(mdstat::arrays(&text)?
            .into_iter()
            .filter_map(|array| {
                let value = match array.state {
                    ArrayState::Active {
                        level,
                        disks,
                        working,
                    } => Value::Raid {
                        level,
                        disks,
                        working,
                    },
                    ArrayState::Inactive => return None,
                    ArrayState::Unparsable => Value::Missing,
                };
                Some(Item::new(array.name, value))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;
    use crate::sysroot::Sysroot;
    use std::path::Path;

    fn collect(root: &Path) -> Result<Vec<(String, Value)>, CollectError> {
        let (sys, systemd) = Fake::load(root).unwrap_or_default().into_backends();
        let ctx = Ctx {
            sysroot: Sysroot::new(root),
            sys,
            systemd,
        };
        Ok(Raid
            .collect(&ctx)?
            .into_iter()
            .map(|i| (i.label, i.value))
            .collect())
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn fixtures() {
        let raid1 = |disks, working| Value::Raid {
            level: "raid1".into(),
            disks,
            working,
        };
        assert_eq!(
            collect(&fixture("server")).unwrap(),
            [("md1".into(), raid1(2, 1)), ("md0".into(), raid1(2, 2))]
        );
        // md loaded, no array; md not loaded at all.
        assert_eq!(collect(&fixture("rpi4-ubuntu")).unwrap(), []);
        assert_eq!(collect(&fixture("debian12")).unwrap(), []);
    }

    #[test]
    fn inactive_left_out_unparsable_missing_garbage_an_error() {
        let dir = std::env::temp_dir().join(format!("motd-rs-raid-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("proc")).unwrap();
        let write = |text: &str| std::fs::write(dir.join("proc/mdstat"), text).unwrap();

        write(
            "Personalities : [raid1]\n\
             md127 : inactive sda[0](S)\n      5288 blocks super external:imsm\n\
             md0 : active\n",
        );
        assert_eq!(collect(&dir).unwrap(), [("md0".into(), Value::Missing)]);

        write("not mdstat\n");
        let err = collect(&dir).unwrap_err();
        assert_eq!(err.reason(), "unparsable");

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
