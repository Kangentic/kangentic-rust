//! `conversation-gone.ts`: proves that Claude can no longer resume a conversation. Claude deletes one after 30 days, and
//! a resume of it then only ends with "No conversation found".
//!
//! Anything short of a proof is a no, and the resume goes ahead.

use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::launch::claude_json_lock::claude_home_dir;
use kangentic_agent_claude::claude::transcript::transcript_locator::{
    ClaudeTranscriptLocator, ClaudeTranscriptQuery,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, SshCliPlace, host_path_for_target, is_plain_id_name,
};
use kangentic_agent_common::agent::host_files::HostCommandRequest;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_agent_launch::disk::{is_confirmed_missing, names_a_file_here};
use kangentic_agent_launch::folders::{list_project_folders, no_folder_holds};
use kangentic_shared_domain::js;
use kangentic_shared_types::{ConversationGoneAnswer, ConversationGoneRefusal};

/// What a `projects` folder says about one conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProjectsRoot {
    /// No folder in it holds the file.
    Empty,
    /// One does, or could not be looked into.
    MayHold,
    /// There is no such folder.
    Missing,
    Unreadable,
}

fn search_projects_root(machine: &Machine, projects_root: &str, file_name: &str) -> ProjectsRoot {
    let (disk, platform) = (&*machine.disk, machine.platform);
    match list_project_folders(disk, platform, projects_root) {
        Some(folders) if no_folder_holds(disk, platform, &folders, file_name) => {
            ProjectsRoot::Empty
        }
        Some(_) => ProjectsRoot::MayHold,
        None if is_confirmed_missing(disk, projects_root) => ProjectsRoot::Missing,
        None => ProjectsRoot::Unreadable,
    }
}

fn running_root(machine: &Machine) -> String {
    machine
        .platform
        .join(&[&claude_home_dir(machine), "projects"])
}

/// `proveClaudeConversationGone(params)`. The file has to be gone from where it was reported, from the home Claude runs
/// in now, from where the app itself would read it, and from every other project of the home it was reported in. It
/// blocks.
#[must_use]
pub fn prove_claude_conversation_gone(
    machine: &Machine,
    locator: &ClaudeTranscriptLocator,
    agent_session_id: &str,
    reported_paths: &[String],
    cwd: &str,
    place: Option<&CliPlace>,
) -> ConversationGoneAnswer {
    match refusal_of(
        machine,
        locator,
        agent_session_id,
        reported_paths,
        cwd,
        place,
    ) {
        None => ConversationGoneAnswer::Gone {
            gone: Default::default(),
        },
        Some(refused_by) => ConversationGoneAnswer::NotGone {
            gone: Default::default(),
            refused_by,
        },
    }
}

/// What the proof failed on, or `None` for a proof.
fn refusal_of(
    machine: &Machine,
    locator: &ClaudeTranscriptLocator,
    agent_session_id: &str,
    reported_paths: &[String],
    cwd: &str,
    place: Option<&CliPlace>,
) -> Option<ConversationGoneRefusal> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let file_name = format!("{agent_session_id}.jsonl");
    let mut reported = reported_paths
        .iter()
        .map(|path| host_path_for_target(path, place, platform));
    // A path of before a `/clear` names another conversation, and a relative one says nothing here.
    let reported =
        reported.find(|path| platform.is_absolute(path) && platform.basename(path) == file_name);
    let Some(reported) = reported.filter(|path| names_a_file_here(path, platform)) else {
        return Some(ConversationGoneRefusal::NoPath);
    };
    if !is_confirmed_missing(disk, &reported) {
        return Some(ConversationGoneRefusal::RecordedPath);
    }

    // `CLAUDE_CONFIG_DIR` of a distro is not known here, so its running home is not either.
    let running_root = place.is_none().then(|| running_root(machine));
    let in_running_home = running_root
        .as_deref()
        .map_or(ProjectsRoot::Missing, |root| {
            search_projects_root(machine, root, &file_name)
        });
    match in_running_home {
        ProjectsRoot::Unreadable => return Some(ConversationGoneRefusal::RootUnreadable),
        ProjectsRoot::MayHold => return Some(ConversationGoneRefusal::RunningHome),
        ProjectsRoot::Empty | ProjectsRoot::Missing => {}
    }

    // For one that is found nowhere, this is the path for `cwd`.
    let query = ClaudeTranscriptQuery::new(agent_session_id, cwd).in_place(place.cloned());
    if !is_confirmed_missing(disk, &locator.resolve(&query)) {
        return Some(ConversationGoneRefusal::OtherHome);
    }

    let reported_root = platform.dirname(&platform.dirname(&reported));
    let is_running_root =
        running_root.is_some_and(|root| is_same_path(&reported_root, &root, platform));
    let in_reported_root = if is_running_root {
        in_running_home
    } else {
        search_projects_root(machine, &reported_root, &file_name)
    };
    match in_reported_root {
        ProjectsRoot::Unreadable => Some(ConversationGoneRefusal::RootUnreadable),
        ProjectsRoot::MayHold => Some(ConversationGoneRefusal::OtherHome),
        ProjectsRoot::Missing if in_running_home != ProjectsRoot::Empty => {
            Some(ConversationGoneRefusal::NoRoot)
        }
        ProjectsRoot::Empty | ProjectsRoot::Missing => None,
    }
}

