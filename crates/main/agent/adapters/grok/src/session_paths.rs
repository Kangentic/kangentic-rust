//! `session-paths.ts`: where Grok keeps its files, as this computer reaches them.

use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, cli_path_for_target, host_path_for_target, place_from_stored,
};
use kangentic_agent_common::shared::child_env::variable;
use kangentic_agent_cursor::cursor_project_slug;
use kangentic_shared_domain::js;
use kangentic_shared_types::StoredCliTarget;

use crate::disk::names_in;
use crate::{Machine, blocking};

const HOME_VARIABLE: &str = "GROK_HOME";
const LOOK_AGAIN: Duration = Duration::from_millis(500);
const LOCATE_ATTEMPTS: u32 = 120;
/// From this look on, every tenth one asks the folders of other projects too.
const SCAN_EVERY: u32 = 10;

/// `grokHomeDir(place)`
#[must_use]
pub fn grok_home_directory(machine: &Machine, place: Option<&CliPlace>) -> String {
    let platform = machine.platform;
    match place {
        Some(CliPlace::Ssh(host)) => platform.join(&[&host.local_home, ".grok"]),
        Some(CliPlace::Wsl(distro)) => {
            let set = distro
                .facts
                .env
                .get(HOME_VARIABLE)
                .map(|home| js::trim(home));
            match set.filter(|home| home.starts_with('/')) {
                Some(home) => host_path_for_target(home, place, platform),
                None => platform.join(&[&distro.facts.home_unc, ".grok"]),
            }
        }
        None => {
            let environment = (machine.environment)();
            // Kept from the original: taken as it is, spaces around it included, where that of a distro is trimmed.
            let set = variable(&environment, HOME_VARIABLE, platform);
            match set.filter(|home| !js::trim(home).is_empty()) {
                Some(home) => home.to_owned(),
                None => platform.join(&[&machine.home, ".grok"]),
            }
        }
    }
}

/// A folder as the CLI sees it.
fn seen_by_cli(machine: &Machine, folder: &str, place: Option<&CliPlace>) -> String {
    match place {
        Some(_) => cli_path_for_target(folder, place, machine.platform),
        None => folder.to_owned(),
    }
}

/// `cwdToSessionsDirName(cwd, place)`: how Grok names a project's folder of sessions.
#[must_use]
pub fn grok_sessions_directory_name(
    machine: &Machine,
    cwd: &str,
    place: Option<&CliPlace>,
) -> String {
    js::encode_uri_component(&seen_by_cli(machine, cwd, place))
}

/// `grokSessionDir(cwd, agentSessionId, place)`
#[must_use]
pub fn grok_session_directory(
    machine: &Machine,
    cwd: &str,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> String {
    machine.platform.join(&[
        &grok_home_directory(machine, place),
        "sessions",
        &grok_sessions_directory_name(machine, cwd, place),
        agent_session_id,
    ])
}

/// `grokUpdatesJsonlPath(cwd, agentSessionId, place)`: what a session did, as it did it.
#[must_use]
pub fn grok_updates_path(
    machine: &Machine,
    cwd: &str,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> String {
    let session = grok_session_directory(machine, cwd, agent_session_id, place);
    machine.platform.join(&[&session, "updates.jsonl"])
}

/// `grokChatHistoryPath(cwd, agentSessionId, place)`: the conversation, as older versions keep it.
#[must_use]
pub fn grok_chat_history_path(
    machine: &Machine,
    cwd: &str,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> String {
    let session = grok_session_directory(machine, cwd, agent_session_id, place);
    machine.platform.join(&[&session, "chat_history.jsonl"])
}

/// `grokAgentHostTranscriptPath(cwd, agentSessionId, place)`: the conversation, as newer versions keep it.
#[must_use]
pub fn grok_agent_host_transcript_path(
    machine: &Machine,
    cwd: &str,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> String {
    machine.platform.join(&[
        &grok_home_directory(machine, place),
        "agent-host",
        "projects",
        &cursor_project_slug(&seen_by_cli(machine, cwd, place)),
        "agent-transcripts",
        agent_session_id,
        &format!("{agent_session_id}.jsonl"),
    ])
}

/// `grokAgentHostUsageJsonPath(agentSessionId, place)`
#[must_use]
pub fn grok_agent_host_usage_path(
    machine: &Machine,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> String {
    machine.platform.join(&[
        &grok_home_directory(machine, place),
        "agent-host",
        "sessions",
        agent_session_id,
        "usage.json",
    ])
}

/// `locateGrokTranscriptFile(cwd, agentSessionId, place)`: the file of the conversation, when there is one.
#[must_use]
pub fn locate_grok_transcript_file(
    machine: &Machine,
    cwd: &str,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    [grok_agent_host_transcript_path, grok_chat_history_path]
        .map(|path_of| path_of(machine, cwd, agent_session_id, place))
        .into_iter()
        .find(|path| machine.disk.exists(path))
}

/// `grokTranscriptReadPath(cwd, agentSessionId, place)`: the file to read, which may not be there.
#[must_use]
pub fn grok_transcript_read_path(
    machine: &Machine,
    cwd: &str,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> String {
    locate_grok_transcript_file(machine, cwd, agent_session_id, place)
        .unwrap_or_else(|| grok_chat_history_path(machine, cwd, agent_session_id, place))
}

/// `locateGrokUpdatesFile(options)`: waits up to a minute for a session's file. `max_attempts` is 120 when `None`.
pub async fn locate_grok_updates_file(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    cli_target: Option<&StoredCliTarget>,
    max_attempts: Option<u32>,
) -> Option<String> {
    let place = cli_target.and_then(place_from_stored);
    if place.as_ref().is_some_and(CliPlace::is_ssh) {
        return None;
    }
    let expected = grok_updates_path(machine, cwd, agent_session_id, place.as_ref());
    let look = |expected: Option<String>, scans: bool| {
        let (machine, id, place) = (machine.clone(), agent_session_id.to_owned(), place.clone());
        blocking(move || {
            let expected = expected.filter(|path| machine.disk.exists(path));
            let scan = || find_session_across_projects(&machine, &id, place.as_ref());
            expected.or_else(|| scans.then(scan).flatten())
        })
    };
    for attempt in 0..max_attempts.unwrap_or(LOCATE_ATTEMPTS) {
        let scans = attempt >= SCAN_EVERY && attempt % SCAN_EVERY == 0;
        if let Some(found) = look(Some(expected.clone()), scans).await {
            return Some(found);
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
    look(None, true).await
}

/// `findSessionDirAcrossCwds(agentSessionId, place)`
fn find_session_across_projects(
    machine: &Machine,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    let platform = machine.platform;
    let sessions = platform.join(&[&grok_home_directory(machine, place), "sessions"]);
    let projects = names_in(&*machine.disk, platform, &sessions).ok()?;
    projects
        .iter()
        .map(|project| platform.join(&[&sessions, project, agent_session_id, "updates.jsonl"]))
        .find(|path| machine.disk.exists(path))
}
