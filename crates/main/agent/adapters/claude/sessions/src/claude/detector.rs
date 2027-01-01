//! `detector.ts`

use std::sync::Arc;

use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, DetectionServices,
};
use kangentic_agent_launch::launch::standard_unix_fallback_paths;
use kangentic_shared_domain::js;

use crate::pattern;

/// The detector's `parseVersion(raw)`
#[must_use]
pub fn parse_claude_version(raw: &str) -> Option<String> {
    pattern!(PRODUCT_NAME, r"\s*\(Claude Code\)\s*$", "i");
    let version = PRODUCT_NAME.replace(raw, "");
    let version = js::trim(&version);
    (!version.is_empty()).then(|| version.to_owned())
}

/// `new ClaudeDetector()`. It looks for the folders of nvm, so it blocks.
#[must_use]
pub fn claude_detector(services: Arc<DetectionServices>, home: &str) -> AgentDetector {
    let platform = services.platform;
    let mut fallback_paths = vec![platform.join(&[home, ".claude", "local", "claude"])];
    fallback_paths.extend(standard_unix_fallback_paths(
        &*services.files,
        platform,
        home,
        "claude",
    ));
    let config = AgentDetectorConfig {
        fallback_paths,
        supports_wsl_cli: true,
        ..AgentDetectorConfig::new("claude", Arc::new(parse_claude_version))
    };
    AgentDetector::new(config, services)
}
