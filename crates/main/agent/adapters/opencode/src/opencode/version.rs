//! `version.ts` and `detector.ts`: OpenCode 1 and OpenCode 2 take different flags, and so do some releases of each.

use std::sync::{Arc, LazyLock};

use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, DetectionServices,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::launch::standard_unix_fallback_paths;

use crate::js;
use crate::spawn::full;

pub const OPENCODE_VERSION_UNREADABLE: &str =
    "Kangentic could not read the OpenCode version, so it cannot tell OpenCode 1 from OpenCode 2.";
pub const OPENCODE_REMOTE_NEEDS_SERVER_FLAG: &str =
    "OpenCode remote mode needs OpenCode 1, or OpenCode 2.2.5 or later.";
pub const OPENCODE_REMOTE_SESSION_NOT_CREATED: &str = "The OpenCode server made no session for this task, so check its URL and password with Test connection.";

/// `/^opencode\s+/i`, which some releases print before their version.
static PROGRAM_NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^opencode\s+", "i"));

/// The detector's `parseVersion(raw)`
#[must_use]
pub fn parse_open_code_version(raw: &str) -> Option<String> {
    let version = PROGRAM_NAME.replace(raw, "");
    full(Some(js::trim(&version))).map(str::to_owned)
}

/// `new OpenCodeDetector()`
#[must_use]
pub fn open_code_detector(services: Arc<DetectionServices>, home: &str) -> AgentDetector {
    let parse_version = Arc::new(|raw: &str| parse_open_code_version(raw));
    let fallback_paths =
        standard_unix_fallback_paths(&*services.files, services.platform, home, "opencode");
    let config = AgentDetectorConfig {
        fallback_paths,
        supports_wsl_cli: true,
        ..AgentDetectorConfig::new("opencode", parse_version)
    };
    AgentDetector::new(config, services)
}

/// `openCodeVersionParts(version)`: major, minor and patch.
fn parts(version: Option<&str>) -> Option<(u64, u64, u64)> {
    static VERSION: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^v?(\d+)(?=\.|$)(?:\.(\d+))?(?:\.(\d+))?", "i"));
    let version = PROGRAM_NAME.replace(js::trim(version?), "");
    let found = VERSION.captures(&version)?;
    let part = |group| {
        found
            .get(group)
            .map_or(0, |digits| digits.as_str().parse().unwrap_or(u64::MAX))
    };
    Some((part(1), part(2), part(3)))
}

/// `openCodeMajorVersion(version)`. `None` when it cannot be read.
#[must_use]
pub fn open_code_major_version(version: Option<&str>) -> Option<u64> {
    parts(version).map(|(major, ..)| major)
}

/// `isOpenCodeV2(version)`: known to be OpenCode 2 or later.
#[must_use]
pub fn is_open_code_v2(version: Option<&str>) -> bool {
    open_code_major_version(version).is_some_and(|major| major >= 2)
}

/// `openCodeSpawnWiresV2(version)`: whether a terminal is started as OpenCode 2. One whose version cannot be read is.
#[must_use]
pub fn open_code_spawn_wires_v2(version: Option<&str>) -> bool {
    open_code_major_version(version).is_none_or(|major| major >= 2)
}

/// `openCodeSupportsAutoApprove(version)`
#[must_use]
pub fn open_code_supports_auto_approve(version: Option<&str>) -> bool {
    parts(version).is_some_and(|parts| parts >= (1, 17, 12))
}

/// `openCodeTakesNewSessionId(version)`: the terminal opens a new session under an id this app made.
#[must_use]
pub fn open_code_takes_new_session_id(version: Option<&str>) -> bool {
    parts(version).is_some_and(|parts| parts >= (2, 2, 5))
}

/// `openCodeHasServerFlag(version)`
#[must_use]
pub fn open_code_has_server_flag(version: Option<&str>) -> bool {
    parts(version).is_some_and(|parts| parts >= (2, 2, 5))
}

/// `openCodeHasArchivedRun(version)`
#[must_use]
pub fn open_code_has_archived_run(version: Option<&str>) -> bool {
    parts(version).is_some_and(|parts| parts >= (2, 2, 6))
}
