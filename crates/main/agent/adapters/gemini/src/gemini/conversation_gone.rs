//! `conversation-gone.ts`: whether a chat was deleted, which only a look at every project's folder proves.

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, host_path_for_target};
use kangentic_agent_common::files::{is_not_a_directory, is_not_found};
use kangentic_agent_launch::disk::is_confirmed_missing;

use super::session_history::ChatFileName;
use super::transcript::locate_gemini_transcript_file;
use crate::Machine;
use crate::disk::folders_and_links_in;

/// `proveGeminiConversationGone({ agentSessionId, reportedPaths, cwd, place })`. False whenever something could not
/// be read.
#[must_use]
pub fn prove_gemini_conversation_gone(
    machine: &Machine,
    agent_session_id: &str,
    reported_paths: &[String],
    cwd: &str,
    place: Option<&CliPlace>,
) -> bool {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let file_name = ChatFileName::of(agent_session_id);
    let reported = reported_paths.iter().find_map(|path| {
        let path = host_path_for_target(path, place, platform);
        let is_chat_file =
            platform.is_absolute(&path) && file_name.is_match(platform.basename(&path));
        let tmp_root = is_chat_file.then(|| tmp_root_of(&path, platform))??;
        Some((path, tmp_root))
    });
    let Some((chat_file, tmp_root)) = reported else {
        return false;
    };
    if !is_confirmed_missing(disk, &chat_file)
        || locate_gemini_transcript_file(machine, agent_session_id, cwd, place).is_some()
    {
        return false;
    }
    let holds_no_chat = |project: &String| {
        let chats = platform.join(&[&tmp_root, project, "chats"]);
        match disk.names_in(&chats) {
            Ok(names) => !names.iter().any(|name| file_name.is_match(name)),
            Err(error) => is_not_found(&error) || is_not_a_directory(&error),
        }
    };
    folders_and_links_in(disk, platform, &tmp_root)
        .is_ok_and(|projects| projects.iter().all(holds_no_chat))
}

/// `tmpRootOfChatFile(chatFile)`: the `tmp` of `tmp/<project>/chats/<file>`.
fn tmp_root_of(chat_file: &str, platform: Platform) -> Option<String> {
    let chats = platform.dirname(chat_file);
    let tmp_root = platform.dirname(&platform.dirname(&chats));
    (platform.basename(&chats) == "chats" && platform.basename(&tmp_root) == "tmp")
        .then_some(tmp_root)
}
