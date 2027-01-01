//! `transcript-cleanup.ts`: taking an agent's own screen furniture out of what its terminal showed.

use kangentic_agent_aider::transcript_cleanup::clean_aider_transcript;
use kangentic_agent_common::agent::prompt::handoff::finalize_transcript;
use kangentic_shared_domain::js;

use crate::codex::transcript_cleanup::clean_codex_transcript;

/// Cleans what one agent's terminal showed. `None` when nothing is left.
pub type CleanTranscript = fn(&str) -> Option<String>;

/// The cleanup of every agent another crate ports.
#[derive(Debug, Clone, Copy)]
pub struct TranscriptCleaners {
    pub claude: CleanTranscript,
    pub gemini: CleanTranscript,
    pub qwen: CleanTranscript,
    pub kimi: CleanTranscript,
    pub droid: CleanTranscript,
    pub opencode: CleanTranscript,
    pub grok: CleanTranscript,
    pub antigravity: CleanTranscript,
    pub goose: CleanTranscript,
    pub kilo: CleanTranscript,
}

/// `cleanTranscriptForHandoff(rawTranscript, sourceAgent)`. An agent with no cleanup of its own is only tidied.
#[must_use]
pub fn clean_transcript_for_handoff(
    raw_transcript: &str,
    source_agent: &str,
    cleaners: &TranscriptCleaners,
) -> Option<String> {
    if js::trim(raw_transcript).is_empty() {
        return None;
    }
    let clean = match source_agent {
        "claude" => cleaners.claude,
        "gemini" => cleaners.gemini,
        "qwen" => cleaners.qwen,
        "codex" => clean_codex_transcript,
        "aider" => clean_aider_transcript,
        "kimi" => cleaners.kimi,
        "droid" => cleaners.droid,
        "opencode" => cleaners.opencode,
        "grok" => cleaners.grok,
        "antigravity" => cleaners.antigravity,
        "goose" => cleaners.goose,
        "kilo" => cleaners.kilo,
        _ => finalize_transcript,
    };
    clean(raw_transcript)
}
