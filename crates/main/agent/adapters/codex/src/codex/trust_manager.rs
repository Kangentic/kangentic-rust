//! `trust-manager.ts`: Codex's trust in the folder of a session, written before the session starts.
//!
//! Without it Codex asks first, and holds the prompt it was given. It reads its trust before the `-c` values, so
//! only the user's own `config.toml` can answer. What the user or Codex wrote there is never changed.

use std::collections::HashSet;

use indexmap::IndexSet;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_path_for_target};
use kangentic_agent_launch::folders::{
    RewriteOptions, atomic_write_file_with_backup, folder_exists, gone_kangentic_made_folders,
    is_kangentic_made_folder, still_gone,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::SpawnFolderTrust;

use super::config_toml::{
    CodexConfig, ConfigPaths, config_toml_path, normalize_for_compare, parse_header_line,
    read_trust_level, strip_long_path_prefix,
};
use crate::Machine;
use crate::shared::js_regex;

const fn paths_of(machine: &Machine, place: Option<&CliPlace>) -> ConfigPaths {
    match place {
        Some(CliPlace::Ssh(_)) => ConfigPaths::Host,
        _ => ConfigPaths::Local(machine.platform),
    }
}

/// A folder of this computer, as the CLI sees it.
fn seen_by_cli(machine: &Machine, folder: &str, place: Option<&CliPlace>) -> String {
    match place {
        Some(_) => cli_path_for_target(folder, place, machine.platform),
        None => folder.to_owned(),
    }
}

impl CodexConfig {
    /// `ensureWorktreeTrust(workingDirectory, place)`: lets Codex start in the folder without asking, and says what
    /// came of it. Goes on when nobody waits for it. Has to be called inside a tokio runtime.
    pub async fn ensure_worktree_trust(
        &self,
        working_directory: &str,
        place: Option<&CliPlace>,
    ) -> SpawnFolderTrust {
        let (folder, place) = (working_directory.to_owned(), place.cloned());
        self.change(move |machine| ensure_trust(machine, &folder, place.as_ref()))
            .await
    }

    /// `removeWorktreeTrust(worktreePath, place)`: drops the table of a worktree that was removed.
    pub async fn remove_worktree_trust(&self, worktree_path: &str, place: Option<&CliPlace>) {
        let (folder, place) = (worktree_path.to_owned(), place.cloned());
        self.change(move |machine| remove_trust_tables(machine, &[&folder], place.as_ref()))
            .await;
    }

    /// `sweepRemovedFolderTrust()`: drops the tables of the folders the app made that are gone, and says how many.
    /// The original takes the check of a folder as an argument, for its tests.
    pub async fn sweep_removed_folder_trust(&self) -> usize {
        let gone = self.machine().blocking(gone_folders).await;
        if gone.is_empty() {
            return 0;
        }
        self.change(move |machine| {
            let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
            // A task may have made its worktree again by now.
            let gone = still_gone(&gone, |folder| folder_exists(&*machine.disk, folder));
            remove_trust_tables(machine, &gone, None)
        })
        .await
    }
}

fn gone_folders(machine: &Machine) -> Vec<String> {
    let Ok(content) = machine.disk.read_text(&config_toml_path(machine, None)) else {
        return Vec::new();
    };
    let headers = content.split('\n').filter_map(parse_header_line);
    let folders: IndexSet<String> = headers
        .filter(|header| is_kangentic_made_folder(&header.inner_path))
        .map(|header| strip_long_path_prefix(&header.inner_path).to_owned())
        .collect();
    let exists = |folder: &str| folder_exists(&*machine.disk, folder);
    let gone = gone_kangentic_made_folders(folders.iter().map(String::as_str), exists);
    gone.into_iter().map(str::to_owned).collect()
}

/// `removeTrustTablesSync(folderPaths, place)`: drops the table of each folder when it holds only what
/// [`ensure_trust`] writes, and says how many went.
fn remove_trust_tables(machine: &Machine, folders: &[&str], place: Option<&CliPlace>) -> usize {
    let path = config_toml_path(machine, place);
    let paths = paths_of(machine, place);
    let targets: HashSet<String> = folders
        .iter()
        .map(|folder| {
            let folder = machine.platform.resolve(&[folder]);
            normalize_for_compare(&seen_by_cli(machine, &folder, place), paths)
        })
        .collect();
    let Ok(content) = machine.disk.read_text(&path) else {
        return 0;
    };
    let mut kept: Vec<&str> = Vec::new();
    let mut removed = 0;
    let mut lines = content.split('\n').peekable();
    while let Some(line) = lines.next() {
        let is_target = |line| {
            parse_header_line(line).is_some_and(|header| {
                targets.contains(&normalize_for_compare(&header.inner_path, paths))
            })
        };
        if !is_target(line) {
            kept.push(line);
            continue;
        }
        let mut body = Vec::new();
        while let Some(line) = lines.next_if(|line| !js_regex!(r"^\s*\[").is_match(line)) {
            body.push(line);
        }
        let mut meaningful = body.iter().filter(|line| !js::trim(line).is_empty());
        let trusted = js_regex!(r#"^\s*trust_level\s*=\s*(?:"trusted"|'trusted')\s*(#.*)?$"#);
        let is_ours = meaningful.next().is_some_and(|line| trusted.is_match(line))
            && meaningful.next().is_none();
        if !is_ours {
            kept.push(line);
            kept.append(&mut body);
            continue;
        }
        removed += 1;
        // The empty line that was written in front of the table.
        kept.pop_if(|line| js::trim(line).is_empty());
    }
    if removed == 0 {
        return 0;
    }
    let options = RewriteOptions {
        log_tag: "[CODEX_TRUST]",
        ..RewriteOptions::default()
    };
    // The original counts the tables also when the file could not be written.
    atomic_write_file_with_backup(&*machine.disk, &path, &kept.join("\n"), options);
    removed
}

/// `ensureWorktreeTrustSync(workingDirectory, place)`
fn ensure_trust(
    machine: &Machine,
    working_directory: &str,
    place: Option<&CliPlace>,
) -> SpawnFolderTrust {
    let platform = machine.platform;
    let path = config_toml_path(machine, place);
    let paths = paths_of(machine, place);
    let local_folder = platform.resolve(&[working_directory]);
    let folder = seen_by_cli(machine, &local_folder, place);
    let content = machine.disk.read_text(&path).unwrap_or_default();
    let level_of = |folder: &str| read_trust_level(content.split('\n'), folder, paths);
    if let Some(level) = level_of(&folder) {
        return if level == "trusted" {
            SpawnFolderTrust::AlreadyTrusted
        } else {
            SpawnFolderTrust::AlreadyUntrusted
        };
    }
    // A project the user does not trust keeps its worktrees from being trusted.
    let marker = ["", ".kangentic", "worktrees", ""].join(platform.separator());
    let project = local_folder.split_once(&marker).map(|(project, _)| project);
    let project = project.filter(|project| !project.is_empty());
    if project
        .is_some_and(|project| level_of(&seen_by_cli(machine, project, place)) == Some("untrusted"))
    {
        return SpawnFolderTrust::UntrustedRoot;
    }
    // The table's name is in single quotes, which cannot hold one.
    if folder.contains('\'') {
        return SpawnFolderTrust::QuoteInPath;
    }
    let separator = if content.is_empty() || content.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let table = format!("{separator}\n[projects.'{folder}']\ntrust_level = \"trusted\"\n");
    let written = machine
        .disk
        .create_directories(&platform.dirname(&path))
        .and_then(|()| machine.disk.append(&path, table.as_bytes()));
    match written {
        Ok(()) => SpawnFolderTrust::Written,
        Err(error) => {
            // The user then sees Codex ask. The session starts either way.
            tracing::error!("[codex] Failed to pre-approve directory trust {error}");
            SpawnFolderTrust::WriteFailed
        }
    }
}
