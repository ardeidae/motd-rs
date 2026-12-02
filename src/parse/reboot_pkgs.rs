//! `/run/reboot-required.pkgs`: the packages that asked for a reboot, one
//! name per line, appended by each package's install script. A package
//! upgraded twice before the reboot is listed twice.

/// The package names, in the order they were added, each once. Blank lines
/// are skipped. Any text is accepted: names are only shown (sanitised by the
/// renderer), never interpreted.
#[must_use]
pub fn packages(input: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in input.lines().map(str::trim).filter(|n| !n.is_empty()) {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_file_with_a_repeat() {
        let input = "linux-image-6.8.0-1068-raspi\nlinux-base\nlinux-image-6.8.0-1068-raspi\n";
        assert_eq!(
            packages(input),
            ["linux-image-6.8.0-1068-raspi", "linux-base"]
        );
    }

    #[test]
    fn empty_blank_and_truncated() {
        assert_eq!(packages(""), Vec::<String>::new());
        assert_eq!(packages("\n \n"), Vec::<String>::new());
        assert_eq!(packages("libc6\nlinux-ba"), ["libc6", "linux-ba"]);
    }
}
