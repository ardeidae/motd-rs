//! `/proc/<pid>/environ`: a process's initial environment, `NAME=value`
//! entries each ended by a NUL byte (no newline, no quoting).

/// The value of `name` in the environment, `None` when it is not set. The
/// first entry wins, as in `getenv`. A last entry without its NUL (a
/// truncated read) still counts.
#[must_use]
pub fn var<'a>(environ: &'a str, name: &str) -> Option<&'a str> {
    environ
        .split('\0')
        .find_map(|entry| entry.strip_prefix(name)?.strip_prefix('='))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_variable() {
        // systemd-nspawn's PID 1 environment.
        let environ = "PATH=/usr/bin:/bin\0container=systemd-nspawn\0container_uuid=b0a7\0";
        assert_eq!(var(environ, "container"), Some("systemd-nspawn"));
        assert_eq!(var(environ, "container_uuid"), Some("b0a7"));
        assert_eq!(var(environ, "PATH"), Some("/usr/bin:/bin"));
    }

    #[test]
    fn missing_empty_and_odd_input() {
        assert_eq!(var("", "container"), None);
        assert_eq!(var("HOME=/root\0", "container"), None);
        assert_eq!(var("containers=2\0", "container"), None, "whole name only");
        assert_eq!(var("container=\0", "container"), Some(""));
        assert_eq!(var("container=lxc", "container"), Some("lxc"), "truncated");
        assert_eq!(var("container=a\0container=b\0", "container"), Some("a"));
        assert_eq!(var("\0\0garbage\0", "container"), None);
    }
}
