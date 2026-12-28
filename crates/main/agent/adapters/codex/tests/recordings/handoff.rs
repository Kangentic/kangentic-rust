use kangentic_agent_aider::clean_aider_transcript;
use kangentic_agent_codex::codex::clean_codex_transcript;
use kangentic_agent_codex::handoff::*;
use kangentic_agent_common::js_regex::JsRegex;
use serde::Deserialize;

use crate::each_case;

#[test]
fn points_at_the_earlier_conversation() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Asked {
        source_agent: String,
        session_file_path: Option<String>,
        target_has_mcp_access: bool,
    }
    each_case("session-history-reference", |case| {
        let asked: Asked = case.argument(0);
        case.assert_returns(&build_session_history_reference(
            SessionHistoryReferenceOptions {
                source_agent: asked.source_agent,
                session_file_path: asked.session_file_path,
                target_has_mcp_access: asked.target_has_mcp_access,
            },
        ));
    });
}

#[test]
fn drops_the_furniture_of_a_terminal() {
    each_case("filter-noise-lines", |case| {
        let (lines, patterns): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        let patterns: Vec<JsRegex> = patterns
            .iter()
            .map(|source| JsRegex::new(source, ""))
            .collect();
        case.assert_returns(&filter_noise_lines(
            lines.iter().map(String::as_str),
            &patterns,
        ));
    });
    each_case("finalize-transcript", |case| {
        case.assert_returns(&finalize_transcript(&case.argument::<String>(0)));
    });
    each_case("clean-aider-transcript", |case| {
        case.assert_returns(&clean_aider_transcript(&case.argument::<String>(0)));
    });
    each_case("clean-codex-transcript", |case| {
        case.assert_returns(&clean_codex_transcript(&case.argument::<String>(0)));
    });
}

fn cleaners() -> TranscriptCleaners {
    TranscriptCleaners {
        claude: |_| Some("claude".to_owned()),
        gemini: |_| Some("gemini".to_owned()),
        qwen: |_| Some("qwen".to_owned()),
        kimi: |_| Some("kimi".to_owned()),
        droid: |_| Some("droid".to_owned()),
        opencode: |_| Some("opencode".to_owned()),
        grok: |_| Some("grok".to_owned()),
        antigravity: |_| Some("antigravity".to_owned()),
        goose: |_| Some("goose".to_owned()),
        kilo: |_| Some("kilo".to_owned()),
    }
}

#[test]
fn cleans_a_transcript_as_its_agent_does() {
    each_case("clean-transcript-for-handoff", |case| {
        let (text, agent): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&clean_transcript_for_handoff(&text, &agent, &cleaners()));
    });
    let others = [
        "claude",
        "gemini",
        "qwen",
        "kimi",
        "droid",
        "opencode",
        "grok",
        "antigravity",
        "goose",
        "kilo",
    ];
    for agent in others {
        let cleaned = clean_transcript_for_handoff("text", agent, &cleaners());
        assert_eq!(cleaned.as_deref(), Some(agent));
        assert_eq!(
            clean_transcript_for_handoff(" \n", agent, &cleaners()),
            None
        );
    }
}
