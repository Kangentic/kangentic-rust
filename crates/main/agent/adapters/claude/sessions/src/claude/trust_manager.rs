//! `trust-manager.ts`: what a start of Claude needs in `.claude.json`, so that no session opens on a question.
//!
//! Claude keeps there which folders the user trusts, and which MCP servers. The file holds the user's login as well, so
//! every change reads it again under [`ClaudeJsonLock`], and one that cannot be read whole is left as it is.

use std::collections::HashSet;
use std::io::{self, ErrorKind};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use kangentic_agent_claude::Machine;
use kangentic_agent_claude::claude::diff_panel::apply_diff_panel_closed;
use kangentic_agent_claude::claude::launch::claude_json_lock::{
    ClaudeJsonLock, ClaudeJsonLockError, claude_json_path,
};
use kangentic_agent_claude::claude::physical_path::physical_path;
use kangentic_agent_claude::claude::repository_root::claude_repository_root;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, cli_path_for_target};
use kangentic_agent_common::files::{SystemFiles, is_not_found, write_with};
use kangentic_agent_common::shared::paths::to_forward_slash;
use kangentic_agent_launch::folders::{
    folder_exists, gone_kangentic_made_folders, is_kangentic_made_folder, preview_project_root,
    still_gone,
};
use kangentic_shared_domain::file_call::system_error;
use kangentic_shared_domain::js;
use serde_json::{Value, json};

use super::settings_layers::{Record, spread, truthy};
use crate::{blocking, going_on, held, is_truthy};

const LOG_TAG: &str = "[CLAUDE_TRUST]";
const TRUSTED: &str = "hasTrustDialogAccepted";
const ENABLED_SERVERS: &str = "enabledMcpjsonServers";
const IMPORTS_ANSWERED: &str = "hasClaudeMdExternalIncludesWarningShown";
const IMPORTS_APPROVED: &str = "hasClaudeMdExternalIncludesApproved";
const WORKTREES: &str = "/.kangentic/worktrees/";
const RENAME_ATTEMPTS: u32 = 5;
const RENAME_RETRY_STEP: Duration = Duration::from_millis(50);

