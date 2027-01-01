//! `session-captures.ts`: where a session's captures are, and how its agent names them.

use kangentic_agent_common::Platform;

use crate::app::Failure;

/// Two checks of `browser-payload.ts`.
pub trait PayloadRules {
    /// `isValidSessionId`
    fn is_valid_session_id(&self, session_id: &str) -> bool;

    /// `isCrossDrivePath`
    fn is_cross_drive_path(&self, relative_path: &str) -> bool;
}

/// `sessionCaptureDir`
///
/// # Errors
/// When the session's id is not well formed, because it goes into a path.
pub fn session_capture_dir(
    rules: &dyn PayloadRules,
    platform: Platform,
    project_root: &str,
    session_id: &str,
) -> Result<String, Failure> {
    if !rules.is_valid_session_id(session_id) {
        return Err("A session capture folder needs a well-formed session id".into());
    }
    Ok(platform.join(&[
        project_root,
        ".kangentic",
        "sessions",
        session_id,
        "captures",
    ]))
}

/// `pathForAgent`: the path from the agent's folder, or the whole one on another drive.
#[must_use]
pub fn path_for_agent(
    rules: &dyn PayloadRules,
    platform: Platform,
    agent_folder: &str,
    absolute_path: &str,
) -> String {
    let relative = platform.relative(agent_folder, absolute_path);
    if rules.is_cross_drive_path(&relative) {
        absolute_path.to_owned()
    } else {
        relative
    }
}
