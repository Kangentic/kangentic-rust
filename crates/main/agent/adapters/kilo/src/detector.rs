//! `detector.ts`

use std::sync::Arc;

use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, DetectionServices,
};
use kangentic_agent_launch::launch::standard_unix_fallback_paths;
use kangentic_shared_domain::js;

use crate::pattern;

/// The detector's `parseVersion(raw)`: what does not look like a version is none.
#[must_use]
pub fn parse_kilo_version(raw: &str) -> Option<String> {
    pattern!(PROGRAM_NAME, r"^kilo(?:code)?\s+", "i");
    pattern!(VERSION, r"^v?\d+\.\d+");
    let version = PROGRAM_NAME.replace(raw, "");
    let version = js::trim(&version);
    VERSION.is_match(version).then(|| version.to_owned())
}

/// `new KiloDetector()`. It looks for the folders of nvm, so it blocks.
#[must_use]
pub fn kilo_detector(services: Arc<DetectionServices>, home: &str) -> AgentDetector {
    let platform = services.platform;
    let fallback_paths = if platform.is_windows() {
        Vec::new()
    } else {
        let mut paths = standard_unix_fallback_paths(&*services.files, platform, home, "kilo");
        paths.push(platform.join(&[home, ".kilo", "bin", "kilo"]));
        paths
    };
    let config = AgentDetectorConfig {
        binary_aliases: vec!["kilocode".to_owned()],
        fallback_paths,
        supports_wsl_cli: false,
        ..AgentDetectorConfig::new("kilo", Arc::new(parse_kilo_version))
    };
    AgentDetector::new(config, services)
}
