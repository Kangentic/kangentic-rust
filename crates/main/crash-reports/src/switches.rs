//! Whether anything is written down at all.

use std::env;
use std::path::Path;

use kangentic_error_reporting::switch::resolve_error_reporting_enabled;

use crate::release::is_release;
use crate::spool::Spool;

/// What decides whether this program writes a crash down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switches {
    /// Whether the build has an address to send to.
    pub has_address: bool,
    pub telemetry: Option<String>,
    pub error_reporting: Option<String>,
    /// Whether the build is a release, which reports when neither is set.
    pub is_release: bool,
}

impl Switches {
    /// With the two variables of this process, and for this build.
    #[must_use]
    pub fn of_this_process(has_address: bool) -> Self {
        Self {
            has_address,
            telemetry: env::var("KANGENTIC_TELEMETRY").ok(),
            error_reporting: env::var("KANGENTIC_ERROR_REPORTING").ok(),
            is_release: is_release(),
        }
    }

    #[must_use]
    pub fn are_on(&self) -> bool {
        self.has_address
            && resolve_error_reporting_enabled(
                self.telemetry.as_deref(),
                self.error_reporting.as_deref(),
                self.is_release,
            )
    }

    /// The spool in this data folder, or `None` when nothing may be written.
    #[must_use]
    pub fn spool(&self, data_dir: &Path) -> Option<Spool> {
        self.are_on().then(|| Spool::in_data_folder(data_dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_switch_turns_all_of_it_off() {
        let on = Switches {
            has_address: true,
            telemetry: None,
            error_reporting: None,
            is_release: true,
        };
        let folder = Path::new("data");
        assert!(on.spool(folder).is_some());
        let off = |value: &str| Some(value.to_owned());
        for switches in [
            Switches {
                has_address: false,
                ..on.clone()
            },
            Switches {
                telemetry: off("0"),
                ..on.clone()
            },
            Switches {
                telemetry: off("false"),
                error_reporting: off("1"),
                ..on.clone()
            },
            Switches {
                error_reporting: off("0"),
                telemetry: off("1"),
                ..on.clone()
            },
            Switches {
                is_release: false,
                ..on.clone()
            },
        ] {
            assert!(switches.spool(folder).is_none(), "{switches:?}");
        }
        let forced = Switches {
            is_release: false,
            error_reporting: off("1"),
            ..on
        };
        assert!(forced.are_on());
    }
}
