//! `version.ts`

use kangentic_shared_domain::js;

use crate::{adapter::filled, pattern};

/// The release this adapter was measured with.
pub const KILO_MEASURED_VERSION: &str = "7.8.40";
/// The first release whose `--auto` was measured.
const AUTO_APPROVE_FLOOR: [f64; 3] = [7.0, 8.0, 40.0];

/// `kiloVersionParts(version)`: major, minor and patch.
#[must_use]
pub fn kilo_version_parts(version: Option<&str>) -> Option<[f64; 3]> {
    pattern!(PROGRAM_NAME, r"^kilo\s+", "i");
    pattern!(VERSION, r"^v?(\d+)(?=\.|$)(?:\.(\d+))?(?:\.(\d+))?", "i");
    let version = PROGRAM_NAME.replace(js::trim(filled(version)?), "");
    let found = VERSION.captures(&version)?;
    let part = |group| {
        found
            .get(group)
            .map_or(Some(0.0), |digits| digits.as_str().parse().ok())
    };
    Some([part(1)?, part(2)?, part(3)?])
}

/// `kiloSupportsAutoApprove(version)`. Not for a version that cannot be read.
#[must_use]
pub fn kilo_supports_auto_approve(version: Option<&str>) -> bool {
    kilo_version_parts(version).is_some_and(|parts| parts >= AUTO_APPROVE_FLOOR)
}
