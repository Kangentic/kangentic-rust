//! `detector.ts`

use std::sync::{Arc, LazyLock};

use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, DetectionServices,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::launch::standard_unix_fallback_paths;
use kangentic_shared_domain::js;

use crate::Machine;

/// The version in what `droid --version` prints, which is the bare number, or the number after the name.
#[must_use]
pub fn parse_droid_version(output: &str) -> Option<String> {
    static NAME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^droid\s+", "i"));
    let version = NAME.replace(output, "");
    let version = js::trim(&version);
    (!version.is_empty()).then(|| version.to_owned())
}

/// Finds Droid. It reads the folders of nvm at once, so it blocks.
#[must_use]
pub fn droid_detector(machine: &Machine, services: Arc<DetectionServices>) -> AgentDetector {
    let mut config = AgentDetectorConfig::new("droid", Arc::new(parse_droid_version));
    config.fallback_paths =
        standard_unix_fallback_paths(&*machine.disk, machine.platform, &machine.home, "droid");
    config.supports_wsl_cli = true;
    AgentDetector::new(config, services)
}
