//! The one place where the port may start agents and end processes: the container of `scripts/port-box.mjs`.
//!
//! It is known by what it is. Linux, inside Docker, with a file that only its image has, and that only root can
//! write. There is no flag and no variable for it, because an agent could set one.

use std::fs;
use std::path::Path;

/// Docker puts it in every container.
const DOCKER: &str = "/.dockerenv";

/// `scripts/port-box/setup.sh` puts it in the image.
const MARK: &str = "/etc/kangentic-port-box";

/// Why this is not the test container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "agents and other programs start only in the test container (node scripts/port-box.mjs), and this is not it: {missing}"
)]
pub struct NotTheTestBox {
    missing: &'static str,
}

/// Says that this program runs in the test container. Only [`TestBox::here`] makes one, so a function that starts
/// a program and takes a `TestBox` cannot be called anywhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestBox(());

impl TestBox {
    /// # Errors
    /// Everywhere but in the test container.
    pub fn here() -> Result<Self, NotTheTestBox> {
        Self::from(&Facts {
            is_linux: cfg!(target_os = "linux"),
            is_docker: Path::new(DOCKER).exists(),
            has_mark: is_file_of_root(Path::new(MARK)),
        })
    }

    fn from(facts: &Facts) -> Result<Self, NotTheTestBox> {
        let missing = if !facts.is_linux {
            "this is not Linux"
        } else if !facts.is_docker {
            "this is not inside Docker"
        } else if !facts.has_mark {
            "the file of its image is missing"
        } else {
            return Ok(Self(()));
        };
        Err(NotTheTestBox { missing })
    }
}

struct Facts {
    is_linux: bool,
    is_docker: bool,
    has_mark: bool,
}

#[cfg(unix)]
fn is_file_of_root(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    // Not through a link: somebody else could own what it points to.
    fs::symlink_metadata(path).is_ok_and(|about| about.is_file() && about.uid() == 0)
}

#[cfg(not(unix))]
fn is_file_of_root(path: &Path) -> bool {
    // Asked for the message only. Without Linux the answer is no.
    fs::symlink_metadata(path).is_ok_and(|about| about.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_all_three() {
        for (is_linux, is_docker, has_mark) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
            (false, false, false),
        ] {
            let facts = Facts {
                is_linux,
                is_docker,
                has_mark,
            };
            assert!(TestBox::from(&facts).is_err());
        }
        let all = Facts {
            is_linux: true,
            is_docker: true,
            has_mark: true,
        };
        assert!(TestBox::from(&all).is_ok());
    }

    /// The same test runs on this computer and in the container, and has to end differently.
    #[test]
    fn is_the_container_or_says_why_not() {
        let has_mark = is_file_of_root(Path::new(MARK));
        match TestBox::here() {
            Ok(_) => assert!(has_mark),
            Err(refused) => assert!(refused.to_string().contains("port-box.mjs"), "{refused}"),
        }
        #[cfg(windows)]
        assert!(
            TestBox::here()
                .unwrap_err()
                .to_string()
                .ends_with("this is not Linux")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_mark_somebody_else_wrote_or_a_link_to_one_of_root_does_not_count() {
        let folder = tempfile::tempdir().unwrap();
        let (own, link) = (folder.path().join("own"), folder.path().join("link"));
        fs::write(&own, "mark").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", &link).unwrap();
        assert!(is_file_of_root(Path::new("/etc/passwd")));
        assert!(!is_file_of_root(&link));
        // Root's own files count, so this says something only for another user.
        if fs::metadata(&own).is_ok_and(|about| std::os::unix::fs::MetadataExt::uid(&about) != 0) {
            assert!(!is_file_of_root(&own));
        }
    }
}
