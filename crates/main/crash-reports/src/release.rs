//! What whoever builds a release gives to every program of it.

use std::env;
use std::path::Path;

use crate::panics::Hook;
use crate::record::{Build, ProgramName};
use crate::spool::Spool;
use crate::switches::Switches;

/// Where reports go. Only whoever builds a release gives one, and then it is in the program.
const ADDRESS: Option<&str> = option_env!("KANGENTIC_ERROR_REPORT_ADDRESS");
/// The commit that the program is made of. `package` gives it.
const COMMIT: Option<&str> = option_env!("KANGENTIC_BUILD_COMMIT");
/// Which names the app has for the system. `build.rs` of the crate `program` refuses `released` to all but the one workflow that
/// makes a release. It is asked here, because the small programs beside the app have no identity of their own.
const IDENTITY: Option<&str> = option_env!("KANGENTIC_IDENTITY");
/// The address of a stand-in server on this computer, for the tests and a preview.
const STAND_IN: &str = "KANGENTIC_ERROR_REPORT_STAND_IN";

fn given(value: Option<&str>) -> Option<String> {
    let text = value?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether this program is part of a release. Nobody else's build reports an error or counts anything by itself.
#[must_use]
pub fn is_release() -> bool {
    is_release_of(cfg!(debug_assertions), IDENTITY)
}

fn is_release_of(has_debug_checks: bool, identity: Option<&str>) -> bool {
    !has_debug_checks && identity == Some("released")
}

/// The address that the programs of a release will have, for whoever builds one now.
#[must_use]
pub fn address_for_a_build() -> Option<String> {
    given(env::var("KANGENTIC_ERROR_REPORT_ADDRESS").ok().as_deref())
}

/// Whether whoever built this program gave it an address.
#[must_use]
pub fn has_address() -> bool {
    given(ADDRESS).is_some()
}

/// The address in the build, or that of a stand-in on this computer where one may be named: in a build with the tools for
/// developers, and in the test container.
#[must_use]
pub fn address(may_name_stand_in: impl FnOnce() -> bool) -> Option<String> {
    given(ADDRESS).or_else(|| {
        let named = env::var(STAND_IN).ok()?;
        (is_on_this_computer(&named) && may_name_stand_in()).then_some(named)
    })
}

/// `http://<key>@127.0.0.1:<port>/<project>`
fn is_on_this_computer(address: &str) -> bool {
    address
        .strip_prefix("http://")
        .and_then(|rest| rest.split_once('@'))
        .is_some_and(|(key, host)| {
            // With another `@` the server is what comes after it.
            !key.contains(['/', '\\', '?', '#'])
                && !host.contains('@')
                && host.starts_with("127.0.0.1:")
        })
}

impl Build {
    /// Of this program. All programs of the app have one version.
    #[must_use]
    pub fn of_this_program() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            commit: given(COMMIT),
        }
    }
}

impl Hook {
    /// For a small program that lies beside the app. It only hears panics, because a crash below Rust needs a second program
    /// to look at it. None when nothing is reported. `data_dir` is the app's, and has passed the guard.
    #[must_use]
    pub fn of_small_program(
        program: ProgramName,
        data_dir: &Path,
        may_name_stand_in: impl FnOnce() -> bool,
    ) -> Option<Self> {
        let has_address = address(may_name_stand_in).is_some();
        let switches = Switches::of_this_process(has_address);
        let spool = switches
            .spool(data_dir)
            .filter(|spool| !spool.is_a_link())?;
        Some(Self::new(program, Build::of_this_program(), spool))
    }
}

impl Spool {
    /// Somebody can have made the folder a link. Then it is not the one in the data folder that was looked at.
    #[must_use]
    pub fn is_a_link(&self) -> bool {
        let about = self.folder().symlink_metadata();
        about.is_ok_and(|about| about.file_type().is_symlink())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_address_is_on_this_computer() {
        for (address, expected) in [
            ("http://key@127.0.0.1:4000/1", true),
            ("https://key@127.0.0.1:4000/1", false),
            ("http://key@example.com/1", false),
            ("http://key@127.0.0.1.example.com/1", false),
            ("http://127.0.0.1:1@example.com/1", false),
            ("http://example.com/@127.0.0.1:4000/1", false),
            ("http://key@127.0.0.1:4000@example.com/1", false),
            ("", false),
        ] {
            assert_eq!(is_on_this_computer(address), expected, "{address}");
        }
    }

    #[test]
    fn a_folder_that_is_a_link_is_known() {
        let folder = tempfile::tempdir().unwrap();
        let spool = Spool::in_data_folder(folder.path());
        assert!(!spool.is_a_link(), "it is not there yet");
        std::fs::create_dir(spool.folder()).unwrap();
        assert!(!spool.is_a_link());
        std::fs::remove_dir(spool.folder()).unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(elsewhere.path(), spool.folder()).unwrap();
        #[cfg(windows)]
        junction::create(elsewhere.path(), spool.folder()).unwrap();
        assert!(spool.is_a_link());
    }

    /// Whoever gives one builds a release. No test and no other build has one.
    #[test]
    fn this_build_has_no_address() {
        assert_eq!(given(ADDRESS), None);
        assert!(!has_address() && address_for_a_build().is_none());
        for blank in ["", "  ", "\r\n"] {
            assert_eq!(given(Some(blank)), None);
        }
        assert_eq!(given(Some(" a \n")).as_deref(), Some("a"));
        let folder = tempfile::tempdir().unwrap();
        let hook = Hook::of_small_program(ProgramName::AgentHook, folder.path(), || false);
        assert!(hook.is_none());
    }

    #[test]
    fn a_release_has_the_released_names_and_no_debug_checks() {
        assert!(is_release_of(false, Some("released")));
        assert!(!is_release_of(true, Some("released")));
        for identity in [None, Some(""), Some("port"), Some("release")] {
            assert!(!is_release_of(false, identity), "{identity:?}");
        }
    }

    /// A test is never built as the released app, and neither is a copy that somebody packages.
    #[test]
    fn this_build_is_no_release() {
        assert!(!is_release());
        assert!(!Switches::of_this_process(true).is_release);
    }
}
