//! Where Copilot keeps a session: in the config folder it was started with, which the app makes for each launch.

use kangentic_agent_adapters_shared::gemini_grok::disk::remove_tree_when_free;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::js;

use super::home::copilot_home_directory;
use crate::Machine;
use crate::folders::{copy_tree, folder_names, rename_when_free};
use crate::machine::modified_ms;
use crate::text::filled;

/// The config folder of a launch, in its session folder.
pub const SESSION_CONFIG_DIR_NAME: &str = "copilot-config";
const SESSION_STATE_DIR_NAME: &str = "session-state";
const EVENTS_FILE_NAME: &str = "events.jsonl";

pub(super) fn session_state_root(config_home: &str, platform: Platform) -> String {
    platform.join(&[config_home, SESSION_STATE_DIR_NAME])
}

/// Whether the id can name a folder, and leads nowhere else.
#[must_use]
pub fn is_session_folder_name(session_id: &str, platform: Platform) -> bool {
    !matches!(session_id, "" | "." | "..") && platform.basename(session_id) == session_id
}

pub(super) fn session_state_dir(config_home: &str, session_id: &str, platform: Platform) -> String {
    platform.join(&[&session_state_root(config_home, platform), session_id])
}

pub(super) fn session_events_file(
    config_home: &str,
    session_id: &str,
    platform: Platform,
) -> String {
    platform.join(&[
        &session_state_dir(config_home, session_id, platform),
        EVENTS_FILE_NAME,
    ])
}

struct SessionFolder {
    folder: String,
    changed_ms: f64,
    has_events: bool,
}

/// Those with a conversation first, and of these the one that changed last.
fn rank_session_folders(mut found: Vec<SessionFolder>) -> Vec<String> {
    found.sort_by(|first, second| {
        let by_events = second.has_events.cmp(&first.has_events);
        by_events.then_with(|| second.changed_ms.total_cmp(&first.changed_ms))
    });
    found.into_iter().map(|entry| entry.folder).collect()
}

fn stat_session_folder(
    disk: &dyn Disk,
    platform: Platform,
    folder: String,
) -> Option<SessionFolder> {
    let own = disk.stat(&folder).ok()?;
    let events = disk.stat(&platform.join(&[&folder, EVENTS_FILE_NAME])).ok();
    Some(SessionFolder {
        folder,
        changed_ms: modified_ms(events.as_ref().unwrap_or(&own)),
        has_events: events.is_some(),
    })
}

/// `kangenticConfigHomes(sessionsDir)`: the config folder of every launch in `.kangentic/sessions`. None for a
/// folder of another name.
pub(super) fn kangentic_config_homes(
    disk: &dyn Disk,
    platform: Platform,
    sessions_directory: &str,
) -> Vec<String> {
    let parent = platform.dirname(sessions_directory);
    if platform.basename(sessions_directory) != "sessions"
        || platform.basename(&parent) != ".kangentic"
    {
        return Vec::new();
    }
    let records = folder_names(disk, platform, sessions_directory).into_iter();
    records
        .map(|record| platform.join(&[sessions_directory, &record, SESSION_CONFIG_DIR_NAME]))
        .collect()
}

/// `kangenticSessionFolders(sessionsDir, sessionId, excludeConfigHome)`: every folder the launches of a project
/// keep for a session, the one to go on with first.
#[must_use]
pub fn kangentic_session_folders(
    disk: &dyn Disk,
    platform: Platform,
    sessions_directory: &str,
    session_id: &str,
    exclude_config_home: Option<&str>,
) -> Vec<String> {
    let excluded = filled(exclude_config_home).map(|home| platform.resolve(&[home]));
    let homes = kangentic_config_homes(disk, platform, sessions_directory).into_iter();
    let others = homes.filter(|home| excluded.as_ref() != Some(&platform.resolve(&[home])));
    let found = others.filter_map(|home| {
        stat_session_folder(
            disk,
            platform,
            session_state_dir(&home, session_id, platform),
        )
    });
    rank_session_folders(found.collect())
}

pub(super) fn project_sessions_dir(cwd: &str, platform: Platform) -> String {
    platform.join(&[resolve_project_root(cwd), ".kangentic", "sessions"])
}

/// `seedResumedSessionState(options)`: copies what Copilot keeps for a session into the config folder of the launch
/// that resumes it. A copy that fails is only logged, and the session then starts empty.
pub fn seed_resumed_session_state(
    machine: &Machine,
    config_home: &str,
    session_id: &str,
    sessions_directory: &str,
    place: Option<&CliPlace>,
) {
    let (disk, platform) = (&*machine.disk, machine.platform);
    if !is_session_folder_name(session_id, platform) {
        return;
    }
    let target = session_state_dir(config_home, session_id, platform);
    if disk.exists(&target) {
        return;
    }
    let of_launches = kangentic_session_folders(
        disk,
        platform,
        sessions_directory,
        session_id,
        Some(config_home),
    );
    let source = of_launches.into_iter().next().or_else(|| {
        let own = session_state_dir(
            &copilot_home_directory(machine, place),
            session_id,
            platform,
        );
        disk.exists(&own).then_some(own)
    });
    let Some(source) = source else {
        return;
    };
    let staging = platform.join(&[config_home, &format!(".seeding-{}", uuid::Uuid::new_v4())]);
    let copied = disk
        .create_directories(&platform.dirname(&target))
        .and_then(|()| copy_tree(disk, platform, &source, &staging))
        .and_then(|()| rename_when_free(disk, platform, &staging, &target));
    let short_id = js::first_units(session_id, 8);
    if let Err(error) = copied {
        remove_tree_when_free(disk, &staging);
        tracing::warn!(
            "[copilot] could not bring session {short_id} into its new config home; it resumes empty: {error}"
        );
        return;
    }
    // The newest conversation wins the next time, and this one is the newest now.
    let events = platform.join(&[&target, EVENTS_FILE_NAME]);
    if disk.exists(&events)
        && let Err(error) = machine
            .file_times
            .set_changed_ms(&events, machine.clock.now_ms())
    {
        tracing::warn!(
            "[copilot] brought session {short_id} into its new config home but could not restamp its event log: {error}"
        );
    }
}

/// `locateCopilotEventsFile(agentSessionId, cwd, place, reportedPath)`: the file with a session's conversation.
#[must_use]
pub fn locate_copilot_events_file(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
    reported_path: Option<&str>,
) -> Option<String> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    if let Some(reported) = filled(reported_path).filter(|path| disk.exists(path)) {
        return Some(reported.to_owned());
    }
    if !is_session_folder_name(agent_session_id, platform) {
        return None;
    }
    let homes =
        kangentic_config_homes(disk, platform, &project_sessions_dir(cwd, platform)).into_iter();
    let found = homes.filter_map(|home| {
        let folder = session_state_dir(&home, agent_session_id, platform);
        stat_session_folder(disk, platform, folder).filter(|entry| entry.has_events)
    });
    if let Some(newest) = rank_session_folders(found.collect()).first() {
        return Some(platform.join(&[newest, EVENTS_FILE_NAME]));
    }
    let own = session_events_file(
        &copilot_home_directory(machine, place),
        agent_session_id,
        platform,
    );
    disk.exists(&own).then_some(own)
}
