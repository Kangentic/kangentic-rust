use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, host_path_for_target};
use kangentic_agent_common::files::Files;

use crate::disk::blocking;

/// What is known of a run's conversation.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunTranscriptInput<'a> {
    /// The path the agent reported.
    pub transcript_path: Option<&'a str>,
    pub agent_session_id: Option<&'a str>,
    pub cwd: Option<&'a str>,
    /// Where the agent ran when that is not this computer.
    pub place: Option<&'a CliPlace>,
}

/// The conversation file of a run: the reported one when it is there, else what `locate` finds by the id of the
/// session and its folder. The report comes first because an agent that starts another conversation reports the
/// new file before its session has the new id. Without anything to locate by it is the reported path, there or
/// not.
pub async fn resolve_run_transcript_path<Located: Future<Output = Option<String>>>(
    files: &Arc<impl Files + ?Sized + 'static>,
    platform: Platform,
    input: RunTranscriptInput<'_>,
    locate: impl FnOnce(&str, &str, Option<&CliPlace>) -> Located,
) -> Option<String> {
    let given = |text: Option<&'_ str>| text.filter(|text| !text.is_empty()).map(str::to_owned);
    let reported = given(input.transcript_path)
        .map(|path| host_path_for_target(&path, input.place, platform))
        .filter(|path| !path.is_empty());
    if let Some(path) = reported.clone().filter(|path| platform.is_absolute(path))
        && blocking(files, move |files| files.exists(&path)).await
    {
        return reported;
    }
    match (given(input.agent_session_id), given(input.cwd)) {
        (Some(agent_session_id), Some(cwd)) => locate(&agent_session_id, &cwd, input.place).await,
        _ => reported,
    }
}
