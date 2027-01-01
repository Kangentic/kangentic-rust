//! `resume-transcript.ts`: two facts about a conversation Claude refused to resume, for the report. Neither may decide a
//! resume.

use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::background::background_sessions::{
    TURN_SCAN_HEAD_BYTES, records_hold_a_message,
};
use kangentic_agent_claude::claude::transcript::transcript_locator::ClaudeTranscriptLocator;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_shared_types::{
    ResumeTranscriptFacts, ResumeTranscriptFactsFolder, ResumeTranscriptFactsMessages,
};

/// `describeClaudeResumeTranscript(params)`: whether Claude looks in the folder of this file when it starts in `cwd`,
/// and whether the file holds a message. It blocks.
#[must_use]
pub fn describe_claude_resume_transcript(
    machine: &Machine,
    locator: &ClaudeTranscriptLocator,
    transcript_path: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> ResumeTranscriptFacts {
    ResumeTranscriptFacts {
        folder: folder_of(machine.platform, locator, transcript_path, cwd, place),
        messages: messages_in(machine, transcript_path),
    }
}

/// By the name of the folder, because an account's home has a `projects` folder of its own.
fn folder_of(
    platform: Platform,
    locator: &ClaudeTranscriptLocator,
    transcript_path: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> ResumeTranscriptFactsFolder {
    let folder = platform.dirname(transcript_path);
    if platform.basename(&platform.dirname(&folder)) != "projects" {
        return ResumeTranscriptFactsFolder::Unknown;
    }
    // Linux tells capital letters apart, and so does a distro.
    let comparable = |name: &str| match (place, platform) {
        (None, Platform::Windows | Platform::MacOs) => name.to_lowercase(),
        _ => name.to_owned(),
    };
    let name = comparable(platform.basename(&folder));
    let mut read = locator.resume_folder_names(cwd, place).into_iter();
    if read.any(|read| comparable(&read) == name) {
        ResumeTranscriptFactsFolder::Cwd
    } else {
        ResumeTranscriptFactsFolder::Other
    }
}

/// `no` takes the whole file. Past what is read here, there may be a message.
fn messages_in(machine: &Machine, transcript_path: &str) -> ResumeTranscriptFactsMessages {
    let limit = usize::try_from(TURN_SCAN_HEAD_BYTES).unwrap_or(usize::MAX);
    let Ok(head) = machine.disk.read_start(transcript_path, limit) else {
        return ResumeTranscriptFactsMessages::Unknown;
    };
    if records_hold_a_message(&String::from_utf8_lossy(&head)) {
        ResumeTranscriptFactsMessages::Yes
    } else if head.len() < limit {
        ResumeTranscriptFactsMessages::No
    } else {
        ResumeTranscriptFactsMessages::Unknown
    }
}
