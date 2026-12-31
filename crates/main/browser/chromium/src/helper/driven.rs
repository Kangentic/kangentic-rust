//! Where the tests drive the pages from: the two containers of `scripts/port-box.mjs`, and nowhere else. Whoever reaches this port
//! can type into every terminal of the app.
//!
//! A container is known by what it is, as `TestBox` says it. That one also stands for agents, which the container that
//! tries a package may not start.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// `scripts/port-box/setup.sh` and `scripts/port-box/install.sh` put them there, as root.
const MARKS: [&str; 2] = ["/etc/kangentic-port-box", "/etc/kangentic-port-box-install"];

/// The port that the pages answer on.
pub(super) fn debugging_port() -> Option<i32> {
    port_of(
        &is_of_root,
        std::env::var("KANGENTIC_BOX_DEBUGGING_PORT").ok()?.as_str(),
    )
}

/// More switches for Chromium there, one in a line.
pub(super) fn switches() -> String {
    switches_of(
        &is_of_root,
        std::env::var("KANGENTIC_DRIVEN_SWITCHES").unwrap_or_default(),
    )
}

/// Whether the pages get WebGL there. Without a graphics card Chromium has none, unless it is asked to draw it on the processor.
pub(super) fn has_webgl() -> bool {
    debugging_port().is_some() && std::env::var_os("KANGENTIC_BOX_WEBGL").is_some()
}

fn is_of_root(place: &Path) -> bool {
    // Not through a link: somebody else could own what it points to.
    fs::symlink_metadata(place).is_ok_and(|about| about.is_file() && about.uid() == 0)
}

fn is_box(is_of_root: &dyn Fn(&Path) -> bool) -> bool {
    is_of_root(Path::new("/.dockerenv")) && MARKS.iter().any(|mark| is_of_root(Path::new(mark)))
}

fn port_of(is_of_root: &dyn Fn(&Path) -> bool, asked: &str) -> Option<i32> {
    if is_box(is_of_root) {
        asked.parse().ok()
    } else {
        None
    }
}

fn switches_of(is_of_root: &dyn Fn(&Path) -> bool, asked: String) -> String {
    if is_box(is_of_root) {
        asked
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_drives_the_pages_outside_of_the_two_containers() {
        let with = |there: &[&str]| {
            let there: Vec<_> = there.iter().map(Path::new).collect();
            port_of(&|place| there.contains(&place), "9222")
        };
        assert_eq!(with(&[]), None);
        assert_eq!(with(&["/.dockerenv"]), None);
        assert_eq!(with(&["/etc/kangentic-port-box"]), None);
        for mark in MARKS {
            assert_eq!(with(&["/.dockerenv", mark]), Some(9222));
        }
    }

    #[test]
    fn nobody_adds_a_switch_outside_of_the_two_containers() {
        let with = |there: &[&str]| {
            let there: Vec<_> = there.iter().map(Path::new).collect();
            switches_of(&|place| there.contains(&place), "a\nb=c".to_owned())
        };
        assert_eq!(with(&["/.dockerenv"]), "");
        assert_eq!(with(&[MARKS[0]]), "");
        assert_eq!(with(&["/.dockerenv", MARKS[0]]), "a\nb=c");
    }

    #[test]
    fn a_port_that_is_no_number_opens_none() {
        assert_eq!(port_of(&|_| true, "every"), None);
    }
}