/// `claudeRunningHomeMayHold(agentSessionId, place)`: whether the home Claude runs in holds the conversation, or could
/// not be searched. `CLAUDE_CONFIG_DIR` moves that home away from where the app reads. It blocks.
#[must_use]
pub fn claude_running_home_may_hold(
    machine: &Machine,
    agent_session_id: &str,
    place: Option<&CliPlace>,
) -> bool {
    place.is_none()
        && matches!(
            search_projects_root(
                machine,
                &running_root(machine),
                &format!("{agent_session_id}.jsonl")
            ),
            ProjectsRoot::MayHold | ProjectsRoot::Unreadable
        )
}

const HOST_CONVERSATION_PROBE_TIMEOUT_MS: u64 = 15_000;

/// Looks for the file on the host: `$1` is the `projects` folder and `$2` the conversation. It says `KG:absent` only
/// when it looked into every folder.
const HOST_CONVERSATION_PROBE_SCRIPT: &str = r#"root=$1
id=$2
if [ -z "$root" ]; then echo KG:unknown; exit 0; fi
if [ ! -d "$root" ] || [ ! -r "$root" ] || [ ! -x "$root" ]; then echo KG:unknown; exit 0; fi
for folder in "$root"/*; do
  if [ ! -d "$folder" ]; then continue; fi
  if [ ! -r "$folder" ] || [ ! -x "$folder" ]; then echo KG:unknown; exit 0; fi
  if [ -e "$folder/$id.jsonl" ] || [ -L "$folder/$id.jsonl" ]; then echo KG:present; exit 0; fi
done
echo KG:absent"#;

/// The `projects` folder of a path the agent reported, when Claude wrote that path.
fn projects_root_of_host_path(path: &str, file_name: &str) -> Option<String> {
    let host = Platform::Linux;
    let climbs = path.split('/').any(|segment| matches!(segment, ".." | "."));
    if !path.starts_with('/') || host.basename(path) != file_name || climbs {
        return None;
    }
    let projects_root = host.dirname(&host.dirname(path));
    (host.basename(&projects_root) == "projects").then_some(projects_root)
}

/// `proveClaudeConversationGoneOnHost(params)`: the host looks itself, because what is here is only a copy. Without a
/// reported path there is no proof: the agent's `CLAUDE_CONFIG_DIR` may be one that no command sees.
pub async fn prove_claude_conversation_gone_on_host(
    agent_session_id: &str,
    reported_host_paths: &[String],
    place: &SshCliPlace,
) -> bool {
    let Some(files) = place
        .files
        .as_ref()
        .filter(|_| is_plain_id_name(agent_session_id))
    else {
        return false;
    };
    let file_name = format!("{agent_session_id}.jsonl");
    let mut roots = reported_host_paths
        .iter()
        .filter_map(|path| projects_root_of_host_path(path, &file_name));
    let Some(projects_root) = roots.next() else {
        return false;
    };
    let arguments = [
        "-c",
        HOST_CONVERSATION_PROBE_SCRIPT,
        "kangentic-claude-conversation",
        &projects_root,
        agent_session_id,
    ];
    let request = HostCommandRequest {
        file: "sh".to_owned(),
        args: arguments.map(str::to_owned).into(),
        cwd: None,
        env: None,
        stdin: None,
        stdin_close_after_reply_id: None,
        timeout_ms: HOST_CONVERSATION_PROBE_TIMEOUT_MS,
    };
    match files.0.run_command(request).await {
        Ok(result) => {
            let failed = result.error.is_some_and(|error| !error.is_empty()) || result.timed_out;
            !failed && result.code == Some(0) && js::trim(&result.stdout) == "KG:absent"
        }
        // A host that cannot be asked proves nothing.
        Err(_) => {
            tracing::warn!(
                "[SESSION_LIFECYCLE] Host conversation probe failed for {}: Error",
                js::first_units(agent_session_id, 8)
            );
            false
        }
    }
}
