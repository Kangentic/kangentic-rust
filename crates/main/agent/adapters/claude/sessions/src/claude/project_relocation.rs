//! `project-relocation.ts`: takes Claude's data along when a project moves.
//!
//! Claude keeps two things under the path of a project: its conversations in `projects/<slug>/`, and an entry in
//! `.claude.json`. Each worktree has its own of both. Nothing is deleted, and one that fails leaves the data where it was.

use indexmap::IndexMap;
use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::launch::claude_json_lock::{
    ClaudeJsonLock, ClaudeJsonLockError, claude_home_dir, claude_json_path,
};
use kangentic_agent_claude::claude::physical_path::physical_path;
use kangentic_agent_claude::claude::transcript::transcript_parser::claude_project_slug;
use kangentic_agent_common::shared::paths::{replace_path_prefix, to_forward_slash};
use kangentic_agent_launch::folders::{
    RelocationPathPair, RewriteOptions, atomic_write_file_with_backup, collect_relocation_pairs,
    rename_or_merge_directory,
};
use kangentic_shared_domain::js;
use serde_json::{Map, Value};

use crate::{blocking, going_on};

const LOG_TAG: &str = "[CLAUDE_RELOCATE]";

/// `migrateClaudeProjectData(oldProjectPath, newProjectPath)`. A session of another project may still write its own copy
/// of `.claude.json` over this one later. Then Claude asks once more whether it may trust the project. A lock that stays
/// held leaves all of it out.
///
/// It goes on when its caller stops waiting.
///
/// # Errors
/// When the lock cannot be made at all.
pub async fn migrate_claude_project_data(
    machine: &Machine,
    lock: &ClaudeJsonLock,
    old_project_path: &str,
    new_project_path: &str,
) -> Result<(), ClaudeJsonLockError> {
    let as_given = RelocationPathPair {
        old_absolute: machine.platform.resolve(&[old_project_path]),
        new_absolute: machine.platform.resolve(&[new_project_path]),
    };
    let reader = machine.clone();
    let moves = move || {
        let physical = RelocationPathPair {
            old_absolute: physical_path(&reader, &as_given.old_absolute),
            new_absolute: physical_path(&reader, &as_given.new_absolute),
        };
        // Claude keeps both under where links lead to, and the first pair that fits an entry takes it.
        if physical == as_given {
            vec![as_given]
        } else {
            vec![physical, as_given]
        }
    };
    let moves = blocking(moves).await;
    let machine = machine.clone();
    let migrate = move || {
        let known_folders = read_project_folders(&machine);
        for pair in &moves {
            migrate_transcript_directories(&machine, pair, &known_folders);
        }
        rewrite_claude_json(&machine, &moves);
    };
    let lock = lock.clone();
    let migrated = going_on(async move { lock.with_lock(None, blocking(migrate)).await });
    match migrated.await {
        Err(error) if error.is_timeout() => {
            tracing::warn!("{LOG_TAG} Skipping the ~/.claude.json migration; {error}");
            Ok(())
        }
        other => other,
    }
}

fn read_claude_json(machine: &Machine) -> Option<Map<String, Value>> {
    let raw = machine
        .disk
        .read_text(&claude_json_path(machine, None))
        .ok()?;
    serde_json::from_str(&raw).ok()
}

/// The folders `.claude.json` knows. Some are worktrees that are gone and whose conversations are not.
fn read_project_folders(machine: &Machine) -> Vec<String> {
    match read_claude_json(machine).and_then(|mut data| data.remove("projects")) {
        Some(Value::Object(projects)) => projects.into_iter().map(|(folder, _)| folder).collect(),
        _ => Vec::new(),
    }
}

/// Moves the conversations of a project and its worktrees. Those of a folder that already has some are added to them.
fn migrate_transcript_directories(
    machine: &Machine,
    pair: &RelocationPathPair,
    known_folders: &[String],
) {
    let (disk, platform) = (&*machine.disk, machine.platform);
    let home = claude_home_dir(machine);
    let folder_of = |cwd: &str| platform.join(&[&home, "projects", &claude_project_slug(cwd)]);
    let (old, new) = (&pair.old_absolute, &pair.new_absolute);
    for pair in collect_relocation_pairs(disk, platform, old, new, known_folders) {
        // A long path is cut and ends in a hash, and that depends on which slash Claude saw.
        let old = &pair.old_absolute;
        let sources = [folder_of(old), folder_of(&to_forward_slash(old))];
        let Some(source) = sources.iter().find(|folder| disk.exists(folder)) else {
            continue;
        };
        let target = folder_of(&pair.new_absolute);
        if let Err(error) = rename_or_merge_directory(disk, platform, source, &target) {
            tracing::warn!("{LOG_TAG} Failed to migrate transcripts for {old}: {error}");
        }
    }
}

/// Gives each entry of the project its new path, with `/`. An entry that is already there stays, and the old one goes.
fn rewrite_claude_json(machine: &Machine, moves: &[RelocationPathPair]) {
    let Some(mut data) = read_claude_json(machine) else {
        return;
    };
    let Some(Value::Object(projects)) = data.get_mut("projects") else {
        return;
    };
    let new_path_of = |folder: &str| {
        let mut moved = moves.iter().filter_map(|pair| {
            replace_path_prefix(
                folder,
                &pair.old_absolute,
                &pair.new_absolute,
                machine.platform,
            )
        });
        moved
            .find(|path| !path.is_empty())
            .map(|path| to_forward_slash(&path))
    };
    let folders = projects.keys();
    let rewrites: IndexMap<String, String> = folders
        .filter_map(|folder| Some((folder.clone(), new_path_of(folder)?)))
        .collect();
    if rewrites.is_empty() {
        return;
    }
    let mut rebuilt = Map::new();
    for (folder, value) in &*projects {
        match rewrites.get(folder) {
            Some(target) if projects.contains_key(target) || rebuilt.contains_key(target) => {}
            Some(target) => {
                rebuilt.insert(target.clone(), value.clone());
            }
            None => {
                rebuilt
                    .entry(folder.clone())
                    .or_insert_with(|| value.clone());
            }
        }
    }
    *projects = rebuilt;
    let options = RewriteOptions {
        log_tag: LOG_TAG,
        ..RewriteOptions::default()
    };
    let text = js::stringify_pretty(&Value::Object(data));
    atomic_write_file_with_backup(
        &*machine.disk,
        &claude_json_path(machine, None),
        &text,
        options,
    );
}
