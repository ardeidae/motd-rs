//! Whether motd-rs runs inside a container.
//!
//! A container is not a virtual machine: its processes run on the host's
//! kernel, isolated by namespaces. So what comes from the kernel (the
//! running release, uptime, load, `/proc/meminfo`, PSI, sensors) describes
//! the host, while files (`/etc/os-release`, `/lib/modules`) come from the
//! container's image. A check that compares the two, such as the running
//! kernel against the installed ones, means nothing there.

use crate::parse::environ;
use crate::sysroot::Sysroot;

/// Files that container managers create for the processes inside:
/// systemd as PID 1 records the manager it detected (nspawn, LXC,
/// Podman, …) in `/run/systemd/container`; the container interface of
/// systemd-nspawn and Podman has `/run/host/container-manager`; Podman
/// writes `/run/.containerenv` and Docker `/.dockerenv`. Each is readable
/// by any user.
const MARKERS: [&str; 4] = [
    "/run/systemd/container",
    "/run/host/container-manager",
    "/run/.containerenv",
    "/.dockerenv",
];

/// PID 1's environment. LXC, systemd-nspawn and Podman set `container=` in
/// it, which also covers a container without systemd. Only root can read it
/// (mode 0400): for other users this source is skipped.
const PID1_ENVIRON: &str = "/proc/1/environ";

/// `true` when a container manager left one of its marks. Best effort:
/// nothing marks a Kubernetes pod under containerd or CRI-O, for example.
/// Costs a few `stat` calls, so callers ask only when the answer matters.
#[must_use]
pub fn detect(sysroot: &Sysroot) -> bool {
    MARKERS
        .iter()
        .any(|path| sysroot.exists(path).unwrap_or(false))
        || sysroot
            .read_lossy(PID1_ENVIRON)
            .is_ok_and(|text| environ::var(&text, "container").is_some_and(|name| !name.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> Sysroot {
        Sysroot::new(format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
    }

    fn scratch(test: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("motd-rs-container-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn fixtures() {
        // Captured in Docker: `/.dockerenv`.
        assert!(detect(&fixture("container")));
        for name in [
            "debian12",
            "rhel8",
            "rpi4-ubuntu",
            "rpi5",
            "server",
            "minimal",
        ] {
            assert!(!detect(&fixture(name)), "{name}");
        }
    }

    #[test]
    fn each_marker_is_enough() {
        for marker in MARKERS {
            let root = scratch("marker");
            let path = root.join(marker.trim_start_matches('/'));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            assert!(detect(&Sysroot::new(&root)), "{marker}");
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn pid1_environment() {
        let root = scratch("environ");
        std::fs::create_dir_all(root.join("proc/1")).unwrap();
        let environ = root.join("proc/1/environ");
        std::fs::write(&environ, "TERM=linux\0container=lxc\0").unwrap();
        assert!(detect(&Sysroot::new(&root)));
        // Empty, or absent: a machine booted normally.
        std::fs::write(&environ, "TERM=linux\0container=\0").unwrap();
        assert!(!detect(&Sysroot::new(&root)));
        std::fs::write(&environ, "TERM=linux\0").unwrap();
        assert!(!detect(&Sysroot::new(&root)));
        let _ = std::fs::remove_dir_all(root);
    }
}