/// Why `.claude.json` was not changed. The start says so to the user.
#[derive(Debug, thiserror::Error)]
pub enum ClaudeTrustError {
    #[error(transparent)]
    Lock(ClaudeJsonLockError),
    #[error("Could not write {path}")]
    Refused {
        path: String,
        #[source]
        source: io::Error,
    },
    /// The write broke off, and this copy is the only whole one.
    #[error("Could not write {path}; its complete contents are in {copy}")]
    CutShort {
        path: String,
        copy: String,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Disk(#[from] io::Error),
}

/// Writes a file that only some may read.
pub trait WriteWithMode: Send + Sync {
    /// `writeFile(path, contents, { mode })`: a new file gets the mode, one that is there keeps its own.
    ///
    /// # Errors
    /// When it cannot be written.
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()>;
}

impl WriteWithMode for SystemFiles {
    #[cfg_attr(windows, expect(unused_variables, reason = "Windows has no such mode"))]
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
        write_with(&options, path, contents)
    }
}

/// The projects of the file, which are made when there are none. `None` for a list: the original puts its entries on
/// one as well, and writes the list without them.
fn projects_of(data: &mut Record) -> Option<&mut Record> {
    let projects = data.entry("projects").or_insert(Value::Null);
    if !projects.is_object() && !projects.is_array() {
        *projects = json!({});
    }
    projects.as_object_mut()
}

fn is_true(entry: Option<&Value>, key: &str) -> bool {
    entry.and_then(|entry| entry.get(key)) == Some(&Value::Bool(true))
}

/// Trusts a folder and keeps all else its entry has. One of a worktree starts with the MCP servers its project
/// approved, for a Claude before 2.1.337. `true` when that changed something, as for the others below.
fn apply_folder_trust(data: &mut Record, folder: &str) -> bool {
    let Some(projects) = projects_of(data) else {
        return true;
    };
    if is_true(projects.get(folder), TRUSTED) {
        return false;
    }
    let project = folder.split_once(WORKTREES).map(|(project, _)| project);
    let approved = project.and_then(|project| projects.get(project)?.get(ENABLED_SERVERS));
    let approved = approved.filter(|servers| servers.is_array()).cloned();
    let mut entry = Record::new();
    entry.insert("allowedTools".to_owned(), json!([]));
    entry.insert(
        ENABLED_SERVERS.to_owned(),
        approved.unwrap_or_else(|| json!([])),
    );
    entry.insert("disabledMcpjsonServers".to_owned(), json!([]));
    entry.extend(spread(truthy(projects.get(folder))));
    entry.insert(TRUSTED.to_owned(), Value::Bool(true));
    projects.insert(folder.to_owned(), Value::Object(entry));
    true
}

/// Enables the app's own MCP server for a folder.
fn apply_mcp_server_trust(data: &mut Record, folder: &str) -> bool {
    let Some(projects) = projects_of(data) else {
        return true;
    };
    let entry = projects.entry(folder).or_insert(Value::Null);
    if !is_truthy(entry) {
        *entry = json!({});
    }
    match entry {
        Value::Object(_) => {}
        // The original puts the servers on the list, which is then written without them.
        Value::Array(_) => return true,
        // The original throws on it, and writes nothing.
        _ => return false,
    }
    let mut enabled = match entry.get(ENABLED_SERVERS) {
        Some(Value::Array(servers)) => servers.clone(),
        _ => Vec::new(),
    };
    if enabled.iter().any(|server| server == "kangentic") {
        return false;
    }
    enabled.push(json!("kangentic"));
    entry[ENABLED_SERVERS] = Value::Array(enabled);
    true
}

/// Answers "Allow external CLAUDE.md file imports?" with no, unless the user already said yes.
fn apply_external_imports_declined(data: &mut Record, folder: &str) -> bool {
    let Some(projects) = projects_of(data) else {
        return true;
    };
    let known = projects.get(folder);
    if is_true(known, IMPORTS_ANSWERED) {
        return false;
    }
    let is_approved = is_true(known, IMPORTS_APPROVED);
    let mut entry = spread(known);
    entry.insert(IMPORTS_APPROVED.to_owned(), Value::Bool(is_approved));
    entry.insert(IMPORTS_ANSWERED.to_owned(), Value::Bool(true));
    projects.insert(folder.to_owned(), Value::Object(entry));
    true
}

/// A folder as it is compared: Windows does not tell capital letters apart. macOS may not either, but there an entry in
/// other letters is kept, so that none is dropped by mistake.
fn comparable_key(key: &str, platform: Platform) -> String {
    if platform.is_windows() {
        key.to_lowercase()
    } else {
        key.to_owned()
    }
}

/// Drops the entries of these folders. How many there were.
fn apply_entries_removed(data: &mut Record, folders: &[&str], platform: Platform) -> usize {
    let Some(Value::Object(projects)) = data.get_mut("projects") else {
        return 0;
    };
    let targets: HashSet<String> = folders
        .iter()
        .map(|folder| comparable_key(folder, platform))
        .collect();
    let before = projects.len();
    projects.retain(|folder, _| !targets.contains(&comparable_key(folder, platform)));
    before - projects.len()
}

fn is_below(folder: &str, key: &str, platform: Platform) -> bool {
    let below = format!(
        "{}/",
        comparable_key(folder.trim_end_matches('/'), platform)
    );
    comparable_key(key, platform).starts_with(&below)
}

/// `before` with what `after` says of the folders below `folder`.
fn changed_only_below(folder: &str, before: &Record, after: &Record, platform: Platform) -> Record {
    let is_below = |key: &String| is_below(folder, key, platform);
    let mut changed = before.clone();
    let none = Record::new();
    let wanted = after
        .get("projects")
        .and_then(Value::as_object)
        .unwrap_or(&none);
    // Looking for the list would add an empty one.
    if !before.contains_key("projects") && !wanted.keys().any(is_below) {
        return changed;
    }
    if let Some(projects) = projects_of(&mut changed) {
        projects.retain(|key, _| !is_below(key) || wanted.contains_key(key));
        for (key, entry) in wanted.iter().filter(|(key, _)| is_below(key)) {
            projects.insert(key.clone(), entry.clone());
        }
    }
    changed
}

fn parse_object(raw: &str) -> Option<Record> {
    serde_json::from_str(raw).ok()
}

/// What `.claude.json` holds, to change it. A missing file holds nothing. `None` leaves the file as it is: it cannot be
/// read, or Claude is in the middle of writing it. So does JSON that Rust cannot hold, such as half an emoji or a number
/// past the largest one, because written back it would be another text.
fn read_for_write(machine: &Machine, path: &str) -> Option<Record> {
    let raw = match machine.disk.read_text(path) {
        Ok(raw) => raw,
        Err(error) if is_not_found(&error) => return Some(Record::new()),
        Err(error) => {
            tracing::warn!("{LOG_TAG} Could not read {path}; leaving it untouched: {error}");
            return None;
        }
    };
    let parsed = parse_object(&raw);
    if parsed.is_none() {
        tracing::warn!("{LOG_TAG} {path} is not a JSON object; leaving it untouched");
    }
    parsed
}

/// Whether a write that failed left the file whole, or never made one.
fn is_intact(machine: &Machine, path: &str) -> bool {
    match machine.disk.read_text(path) {
        Ok(raw) => parse_object(&raw).is_some(),
        Err(error) => is_not_found(&error),
    }
}

/// How Windows refuses to replace a file that another program has open, mostly for a moment.
fn is_held(error: &io::Error) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    matches!(
        error.kind(),
        ErrorKind::PermissionDenied | ErrorKind::ResourceBusy
    ) || cfg!(windows)
        && matches!(
            system_error(error).raw_os_error(),
            Some(SHARING_VIOLATION | LOCK_VIOLATION)
        )
}

