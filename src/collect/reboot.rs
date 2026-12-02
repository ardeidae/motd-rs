//! Whether the machine should be rebooted, from two signals that need no
//! subprocess: the flag file packages create on the Debian family, and the
//! running kernel compared with the installed ones, which works everywhere
//! (RHEL has no flag file).

use std::io;

use crate::collect::{CollectError, Collector, Ctx, container};
use crate::model::{Item, RebootCause, SectionId, Value, reboot_items};
use crate::parse::kernel_release::{self, KernelRelease, natural_cmp};
use crate::parse::reboot_pkgs;
use crate::sysroot::Sysroot;

/// Created by packages that need a reboot (kernel, libc, …), through the
/// `update-notifier-common` helper. Its existence is the signal; `/run` is
/// a tmpfs, so the reboot clears it.
const FLAG: &str = "/run/reboot-required";
/// The packages behind [`FLAG`], one per line.
const PACKAGES: &str = "/run/reboot-required.pkgs";
/// The running kernel's release, as `uname -r` prints it.
const OSRELEASE: &str = "/proc/sys/kernel/osrelease";
/// One directory per installed kernel, named after its release.
const MODULES: &str = "/lib/modules";

/// The `reboot` section: one item per reason to reboot, none when the
/// machine runs what is installed.
#[derive(Debug)]
pub struct Reboot;

impl Collector for Reboot {
    fn id(&self) -> SectionId {
        SectionId::Reboot
    }

    /// Each signal is read on its own: one that cannot be read is `?`, the
    /// other still counts.
    fn collect(&self, ctx: &Ctx) -> Result<Vec<Item>, CollectError> {
        let sysroot = &ctx.sysroot;
        let items = [
            (reboot_items::PACKAGES, requested(sysroot)),
            (reboot_items::KERNEL, kernel_in_place(sysroot)),
        ];
        Ok(items
            .into_iter()
            .filter_map(|(label, value)| Some(Item::new(label, value?)))
            .collect())
    }
}

/// [`RebootCause::Requested`] when the flag file exists. A missing package
/// list is not an error: the flag alone is the signal.
fn requested(sysroot: &Sysroot) -> Option<Value> {
    match sysroot.exists(FLAG) {
        Ok(false) => None,
        Ok(true) => {
            let packages = sysroot
                .read_lossy(PACKAGES)
                .map(|text| reboot_pkgs::packages(&text))
                .unwrap_or_default();
            Some(Value::Reboot(RebootCause::Requested { packages }))
        }
        Err(_) => Some(Value::Missing),
    }
}

/// [`kernel`], except in a container: there the running kernel is the
/// host's, while `/lib/modules` comes from the container's image (empty in
/// most images, but a system container can have a kernel package), so
/// comparing them would say "running kernel removed" for a kernel that was
/// never meant to be installed there. And restarting the container would
/// not change the kernel anyway. The flag file still counts: a package of
/// the container wrote it, and restarting the container answers it.
/// Detection is asked only when there is an alert to drop: most machines
/// pay nothing.
fn kernel_in_place(sysroot: &Sysroot) -> Option<Value> {
    kernel(sysroot).filter(|_| !container::detect(sysroot))
}

