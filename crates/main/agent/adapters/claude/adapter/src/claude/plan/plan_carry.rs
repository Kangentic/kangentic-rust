//! `plan-carry.ts`: a conversation's plan, copied into the home its resume runs on.
//!
//! Claude writes no plan through a link, so each account has its own `plans` folder. A plan has the name Claude gave the
//! conversation, its slug, and Claude looks for it only in the home it runs on.

use std::io;

use indexmap::IndexMap;
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_agent_launch::accounts::ConversationCarryInput;

use crate::Machine;
use crate::json;

use crate::claude::transcript::home_transcript::{find_transcript_in_home, is_plain_name};

/// How much of a conversation's end is read for the slug, first and at most. Only messages have it, and a record between
/// two of them can be long.
const TAIL_WINDOWS: [u64; 2] = [256 * 1024, 4 * 1024 * 1024];

/// The slug a line has itself. A tool call in it can have a `slug` too.
fn slug_of_line(line: &str) -> Option<String> {
    if !line.contains("\"slug\"") {
        return None;
    }
    let record = json::parse_record(line)?;
    json::text(&record, "slug").map(str::to_owned)
}

/// The conversation's slug, from its last message. `None` when it has none, or one that is no name for a file.
#[must_use]
pub fn read_transcript_slug(machine: &Machine, transcript_path: &str) -> Option<String> {
    let file = machine.disk.open(transcript_path).ok()?;
    let size = file.size().ok()?;
    for window in TAIL_WINDOWS {
        let length = size.min(window);
        let bytes = file
            .read_at(size - length, usize::try_from(length).ok()?)
            .ok()?;
        let text = String::from_utf8_lossy(&bytes);
        // A part that starts in the middle of the file starts in the middle of a line.
        let cut_lines = usize::from(length < size);
        let lines: Vec<&str> = text.split('\n').skip(cut_lines).collect();
        if let Some(slug) = lines.into_iter().rev().find_map(slug_of_line) {
            return Some(slug).filter(|slug| is_plain_name(slug));
        }
        if length == size {
            break;
        }
    }
    None
}

/// The conversation's plan, or one of an agent it started.
fn is_plan_file_of(slug: &str, file_name: &str) -> bool {
    file_name.strip_suffix(".md").is_some_and(|name| {
        name == slug
            || name
                .strip_prefix(slug)
                .is_some_and(|rest| rest.starts_with("-agent-"))
    })
}

/// Copies the newest of the conversation's plans into `to_home`.
///
/// In an account's folder a copy takes the place of an older one. In the default home only a missing one is added,
/// because the app never writes over what is there. A copy keeps the time of its source, so the newest stays the newest.
///
/// # Errors
/// When a plan cannot be copied.
pub fn carry_claude_plan_files(
    machine: &Machine,
    input: &ConversationCarryInput,
) -> io::Result<()> {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let is_target = |home: &str| is_same_path(home, &input.to_home, platform);
    // With one login there is nowhere to copy from, and the conversation is not read for nothing.
    if !is_plain_name(&input.agent_session_id) || input.homes.iter().all(|home| is_target(home)) {
        return Ok(());
    }
    let transcript = find_transcript_in_home(
        machine,
        &input.default_home,
        &input.cwd,
        &input.agent_session_id,
    );
    let Some(slug) = transcript.and_then(|path| read_transcript_slug(machine, &path)) else {
        return Ok(());
    };
    let mut newest: IndexMap<String, (i128, String)> = IndexMap::new();
    for home in input.homes.iter().filter(|home| !is_target(home)) {
        let plans = machine.join(&[home, "plans"]);
        let names = machine.names_in(&plans).unwrap_or_default().into_iter();
        for name in names.filter(|name| is_plan_file_of(&slug, name)) {
            let path = machine.join(&[&plans, &name]);
            // It can be gone since the folder was read.
            let Some(stat) = disk
                .stat(&path)
                .ok()
                .filter(|stat| stat.kind == EntryKind::File)
            else {
                continue;
            };
            let is_newer = newest
                .get(&name)
                .is_none_or(|(modified_ns, _)| stat.modified_ns > *modified_ns);
            if is_newer {
                newest.insert(name, (stat.modified_ns, path));
            }
        }
    }
    if newest.is_empty() {
        return Ok(());
    }
    let target_folder = machine.join(&[&input.to_home, "plans"]);
    let into_default_home = is_target(&input.default_home);
    disk.create_directories(&target_folder)?;
    for (name, (modified_ns, source)) in newest {
        let target = machine.join(&[&target_folder, &name]);
        let is_kept = |there_ns| into_default_home || there_ns >= modified_ns;
        if disk
            .stat(&target)
            .is_ok_and(|stat| is_kept(stat.modified_ns))
        {
            continue;
        }
        let copied = if into_default_home {
            disk.copy_new(&source, &target)
        } else {
            disk.copy(&source, &target)
        };
        match copied.and_then(|()| disk.copy_times(&source, &target)) {
            // Another resume wrote it a moment ago.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            carried => carried?,
        }
    }
    Ok(())
}
