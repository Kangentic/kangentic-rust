//! What Goose shows: `program-status-parser.ts`, `transcript-cleanup.ts` and the version of `detector.ts`.

use std::sync::{Arc, LazyLock};

use kangentic_agent_common::agent::cli::agent_detector::{
    AgentDetector, AgentDetectorConfig, DetectionServices,
};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::launch::standard_unix_fallback_paths;
use kangentic_agent_launch::terminal::{ProgramStatusParser, ProgramStatusParserOptions};
use kangentic_shared_types::PermissionWaitKind;

use crate::handoff::HandoffText;

/// `new GooseProgramStatusParser()`
#[must_use]
pub fn goose_program_status_parser() -> ProgramStatusParser {
    let kinds = [
        ("question", PermissionWaitKind::Question),
        ("permission", PermissionWaitKind::Approval),
    ];
    let settled = ["idle", "done", "error", "clear"];
    ProgramStatusParser::new(ProgramStatusParserOptions {
        wait_kinds: kinds.map(|(name, kind)| (name.to_owned(), kind)).into(),
        settled_states: settled.map(str::to_owned).into(),
        max_carry: Some(4096),
        ..ProgramStatusParserOptions::default()
    })
}

/// `cleanGooseTranscript(rawText)`: the conversation without Goose's banner and its context bar.
#[must_use]
pub fn clean_goose_transcript(raw_text: &str, handoff: &dyn HandoffText) -> Option<String> {
    static NOISE: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
        let patterns = [
            r"__\( O\)>",
            r"^\s*\\_{4}\)",
            r"^\s*L L\s+goose is ready",
            r"^\s*[━╌]+\s+\d+%\s+\S+\/\S+\s*$",
            r"context usage unavailable \(context limit is 0\)",
        ];
        patterns.map(|pattern| JsRegex::new(pattern, "")).into()
    });
    let lines = handoff.filter_noise_lines(raw_text.split('\n').collect(), &NOISE);
    handoff.finalize_transcript(&lines.join("\n"))
}

/// `parseGooseVersion(raw)`. Two other tools have a program of the same name, and theirs is no version here.
#[must_use]
pub fn parse_goose_version(raw: &str) -> Option<String> {
    static NAMED: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^goose(?:-cli)?\s+v?(\d[\w.+-]*)", "i"));
    static BARE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^v?(\d+\.\d+\.\d+[\w.+-]*)", "i"));
    let banner = crate::js::trim(raw);
    let version = NAMED.group(banner, 1).or_else(|| BARE.group(banner, 1));
    version.map(str::to_owned)
}

/// `new GooseDetector()`
#[must_use]
pub fn goose_detector(services: Arc<DetectionServices>, home: &str) -> AgentDetector {
    let parse_version = Arc::new(|raw: &str| parse_goose_version(raw));
    let fallback_paths =
        standard_unix_fallback_paths(&*services.files, services.platform, home, "goose");
    let config = AgentDetectorConfig {
        fallback_paths,
        supports_wsl_cli: true,
        ..AgentDetectorConfig::new("goose", parse_version)
    };
    AgentDetector::new(config, services)
}