/// `false` when the target is still held after the last try.
fn rename_retrying_while_held(machine: &Machine, from: &str, to: &str) -> io::Result<bool> {
    for attempt in 1..=RENAME_ATTEMPTS {
        match machine.disk.rename(from, to) {
            Ok(()) => return Ok(true),
            Err(error) if !is_held(&error) => return Err(error),
            Err(_) if attempt < RENAME_ATTEMPTS => std::thread::sleep(RENAME_RETRY_STEP * attempt),
            // Still held after the last try. The `false` below makes the caller write in place.
            Err(_) => {}
        }
    }
    Ok(false)
}

/// The changes the app makes to `.claude.json`. The app has one of these, and a clone of it is the same one. A change
/// goes on under the lock when its caller stops waiting.
#[derive(Clone)]
pub struct ClaudeTrust {
    machine: Machine,
    lock: ClaudeJsonLock,
    private_files: Arc<dyn WriteWithMode>,
    /// The files whose left-over copies are gone since the app started, so not every start reads the folder.
    swept: Arc<Mutex<HashSet<String>>>,
    /// See [`Self::change_only_below`].
    only_below: Arc<OnceLock<String>>,
}

impl std::fmt::Debug for ClaudeTrust {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClaudeTrust")
            .finish_non_exhaustive()
    }
}

impl ClaudeTrust {
    /// `lock` is the one every writer of the file shares.
    #[must_use]
    pub fn new(
        machine: Machine,
        lock: ClaudeJsonLock,
        private_files: Arc<dyn WriteWithMode>,
    ) -> Self {
        Self {
            machine,
            lock,
            private_files,
            swept: Arc::default(),
            only_below: Arc::default(),
        }
    }

