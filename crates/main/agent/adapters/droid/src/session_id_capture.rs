//! `session-id-capture.ts`: the files Droid keeps its conversations in, `~/.factory/sessions/<folder>/<id>.jsonl`.

use std::sync::LazyLock;
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_home_dir, cli_path_for_target};
use kangentic_agent_common::js_regex::JsRegex;

use super::transcript_parser::droid_transcript_file_path;
use crate::Machine;

const POLL: Duration = Duration::from_millis(500);
const LOCATE_ATTEMPTS: u32 = 10;
const CAPTURE_ATTEMPTS: u32 = 20;
/// How much older than the start a file may be, for clocks that differ.
const CLOCK_SKEW_MS: i64 = 30_000;

/// The name of a project's folder there. Droid keeps the capital letters.
#[must_use]
pub fn cwd_to_session_slug(cwd: &str) -> String {
    static SEPARATORS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"[:\\/]+", "g"));
    let slug = SEPARATORS.replace_all(cwd, "-");
    if slug.starts_with('-') {
        slug
    } else {
        format!("-{slug}")
    }
}

/// The folder of the conversations held in `cwd`.
#[must_use]
pub fn droid_sessions_dir_for_cwd(
    machine: &Machine,
    cwd: &str,
    place: Option<&CliPlace>,
) -> String {
    let slug = if place.is_some() {
        cwd_to_session_slug(&cli_path_for_target(cwd, place, machine.platform))
    } else {
        cwd_to_session_slug(cwd)
    };
    let home = cli_home_dir(place, &machine.home);
    machine.join(&[home, ".factory", "sessions", &slug])
}

/// The file of a conversation, which Droid writes some time after it started. It waits 5 seconds for it.
pub async fn locate_session_file(
    machine: &Machine,
    agent_session_id: &str,
    cwd: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    let file = droid_transcript_file_path(machine, agent_session_id, cwd, place);
    for _ in 0..LOCATE_ATTEMPTS {
        let looked_for = file.clone();
        if machine
            .blocking(move |machine| machine.disk.exists(&looked_for))
            .await
        {
            return Some(file);
        }
        tokio::time::sleep(POLL).await;
    }
    None
}

/// The id of the newest conversation in a folder that is not older than `floor_ns`.
fn newest_session_in(machine: &Machine, folder: &str, floor_ns: i128) -> Option<String> {
    static SESSION_FILE: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})\.jsonl$",
            "i",
        )
    });
    let mut newest: Option<(i128, String)> = None;
    for name in machine.names_in(folder).ok()? {
        let Some(id) = SESSION_FILE.group(&name, 1) else {
            continue;
        };
        // One that is gone by now is skipped.
        let Ok(stat) = machine.disk.stat(&machine.join(&[folder, &name])) else {
            continue;
        };
        let is_newer = newest
            .as_ref()
            .is_none_or(|(time, _)| stat.modified_ns > *time);
        if stat.modified_ns >= floor_ns && is_newer {
            newest = Some((stat.modified_ns, id.to_owned()));
        }
    }
    newest.map(|(_, id)| id)
}

/// The id of a conversation that was just started, for a Droid whose hooks say none. It waits 10 seconds for the file.
/// The files of a Droid on a host are only there, so nothing waits for those.
///
/// A limit kept from the original: of two that were started in one folder at about the same time, the newer one counts
/// for both.
pub async fn capture_session_id_from_filesystem(
    machine: &Machine,
    spawned_at_ms: i64,
    cwd: &str,
    place: Option<&CliPlace>,
) -> Option<String> {
    if place.is_some_and(CliPlace::is_ssh) {
        return None;
    }
    let floor_ns = i128::from(spawned_at_ms - CLOCK_SKEW_MS) * 1_000_000;
    let folder = droid_sessions_dir_for_cwd(machine, cwd, place);
    for _ in 0..CAPTURE_ATTEMPTS {
        let folder = folder.clone();
        let look = move |machine: &Machine| newest_session_in(machine, &folder, floor_ns);
        if let Some(id) = machine.blocking(look).await {
            return Some(id);
        }
        tokio::time::sleep(POLL).await;
    }
    None
}
