//! `transcript-carry.ts`: a conversation that only `~/.claude` has, copied into the home its resume reads.
//!
//! The home of every account leads to the conversations of the default one. That is the folder `CLAUDE_CONFIG_DIR`
//! names, when the user has it. A conversation from before they set it is in `~/.claude`, where Claude does not look
//! any more.

use std::io;

use kangentic_agent_common::files::EntryKind;
use kangentic_agent_common::shared::paths::is_same_path;
use kangentic_agent_launch::accounts::ConversationCarryInput;

use crate::Machine;

use super::home_transcript::{find_transcript_in_home, is_plain_name};
use crate::claude::launch::claude_json_lock::builtin_claude_home_dir;
use crate::claude::plan::plan_carry::carry_claude_plan_files;

/// `renameWithRetry(from, to)` of `directory-move.ts`, which another crate brings. It tries again while Windows holds
/// a file that was just written, and may block for as long as that takes.
pub type RenameWithRetry<'a> = &'a (dyn Fn(&str, &str) -> io::Result<()> + Send + Sync);

/// Copies what is missing and leaves the source as it is. The conversation's own folder goes first and its file last,
/// by a rename, so a file in the home is always whole.
///
/// # Errors
/// When a file cannot be copied.
pub fn carry_claude_transcript(
    machine: &Machine,
    input: &ConversationCarryInput,
    rename_with_retry: RenameWithRetry<'_>,
) -> io::Result<()> {
    let (disk, platform, id) = (&*machine.disk, machine.platform, &input.agent_session_id);
    let builtin_home = builtin_claude_home_dir(machine);
    if !is_plain_name(id) || is_same_path(&builtin_home, &input.default_home, platform) {
        return Ok(());
    }
    if find_transcript_in_home(machine, &input.default_home, &input.cwd, id).is_some() {
        return Ok(());
    }
    let Some(source) = find_transcript_in_home(machine, &builtin_home, &input.cwd, id) else {
        return Ok(());
    };
    let source_parent = platform.dirname(&source);
    let project = platform.basename(&source_parent);
    let target_folder = machine.join(&[&input.default_home, "projects", project]);
    disk.create_directories(&target_folder)?;
    let source_folder = machine.join(&[&source_parent, id]);
    if disk
        .stat(&source_folder)
        .is_ok_and(|stat| stat.kind == EntryKind::Directory)
    {
        copy_what_is_missing(
            machine,
            &source_folder,
            &machine.join(&[&target_folder, id]),
        )?;
    }
    let partial = machine.join(&[
        &target_folder,
        &format!("{id}.{}.partial", uuid::Uuid::new_v4()),
    ]);
    let target = machine.join(&[&target_folder, platform.basename(&source)]);
    let carried = disk
        .copy(&source, &partial)
        .and_then(|()| rename_with_retry(&partial, &target));
    if carried.is_err() {
        // The copy's own failure is what the caller hears about, and Claude never reads a file of this name.
        let _ = disk.remove_file(&partial);
    }
    carried
}

/// `fs.cp(from, to, { recursive: true, force: false })`. A file that is there stays as it is.
///
/// The original makes a link for a link. Here the file it leads to is copied, and a link to a folder is left out.
/// Claude puts neither into a conversation's folder.
fn copy_what_is_missing(machine: &Machine, from: &str, to: &str) -> io::Result<()> {
    let disk = &*machine.disk;
    disk.create_directories(to)?;
    for (name, kind) in disk.entries_in(from)? {
        let (from, to) = (machine.join(&[from, &name]), machine.join(&[to, &name]));
        if kind == EntryKind::Directory {
            copy_what_is_missing(machine, &from, &to)?;
        } else if disk.stat(&from)?.kind == EntryKind::File {
            match disk.copy_new(&from, &to) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                copied => copied?,
            }
        }
    }
    Ok(())
}

/// What Claude needs before a resume in another home: the conversation, and then its plan, whose name is in the
/// conversation.
///
/// # Errors
/// When a file cannot be copied.
pub fn carry_claude_conversation(
    machine: &Machine,
    input: &ConversationCarryInput,
    rename_with_retry: RenameWithRetry<'_>,
) -> io::Result<()> {
    carry_claude_transcript(machine, input, rename_with_retry)?;
    carry_claude_plan_files(machine, input)
}