    /// From now on a change reaches the entries of folders below `folder` and nothing else in the file. A preview of the port
    /// asks for it, because every Claude of the user has the file open. 0.74.0 changes more there: it closes the diff panel for
    /// all of them, and drops the entries of other projects' worktrees that are gone.
    pub fn change_only_below(&self, folder: &str) {
        // The first one stays.
        let _ = self.only_below.set(trust_key(&self.machine, folder, None));
    }

    /// `ensureWorktreeTrust(worktreePath, place)`. A start uses [`Self::ensure_spawn_config`], which does this too.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub async fn ensure_worktree_trust(
        &self,
        worktree_path: &str,
        place: Option<&CliPlace>,
    ) -> Result<(), ClaudeTrustError> {
        let key = self.key_of(worktree_path, place).await;
        let apply = move |_: &Machine, data: &mut Record| apply_folder_trust(data, &key);
        self.update_claude_json("worktree trust", place, apply)
            .await
    }

    /// `declineExternalClaudeMdImports(projectRoot)`: only for a project of the dev preview.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub async fn decline_external_claude_md_imports(
        &self,
        project_root: &str,
    ) -> Result<(), ClaudeTrustError> {
        let key = self.key_of(project_root, None).await;
        let apply =
            move |_: &Machine, data: &mut Record| apply_external_imports_declined(data, &key);
        self.update_claude_json("external imports answer", None, apply)
            .await
    }

    /// `ensureMcpServerTrust(projectPath)`
    ///
    /// # Errors
    /// When the file cannot be written.
    pub async fn ensure_mcp_server_trust(
        &self,
        project_path: &str,
    ) -> Result<(), ClaudeTrustError> {
        let key = self.key_of(project_path, None).await;
        let apply = move |_: &Machine, data: &mut Record| apply_mcp_server_trust(data, &key);
        self.update_claude_json("MCP server trust", None, apply)
            .await
    }

    /// `ensureClaudeSpawnConfig(workingDirectory, place)`: all a start needs, in one write. The folder is trusted, the
    /// app's MCP server is enabled for it, and the diff panel is closed. Its repository is trusted as well, because
    /// Claude 2.1.337 asks for that one. In a project of the dev preview the question about imports is answered again.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub async fn ensure_spawn_config(
        &self,
        working_directory: &str,
        place: Option<&CliPlace>,
    ) -> Result<(), ClaudeTrustError> {
        let machine = self.machine.clone();
        let (directory, at) = (working_directory.to_owned(), place.cloned());
        // Read before the lock is taken, so nobody waits for it.
        let keys = move || {
            let place = at.as_ref();
            let key = trust_key(&machine, &directory, place);
            let preview = preview_project_root(&machine.platform.resolve(&[&directory]));
            let preview = preview.filter(|_| place.is_none());
            let preview_key = preview.map(|root| trust_key(&machine, &root, None));
            let mut homes_never_trusted = vec![machine.home.clone()];
            if let Some(CliPlace::Wsl(place)) = place {
                homes_never_trusted.push(place.facts.home_unc.clone());
            }
            let root = claude_repository_root(&machine, &directory, &homes_never_trusted);
            let root_key = root.map(|root| trust_key(&machine, &root, place));
            let root_key = root_key.filter(|root_key| *root_key != key);
            (key, preview_key, root_key)
        };
        let (key, preview_key, root_key) = blocking(keys).await;
        let apply = move |_: &Machine, data: &mut Record| {
            let changes = [
                apply_folder_trust(data, &key),
                apply_mcp_server_trust(data, &key),
                apply_diff_panel_closed(data),
                preview_key.is_some_and(|key| apply_external_imports_declined(data, &key)),
                root_key.is_some_and(|key| apply_folder_trust(data, &key)),
            ];
            changes.contains(&true)
        };
        self.update_claude_json("spawn config", place, apply).await
    }

    /// `removeWorktreeEntry(worktreePath, place)`: only for a folder the app made. An account's own copy follows when
    /// it is made again.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub async fn remove_worktree_entry(
        &self,
        worktree_path: &str,
        place: Option<&CliPlace>,
    ) -> Result<(), ClaudeTrustError> {
        let key = self.key_of(worktree_path, place).await;
        if !is_kangentic_made_folder(&key) {
            return Ok(());
        }
        let apply = move |machine: &Machine, data: &mut Record| {
            apply_entries_removed(data, &[&key], machine.platform) > 0
        };
        self.update_claude_json("removed worktree entry", place, apply)
            .await
    }

    /// `sweepRemovedFolderEntries()`: drops the entries of folders the app made that are gone. They are looked for before
    /// the lock is taken, and once more under it, because a start may have made one again. How many entries it dropped.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub async fn sweep_removed_folder_entries(&self) -> Result<usize, ClaudeTrustError> {
        let machine = self.machine.clone();
        let mut gone = blocking(move || gone_folders(&machine)).await;
        if let Some(folder) = self.only_below.get() {
            gone.retain(|key| is_below(folder, key, self.machine.platform));
        }
        if gone.is_empty() {
            return Ok(0);
        }
        let dropped = Arc::new(Mutex::new(0));
        let count = Arc::clone(&dropped);
        let apply = move |machine: &Machine, data: &mut Record| {
            let gone: Vec<_> = gone.iter().map(String::as_str).collect();
            let gone = still_gone(&gone, |folder| folder_exists(&*machine.disk, folder));
            let removed = apply_entries_removed(data, &gone, machine.platform);
            *held(&count) = removed;
            removed > 0
        };
        self.update_claude_json("removed folder sweep", None, apply)
            .await?;
        let dropped = *held(&dropped);
        Ok(dropped)
    }

    async fn key_of(&self, directory: &str, place: Option<&CliPlace>) -> String {
        let (machine, directory, place) =
            (self.machine.clone(), directory.to_owned(), place.cloned());
        blocking(move || trust_key(&machine, &directory, place.as_ref())).await
    }

    /// `updateClaudeJson(purpose, apply, place)`: reads the file, changes it and writes it, all under the lock. `apply`
    /// says whether it changed something. A lock that stays held leaves the write out: the session then asks once.
    async fn update_claude_json(
        &self,
        purpose: &str,
        place: Option<&CliPlace>,
        apply: impl FnOnce(&Machine, &mut Record) -> bool + Send + 'static,
    ) -> Result<(), ClaudeTrustError> {
        let (trust, at) = (self.clone(), place.cloned());
        let update = move || {
            let path = claude_json_path(&trust.machine, at.as_ref());
            let Some(mut data) = read_for_write(&trust.machine, &path) else {
                return Ok(());
            };
            let before = trust.only_below.get().map(|folder| (folder, data.clone()));
            if !apply(&trust.machine, &mut data) {
                return Ok(());
            }
            match before {
                None => trust.write_claude_json(&path, data),
                Some((folder, before)) => {
                    let changed =
                        changed_only_below(folder, &before, &data, trust.machine.platform);
                    if changed == before {
                        return Ok(());
                    }
                    trust.write_claude_json(&path, changed)
                }
            }
        };
        let (lock, at) = (self.lock.clone(), place.cloned());
        let updated = going_on(async move { lock.with_lock(at.as_ref(), blocking(update)).await });
        match updated.await {
            Ok(written) => written,
            Err(error) if error.is_timeout() => {
                tracing::warn!("{LOG_TAG} Skipping the {purpose} write; {error}");
                Ok(())
            }
            Err(error) => Err(ClaudeTrustError::Lock(error)),
        }
    }

    /// `writeClaudeJson(filePath, data)`: through a second file that takes the place of the first, so Claude never reads
    /// half of it. A link stays a link, and the file keeps its mode.
    fn write_claude_json(&self, path: &str, data: Record) -> Result<(), ClaudeTrustError> {
        let disk = &self.machine.disk;
        let target = disk.real_path(path).unwrap_or_else(|_| path.to_owned());
        // A new one holds a login too, so it is for its owner alone.
        let mode = disk
            .stat(&target)
            .map_or(0o600, |stat| stat.mode.unwrap_or(0o666) & 0o777);
        let copy = format!("{target}.kangentic-{}.tmp", std::process::id());
        let text = js::stringify_pretty(&Value::Object(data));
        let written = self.replace_with_copy(&target, &copy, text.as_bytes(), mode);
        if !matches!(written, Err(ClaudeTrustError::CutShort { .. })) {
            // Mostly it is already gone. One that stays is the copy of a login, and the first write of a later run
            // removes it.
            let _ = disk.remove_file(&copy);
        }
        written
    }

    fn replace_with_copy(
        &self,
        target: &str,
        copy: &str,
        contents: &[u8],
        mode: u32,
    ) -> Result<(), ClaudeTrustError> {
        self.private_files.write_with_mode(copy, contents, mode)?;
        if !rename_retrying_while_held(&self.machine, copy, target)? {
            // Claude may read half of a file that is written in place. To give up would stop the start.
            if let Err(source) = self.machine.disk.write(target, contents) {
                let path = target.to_owned();
                if is_intact(&self.machine, target) {
                    return Err(ClaudeTrustError::Refused { path, source });
                }
                held(&self.swept).remove(target);
                let copy = copy.to_owned();
                return Err(ClaudeTrustError::CutShort { path, copy, source });
            }
        }
        if held(&self.swept).insert(target.to_owned()) {
            self.remove_kept_copies(target);
        }
        Ok(())
    }

    /// Removes the copies that failed writes left beside the file. Every writer of them holds the lock, so none is in
    /// use.
    fn remove_kept_copies(&self, target: &str) {
        let (disk, platform) = (&self.machine.disk, self.machine.platform);
        let (folder, start) = (
            platform.dirname(target),
            format!("{}.kangentic-", platform.basename(target)),
        );
        let names = disk.names_in(&folder).unwrap_or_default().into_iter();
        for name in names.filter(|name| name.starts_with(&start) && name.ends_with(".tmp")) {
            // One that stays is tried again by the next run of the app.
            let _ = disk.remove_file(&platform.join(&[&folder, &name]));
        }
    }
}

