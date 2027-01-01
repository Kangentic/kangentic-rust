//! `detector.ts`

use std::sync::Arc;

use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, DetectionServices,
};
use kangentic_agent_launch::launch::standard_unix_fallback_paths;
use kangentic_shared_domain::js;

use crate::Machine;
use crate::shared::js_regex;

/// `new CodexDetector()`: the version is what follows `codex-cli`.
#[must_use]
pub fn codex_detector(machine: &Machine, detection: Arc<DetectionServices>) -> AgentDetector {
    let parse_version = |raw: &str| {
        let version = js_regex!(r"^codex-cli\s+", "i").replace(raw, "");
        let version = js::trim(&version);
        (!version.is_empty()).then(|| version.to_owned())
    };
    let config = AgentDetectorConfig {
        fallback_paths: standard_unix_fallback_paths(
            &*machine.disk,
            machine.platform,
            &machine.home,
            "codex",
        ),
        supports_wsl_cli: true,
        ..AgentDetectorConfig::new("codex", Arc::new(parse_version))
    };
    AgentDetector::new(config, detection)
}
