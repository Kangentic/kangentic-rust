//! The folders of a host: which one the user means, what is in it, and what a project there needs.

use kangentic_i18n::compare_text;
use kangentic_shared_types::SshDirectoryEntry;

use super::sign_in::code_text;
use super::{
    Disk, HostCommandRequest, HostError, HostFileWrite, Number, PathPresence, ProjectCreateInput,
    ProjectRemote, Result, SshDirectoryListing, SshHostAdmin, SshRemoteFolderProbe,
    is_host_not_a_directory_error, trim,
};

const LIST_DIRECTORIES_TIMEOUT_MS: f64 = 10_000.0;
const MAX_LISTED_DIRECTORIES: usize = 300;

/// The folder is an argument, so its name is never read as code.
const LIST_DIRECTORIES_SCRIPT: &str = r#"directory="$1"
[ -d "$directory" ] || { echo kangentic-missing; exit 0; }
cd "$directory" 2>/dev/null || { echo kangentic-denied; exit 0; }
for entry in ./*/; do
  [ -d "$entry" ] || continue
  name=${entry#./}; name=${name%/}
  if [ -e "$entry.git" ]; then printf 'g\t%s\n' "$name"; else printf 'd\t%s\n' "$name"; fi
done"#;

/// Characters `.` in a JavaScript pattern does not match.
const LINE_ENDS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

/// The folder the user typed, as a whole path on the host.
///
/// # Errors
/// When it is empty, holds a control character or `..`, or is not a path from the root or the home.
pub fn resolve_host_folder(folder_path: &str, home: &str) -> Result<String> {
    let trimmed = trim(folder_path);
    if trimmed.is_empty() || trimmed.contains(|character| character <= '\u{1f}') {
        return Err(HostError::refusal("Enter the folder's path on the host."));
    }
    let expanded = match trimmed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ => trimmed.to_owned(),
    };
    if !expanded.starts_with('/') {
        return Err(HostError::refusal(
            "Enter an absolute path on the host, starting with / or ~/.",
        ));
    }
    let mut normalized = String::with_capacity(expanded.len());
    for character in expanded.chars() {
        if character != '/' || !normalized.ends_with('/') {
            normalized.push(character);
        }
    }
    // `/(.)\/+$/`: the root stays, and so does a slash after a character `.` does not match.
    let before_slash = normalized
        .strip_suffix('/')
        .and_then(|rest| rest.chars().next_back());
    if before_slash.is_some_and(|character| !LINE_ENDS.contains(&character)) {
        normalized.pop();
    }
    if normalized.split('/').any(|name| name == "..") {
        return Err(HostError::refusal("Leave out .. from the path."));
    }
    Ok(normalized)
}

/// What the listing script printed. A line that names no folder is passed over.
///
/// # Errors
/// When the folder may not be read there.
pub fn parse_directory_listing(resolved_path: &str, output: &str) -> Result<SshDirectoryListing> {
    let mut lines = output
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .peekable();
    let mut listing = SshDirectoryListing {
        path: resolved_path.to_owned(),
        inside_home: true,
        exists: true,
        entries: Vec::new(),
        truncated: false,
    };
    match lines.peek() {
        Some(&"kangentic-missing") => {
            listing.exists = false;
            return Ok(listing);
        }
        Some(&"kangentic-denied") => {
            return Err(HostError::refusal(format!(
                "Kangentic cannot read {resolved_path} on the host."
            )));
        }
        _ => {}
    }
    for line in lines {
        let (kind, name) = line.split_once('\t').unwrap_or_default();
        if matches!(kind, "d" | "g") && !name.is_empty() && !name.contains(LINE_ENDS) {
            listing.entries.push(SshDirectoryEntry {
                name: name.to_owned(),
                is_git_repo: kind == "g",
            });
        }
    }
    listing.entries.sort_by(|first, second| {
        compare_text(&first.name.to_lowercase(), &second.name.to_lowercase())
            .then_with(|| compare_text(&first.name, &second.name))
    });
    listing.truncated = listing.entries.len() > MAX_LISTED_DIRECTORIES;
    listing.entries.truncate(MAX_LISTED_DIRECTORIES);
    Ok(listing)
}

/// Kept bug: `resolved` has its slashes tidied and `home` has not. A home that ends in `/` is refused itself, but
/// not the folders in it. One that holds `//` is refused with everything in it.
fn is_inside_home(resolved: &str, home: &str) -> bool {
    let below = resolved.strip_prefix(home.trim_end_matches('/'));
    resolved == home || below.is_some_and(|rest| rest.starts_with('/'))
}

fn not_listed(resolved: &str, reason: &str) -> String {
    format!("Could not list {resolved} on the host: {reason}")
}

impl SshHostAdmin {
    /// Whether a folder is on the host, and holds a git repository.
    ///
    /// # Errors
    /// When the host cannot be asked, or the path is outside the home folder or no folder.
    pub async fn probe_remote_folder(
        &self,
        host_id: &str,
        folder_path: &str,
    ) -> Result<SshRemoteFolderProbe> {
        self.require_host(host_id)?;
        let hosting = &self.deps.hosting;
        let home = hosting.host_info(host_id).await?.home;
        let resolved = resolve_host_folder(folder_path, &home)?;
        if !is_inside_home(&resolved, &home) {
            return Err(HostError::refusal(format!(
                "{resolved} is outside the home folder on the host ({home}). Kangentic works only in folders inside it."
            )));
        }
        let paths = vec![resolved.clone(), format!("{resolved}/.git")];
        let presence = match hosting.path_presence(host_id, paths).await {
            Err(error) if is_host_not_a_directory_error(&error.error) => {
                return Err(HostError::refusal(format!(
                    "{resolved} is not a folder on that host."
                )));
            }
            presence => presence?,
        };
        let is_present = |index: usize| presence.get(index) == Some(&PathPresence::Present);
        Ok(SshRemoteFolderProbe {
            exists: is_present(0),
            is_git_repo: is_present(1),
            path: resolved,
        })
    }

    /// The folders in a folder of the host. One outside the home folder is never asked for.
    ///
    /// # Errors
    /// When the host cannot be asked, or says no.
    pub async fn list_directories(
        &self,
        host_id: &str,
        directory_path: &str,
    ) -> Result<SshDirectoryListing> {
        self.require_host(host_id)?;
        let hosting = &self.deps.hosting;
        let home = hosting.host_info(host_id).await?.home;
        let resolved = resolve_host_folder(directory_path, &home)?;
        if !is_inside_home(&resolved, &home) {
            return Ok(SshDirectoryListing {
                path: resolved,
                inside_home: false,
                exists: false,
                entries: Vec::new(),
                truncated: false,
            });
        }
        let request = HostCommandRequest {
            file: "sh".to_owned(),
            args: ["-c", LIST_DIRECTORIES_SCRIPT, "kangentic-ls", &resolved]
                .map(str::to_owned)
                .to_vec(),
            cwd: None,
            env: None,
            stdin: None,
            stdin_close_after_reply_id: None,
            timeout_ms: Number::from(LIST_DIRECTORIES_TIMEOUT_MS),
        };
        let result = hosting
            .run_command(host_id, request)
            .await
            .map_err(|error| {
                HostError::new(not_listed(&resolved, error.message())).with_cause(error)
            })?;
        if let Some(reason) = result.error.as_deref().filter(|reason| !reason.is_empty()) {
            return Err(HostError::refusal(not_listed(&resolved, reason)));
        }
        if result.timed_out {
            return Err(HostError::refusal(format!(
                "The host did not list {resolved} in time."
            )));
        }
        if result.code != Some(0) {
            let printed = if result.stderr.is_empty() {
                &result.stdout
            } else {
                &result.stderr
            };
            let reason = match trim(printed).split('\n').next() {
                Some(line) if !line.is_empty() => line.to_owned(),
                _ => format!("exit {}", code_text(result.code)),
            };
            return Err(HostError::refusal(not_listed(&resolved, &reason)));
        }
        parse_directory_listing(&resolved, &result.stdout)
    }

    /// Makes the folder on this computer that stands for a project on a host, and gives the project as it is
    /// to be added.
    ///
    /// # Errors
    /// When the folder is not on the host, or the host cannot be asked. Then nothing is left here.
    pub async fn prepare_remote_project(
        &self,
        input: ProjectCreateInput,
    ) -> Result<ProjectCreateInput> {
        let Some(remote) = input.remote.clone().flatten() else {
            return Err(HostError::refusal("This is not a remote project."));
        };
        self.require_host(&remote.host_id)?;
        let probe = self
            .probe_remote_folder(&remote.host_id, &remote.path)
            .await?;
        if !probe.exists {
            return Err(HostError::refusal(format!(
                "{} does not exist on that host.",
                probe.path
            )));
        }
        let shell_folder = self.deps.projects.new_shell_folder();
        let setup = &self.deps.setup;
        let make = |disk: &dyn Disk, path: &str| disk.create_directories(path);
        setup.on_disk("mkdir", &shell_folder, make).await?;
        if probe.is_git_repo
            && let Err(error) = self
                .exclude_kangentic_folder(&remote.host_id, &probe.path)
                .await
        {
            let remove = |disk: &dyn Disk, path: &str| disk.remove_tree(path);
            // The first error is the one that is told. The folder is new and empty.
            let _ = setup.on_disk("rm", &shell_folder, remove).await;
            return Err(error);
        }
        Ok(ProjectCreateInput {
            path: shell_folder,
            remote: Some(Some(ProjectRemote {
                host_id: remote.host_id,
                path: probe.path,
            })),
            ..input
        })
    }

    /// Keeps `.kangentic/` out of the repository's changes, in the file git has for that on each computer.
    async fn exclude_kangentic_folder(&self, host_id: &str, project_folder: &str) -> Result<()> {
        let hosting = &self.deps.hosting;
        let info_folder = vec![format!("{project_folder}/.git/info")];
        let presence = match hosting.path_presence(host_id, info_folder).await {
            // `.git` is a file in a worktree, which has no such folder of its own.
            Err(error) if is_host_not_a_directory_error(&error.error) => return Ok(()),
            presence => presence?,
        };
        if presence.first() != Some(&PathPresence::Present) {
            return Ok(());
        }
        let exclude_file = format!("{project_folder}/.git/info/exclude");
        let current = hosting.read_file(host_id, &exclude_file).await?;
        let existing = current.content.unwrap_or_default();
        let is_excluded = |line: &str| matches!(trim(line), ".kangentic/" | ".kangentic");
        if existing.split('\n').any(is_excluded) {
            return Ok(());
        }
        let separator = if existing.is_empty() || existing.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        let write = HostFileWrite {
            path: exclude_file,
            content: format!("{existing}{separator}.kangentic/\n"),
            mode: Some(0o644),
            keep_existing_mode: Some(true),
            expect: Some(current.exists.then_some(existing)),
        };
        hosting.write_files(host_id, vec![write]).await?;
        Ok(())
    }
}