/// `trustKey(directory, place)`: the name of a folder in the file, which is the folder as Claude sees it. Here that is
/// where links lead to, with `/`. For a Claude in a distro it is the distro's name for it.
fn trust_key(machine: &Machine, directory: &str, place: Option<&CliPlace>) -> String {
    let resolved = machine.platform.resolve(&[directory]);
    match place {
        Some(_) => cli_path_for_target(&resolved, place, machine.platform),
        None => to_forward_slash(&physical_path(machine, &resolved)),
    }
}

/// The folders the app made that `.claude.json` still names and that are gone.
fn gone_folders(machine: &Machine) -> Vec<String> {
    let raw = machine.disk.read_text(&claude_json_path(machine, None));
    let data = raw
        .ok()
        .and_then(|raw| parse_object(&raw))
        .unwrap_or_default();
    let Some(Value::Object(projects)) = data.get("projects") else {
        return Vec::new();
    };
    let made = projects.keys().map(String::as_str);
    let made = made.filter(|folder| is_kangentic_made_folder(folder));
    let gone = gone_kangentic_made_folders(made, |folder| folder_exists(&*machine.disk, folder));
    gone.into_iter().map(str::to_owned).collect()
}

/// Only Windows says by these numbers that another program has the file open.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use kangentic_shared_domain::file_call::with_text;

    /// The disk words its errors, and a file that another program has open is still waited for.
    #[test]
    fn a_held_file_is_known_in_the_words_of_the_disk() {
        for number in [32, 33] {
            let refused = with_text(io::Error::from_raw_os_error(number), "rename".to_owned());
            assert!(is_held(&refused), "{number}");
        }
    }
}