/// The running kernel against `/lib/modules`. `None` when it is up to date,
/// and when there is nothing to compare with: no `/lib/modules` at all (a
/// container), or no directory there holding a real module tree.
///
/// Only a directory with a `kernel/` subdirectory counts as an installed
/// kernel: it holds the modules the kernel package ships, and goes with the
/// package. A removed kernel can leave its directory behind with the files
/// the package did not own: DKMS-built modules, and the `modules.*` indexes
/// `depmod` generated (so `modules.dep` is no proof: Ubuntu keeps it for
/// every removed, not purged, kernel). Without the check, a leftover newer
/// than the running kernel would ask for a reboot forever. The running
/// kernel's own directory only has to exist.
fn kernel(sysroot: &Sysroot) -> Option<Value> {
    let names = match sysroot.read_dir_names(MODULES) {
        Ok(names) => names,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return Some(Value::Missing),
    };
    // A release is a few dozen bytes.
    let Ok(text) = sysroot.read_small::<256>(OSRELEASE) else {
        return Some(Value::Missing);
    };
    let Ok(running) = kernel_release::parse(&text) else {
        return Some(Value::Missing);
    };
    let installed = |name: &str| {
        sysroot
            .exists(&format!("{MODULES}/{name}/kernel"))
            .unwrap_or(false)
    };

    if !names.iter().any(|name| name == text.trim()) {
        return names
            .iter()
            .any(|name| installed(name))
            .then_some(Value::Reboot(RebootCause::KernelRemoved));
    }
    let mut newer: Vec<(&str, KernelRelease<'_>)> = names
        .iter()
        .filter_map(|name| {
            let release = kernel_release::parse(name).ok()?;
            release
                .is_newer_than(&running)
                .then_some((name.as_str(), release))
        })
        .collect();
    // Newest first, so the first real tree is the one to name, and the
    // usual case (one newer kernel) costs one `stat`.
    newer.sort_by(|a, b| natural_cmp(b.1.version, a.1.version));
    newer
        .into_iter()
        .find(|(name, _)| installed(name))
        .map(|(name, _)| {
            Value::Reboot(RebootCause::NewerKernel {
                installed: name.to_owned(),
            })
        })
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
        Reboot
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

    fn newer(installed: &str) -> (String, Value) {
        (
            "kernel".to_owned(),
            Value::Reboot(RebootCause::NewerKernel {
                installed: installed.to_owned(),
            }),
        )
    }

    /// A root with this running kernel and these `/lib/modules`
    /// directories, each with a `kernel/` module tree when its flag is set,
    /// and the `modules.*` indexes a removed kernel leaves behind.
    fn machine(test: &str, running: &str, dirs: &[(&str, bool)]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("motd-rs-reboot-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("proc/sys/kernel")).unwrap();
        std::fs::write(
            root.join("proc/sys/kernel/osrelease"),
            format!("{running}\n"),
        )
        .unwrap();
        for &(name, tree) in dirs {
            let dir = root.join("lib/modules").join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("modules.dep"), "").unwrap();
            if tree {
                std::fs::create_dir(dir.join("kernel")).unwrap();
            }
        }
        root
    }

    #[test]
    fn both_signals_on_ubuntu() {
        let items = fixture("rpi4-ubuntu");
        let packages = vec![
            "linux-image-6.8.0-1060-raspi",
            "linux-base",
            "libc6",
            "linux-image-6.8.0-1061-raspi",
            "linux-image-6.8.0-1062-raspi",
            "linux-image-6.8.0-1063-raspi",
            "linux-image-6.8.0-1064-raspi",
            "linux-image-6.8.0-1065-raspi",
            "linux-image-6.8.0-1068-raspi",
        ];
        assert_eq!(
            items,
            vec![
                (
                    "packages".to_owned(),
                    Value::Reboot(RebootCause::Requested {
                        packages: packages.into_iter().map(String::from).collect()
                    })
                ),
                newer("6.8.0-1068-raspi"),
            ]
        );
        assert_eq!(
            fixture("debian12").get(1),
            Some(&newer("6.1.0-57-cloud-amd64"))
        );
    }

    #[test]
    fn up_to_date_machines() {
        // RHEL 8: an older kernel of another dist tag stays installed.
        assert_eq!(fixture("rhel8"), vec![]);
        // Raspberry Pi OS: the `v8` kernel of the same version is another
        // flavour, not a newer kernel.
        assert_eq!(fixture("rpi5"), vec![]);
        assert_eq!(fixture("server"), vec![]);
    }

    #[test]
    fn nothing_to_compare_with() {
        // No /lib/modules in a container.
        assert_eq!(fixture("container"), vec![]);
        assert_eq!(fixture("minimal"), vec![]);
        // Only leftovers: modules cannot be loaded anyway (netboot, …).
        let root = machine(
            "leftovers",
            "6.8.0-50-generic",
            &[("6.8.0-40-generic", false)],
        );
        assert_eq!(collect(&root), vec![]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn running_kernel_removed() {
        let root = machine(
            "removed",
            "6.6.1-arch1-1",
            &[("6.7.0-arch1-1", true), ("6.5.0-arch1-1", false)],
        );
        assert_eq!(
            collect(&root),
            vec![(
                "kernel".to_owned(),
                Value::Reboot(RebootCause::KernelRemoved)
            )]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_newer_leftover_is_skipped_for_the_next_real_tree() {
        let root = machine(
            "leftover",
            "6.8.0-50-generic",
            &[
                ("6.8.0-50-generic", false),
                ("6.8.0-90-generic", false),
                ("6.8.0-60-generic", true),
                ("6.8.0-99-lowlatency", true),
                (".cache", false),
            ],
        );
        assert_eq!(collect(&root), vec![newer("6.8.0-60-generic")]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn no_kernel_alert_in_a_container() {
        // A system container whose image has a kernel package: the host's
        // kernel has no directory in it.
        let root = machine(
            "container",
            "6.8.0-149-generic",
            &[("6.1.0-28-amd64", true)],
        );
        std::fs::create_dir_all(root.join("run/systemd")).unwrap();
        std::fs::write(root.join("run/reboot-required"), "").unwrap();
        let alert = (
            "kernel".to_owned(),
            Value::Reboot(RebootCause::KernelRemoved),
        );
        assert!(collect(&root).contains(&alert), "not detected yet");
        std::fs::write(root.join("run/systemd/container"), "lxc\n").unwrap();
        assert_eq!(
            collect(&root),
            vec![(
                "packages".to_owned(),
                Value::Reboot(RebootCause::Requested { packages: vec![] })
            )],
            "the flag file still counts"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unreadable_release_is_missing() {
        let root = machine("garbage", "", &[("6.8.0-50-generic", true)]);
        assert_eq!(collect(&root), vec![("kernel".to_owned(), Value::Missing)]);
        std::fs::remove_file(root.join("proc/sys/kernel/osrelease")).unwrap();
        assert_eq!(collect(&root), vec![("kernel".to_owned(), Value::Missing)]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn flag_without_package_list() {
        let root = machine("flag", "6.8.0-50-generic", &[("6.8.0-50-generic", true)]);
        std::fs::create_dir_all(root.join("run")).unwrap();
        std::fs::write(root.join("run/reboot-required"), "").unwrap();
        assert_eq!(
            collect(&root),
            vec![(
                "packages".to_owned(),
                Value::Reboot(RebootCause::Requested { packages: vec![] })
            )]
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
