//! Whether anything is written down at all.

use std::env;
use std::path::Path;

use crate::spool::Spool;

/// Whether to report errors: `KANGENTIC_TELEMETRY` and `KANGENTIC_ERROR_REPORTING` first, and else only in
/// a packaged app.
#[must_use]
pub fn resolve_error_reporting_enabled(
    telemetry: Option<&str>,
    error_reporting: Option<&str>,
    is_packaged: bool,
) -> bool {
    let is_off = |value| matches!(value, Some("0" | "false"));
    let is_on = |value| matches!(value, Some("1" | "true"));
    if is_off(telemetry) || is_off(error_reporting) {
        return false;
    }
    is_on(error_reporting) || is_on(telemetry) || is_packaged
}

/// What decides whether this program writes a crash down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switches {
    /// Whether the build has an address to send to.
    pub has_address: bool,
    pub telemetry: Option<String>,
    pub error_reporting: Option<String>,
    pub is_packaged: bool,
}

impl Switches {
    /// With the two variables of this process.
    #[must_use]
    pub fn of_this_process(has_address: bool, is_packaged: bool) -> Self {
        Self {
            has_address,
            telemetry: env::var("KANGENTIC_TELEMETRY").ok(),
            error_reporting: env::var("KANGENTIC_ERROR_REPORTING").ok(),
            is_packaged,
        }
    }

    #[must_use]
    pub fn are_on(&self) -> bool {
        self.has_address
            && resolve_error_reporting_enabled(
                self.telemetry.as_deref(),
                self.error_reporting.as_deref(),
                self.is_packaged,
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
            is_packaged: true,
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
                is_packaged: false,
                ..on.clone()
            },
        ] {
            assert!(switches.spool(folder).is_none(), "{switches:?}");
        }
        let forced = Switches {
            is_packaged: false,
            error_reporting: off("1"),
            ..on
        };
        assert!(forced.are_on());
    }
}
