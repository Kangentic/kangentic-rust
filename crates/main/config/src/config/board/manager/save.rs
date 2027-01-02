//! From the app to the files: single settings, and the whole board from the database.
//!
//! What a failed write does differs from setting to setting in the original, and so it does here.

use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use kangentic_db_repositories::{BoardRepository, RepositoryError, SwimlaneRepository};
use kangentic_i18n::Text;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::ShortcutConfig;
use serde_json::{Value, json};

use super::apply::unreadable_automations_reason;
use super::files::{BoardsInWrite, DROPPED_BOARD_NOT_MOVED, Writer};
use super::host_file::HostText;
use super::load::ReadProblem;
use super::{BoardFile, Turn, WRITE_BACK_AFTER, WRITE_BACK_RETRIES, WRITE_BACK_RETRY_AFTER};
use crate::config::Values;
use crate::config::board::apply::DroppedBoard;
use crate::config::board::check::validate_board_config;
use crate::config::board::columns::{StoredBoards, json_of};
use crate::config::board::file::{BoardFileError, MODIFIED_BY, content_matches};
use crate::config::board::format::{
    FORMAT_WITH_PROMPTS, LOCAL_FILE, TEAM_FILE, carries_columns, column_lists_mut,
};
use crate::config::board::host::HostTeamProblem;
use crate::config::board::json::{is_truthy, json_equal, list, objects, text};
use crate::config::board::sections::{
    is_unknown_board_file, unknown_board_reason, with_unwritten_team_boards,
};
use crate::config::board::split::split_board_config;
use crate::outside::caught_error;

/// Why the board is not in its file, for who asked to have it there.
pub(super) fn write_back_failed() -> String {
    format!("Writing {TEAM_FILE} failed. The log has the details.")
}

/// Whether two files have the same columns on every board.
fn has_same_columns(left: Option<&Values>, right: Option<&Values>) -> bool {
    ["columns", "boards"].into_iter().all(|key| {
        let [left, right] = [left, right].map(|config| config.and_then(|config| config.get(key)));
        match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => json_equal(left, right),
            _ => false,
        }
    })
}

/// Sets a list, or takes its key out when there is nothing in it.
fn set_list(config: &mut Values, key: &str, entries: Vec<Value>) {
    if entries.is_empty() {
        config.shift_remove(key);
    } else {
        config.insert(key.to_owned(), entries.into());
    }
}

impl Turn<'_> {
    fn sign(&self, config: &mut Values) {
        config.insert(
            MODIFIED_BY.to_owned(),
            self.inner.fingerprint.clone().into(),
        );
    }

    /// Has a file on this computer written, and answers the hash of its text.
    fn write_here(
        &mut self,
        project: &Path,
        file: BoardFile,
        config: &Values,
        is_active: bool,
    ) -> Result<String, BoardFileError> {
        let path = self.path_of(project, file).map_err(|refused| {
            BoardFileError::unreadable(file.name(), &refused.to_string(), false)
        })?;
        Ok(self.write_soon((project, file), path, config, is_active))
    }

    /// Writes one file, and remembers its text when its project is the open one, so that the watcher does not
    /// take it for a change of somebody else.
    fn write(
        &mut self,
        project: &Path,
        file: BoardFile,
        config: &Values,
        is_active: bool,
    ) -> Result<(), BoardFileError> {
        let hash = if file == BoardFile::Team && self.host_file(project).is_some() {
            self.write_host_file(project, config)
        } else {
            self.write_here(project, file, config, is_active)?
        };
        if is_active {
            match file {
                BoardFile::Team => self.state.team_hash = Some(hash),
                BoardFile::Local => self.state.local_hash = Some(hash),
            }
        }
        Ok(())
    }

    /// Writes a file with one setting changed, unless it says so already.
    fn write_setting(
        &mut self,
        project: &Path,
        file: BoardFile,
        config: &Values,
        is_active: bool,
    ) -> Result<(), BoardFileError> {
        let (matches, hash) = self.matches(project, file, config);
        if matches {
            if is_active && file == BoardFile::Team {
                self.state.team_hash = hash;
            }
            return Ok(());
        }
        if is_active {
            self.state.is_writing_back = true;
        }
        let written = self.write(project, file, config, is_active);
        if is_active {
            self.release_suppression_soon();
        }
        written
    }

    pub(super) fn set_default_base_branch(&mut self, branch: &str) -> Result<(), BoardFileError> {
        let Some(project) = self.active_project() else {
            return Ok(());
        };
        self.forget_files();
        self.check_writable(&project, BoardFile::Team, "setDefaultBaseBranch")?;
        let mut config = self.existing_for_write(&project, BoardFile::Team)?;
        config.insert("defaultBaseBranch".to_owned(), branch.into());
        self.sign(&mut config);
        // Another project can be the open one by now.
        let is_active = self.is_active_path(&project);
        if let Err(error) = self.write_setting(&project, BoardFile::Team, &config, is_active) {
            tracing::warn!("[BOARD_CONFIG] setDefaultBaseBranch failed: {error}");
        }
        Ok(())
    }

    pub(super) fn set_stop_script(
        &mut self,
        project: &Path,
        script: Option<&str>,
    ) -> Result<(), BoardFileError> {
        self.forget_files();
        self.check_writable(project, BoardFile::Local, "setStopScript")?;
        let local = self.existing_for_write(project, BoardFile::Local)?;
        let script = trim(script.unwrap_or_default());
        let (file, config) = if local.contains_key("stopScript") {
            let mut config = local;
            config.insert("stopScript".to_owned(), script.into());
            (BoardFile::Local, config)
        } else {
            self.check_writable(project, BoardFile::Team, "setStopScript")?;
            let mut config = self.existing_for_write(project, BoardFile::Team)?;
            if script.is_empty() {
                config.shift_remove("stopScript");
            } else {
                config.insert("stopScript".to_owned(), script.into());
            }
            self.sign(&mut config);
            (BoardFile::Team, config)
        };
        let is_active = self.is_active_path(project);
        self.write_setting(project, file, &config, is_active)
            .inspect_err(|error| tracing::warn!("[BOARD_CONFIG] setStopScript failed: {error}"))
    }

    pub(super) fn set_board_profiles(
        &mut self,
        mut profiles: Vec<Values>,
        project: Option<&Path>,
    ) -> Result<(), BoardFileError> {
        let project = project
            .map(Path::to_path_buf)
            .or_else(|| self.active_project());
        let Some(project) = project else {
            return Ok(());
        };
        let is_active = self.is_active_path(&project);
        if is_active {
            self.forget_files();
        }
        self.check_writable(&project, BoardFile::Team, "setBoardProfiles")?;
        for profile in &mut profiles {
            if !is_truthy(profile.get("id")) {
                let id = self.inner.outside.databases.stamps().new_id();
                profile.insert("id".to_owned(), id.into());
            }
        }
        let mut config = self.existing_for_write(&project, BoardFile::Team)?;
        let profiles = profiles.into_iter().map(Value::Object).collect();
        set_list(&mut config, "profiles", profiles);
        self.sign(&mut config);
        self.write_setting(&project, BoardFile::Team, &config, is_active)
            .inspect_err(|error| tracing::warn!("[BOARD_CONFIG] setBoardProfiles failed: {error}"))
    }

    pub(super) fn set_shortcuts(
        &mut self,
        shortcuts: &[ShortcutConfig],
        file: BoardFile,
    ) -> Result<(), BoardFileError> {
        let Some(project) = self.active_project() else {
            return Ok(());
        };
        self.forget_files();
        let operation = format!("setShortcuts({})", file.word());
        self.check_writable(&project, file, &operation)?;
        let shortcuts = shortcuts.iter().map(|shortcut| {
            let id = shortcut.id.clone().filter(|id| !id.is_empty());
            json_of(&ShortcutConfig {
                id: Some(id.unwrap_or_else(|| self.inner.outside.databases.stamps().new_id())),
                ..shortcut.clone()
            })
        });
        let shortcuts = shortcuts.collect();
        let mut config = self.existing_for_write(&project, file)?;
        set_list(&mut config, "shortcuts", shortcuts);
        if file == BoardFile::Team {
            self.sign(&mut config);
        }
        let is_active = self.is_active_path(&project);
        if let Err(error) = self.write_setting(&project, file, &config, is_active) {
            tracing::warn!("[BOARD_CONFIG] {operation} failed: {error}");
        }
        Ok(())
    }

    pub(super) fn set_prompts(
        &mut self,
        prompts: Vec<Values>,
        file: BoardFile,
        project: &Path,
    ) -> Result<(), BoardFileError> {
        let is_active = self.is_active_path(project);
        if is_active {
            self.forget_files();
        }
        self.check_writable(project, file, &format!("setPrompts({})", file.word()))?;
        let mut config = self.existing_for_write(project, file)?;
        let is_empty = prompts.is_empty();
        if is_empty && file == BoardFile::Local {
            // An empty list of the user's own still counts over the team's.
            config.insert("prompts".to_owned(), json!([]));
        } else {
            let prompts = prompts.into_iter().map(Value::Object).collect();
            set_list(&mut config, "prompts", prompts);
        }
        if file == BoardFile::Team {
            let version = config.get("version").filter(|version| version.is_number());
            let version = version.and_then(Value::as_f64).unwrap_or(0.0);
            if !is_empty && version < f64::from(FORMAT_WITH_PROMPTS) {
                config.insert("version".to_owned(), FORMAT_WITH_PROMPTS.into());
            }
            self.sign(&mut config);
        }
        self.write_setting(project, file, &config, is_active)
    }

    pub(super) fn write_back_soon(&mut self) {
        if self.inner.outside.is_ephemeral || self.state.active.is_none() {
            return;
        }
        let number = self.next_number();
        self.state.write_back = Some(number);
        self.after_reading(WRITE_BACK_AFTER, None, move |turn| {
            if turn.state.write_back == Some(number) {
                turn.state.write_back = None;
                turn.export();
            }
        });
    }

    pub(super) fn export(&mut self) {
        if self.inner.outside.is_ephemeral {
            return;
        }
        if let Some((project_id, project)) = self.active() {
            self.write_back(&project_id, &project, 0);
        }
    }

    /// Writes a project's board to its files. The answer is why it did not, in English.
    pub(super) fn write_back(
        &mut self,
        project_id: &str,
        project: &Path,
        attempt: u32,
    ) -> Option<String> {
        let is_active = self.is_active(project_id, project);
        // The open project's file is polled. Any other is read first, so that no newer text is written over.
        if !is_active
            && attempt < WRITE_BACK_RETRIES
            && let Some(host_file) = self.host_file(project)
            && host_file.is_old()
        {
            let is_reachable = host_file.trouble.is_none();
            self.write_back_after_read(project_id, project, attempt);
            if is_reachable {
                return None;
            }
        }
        for file in [BoardFile::Team, BoardFile::Local] {
            if let Some(problem) = self.read_problem(project, file) {
                return self.skip_write_back(project_id, project, file, &problem, attempt);
            }
        }
        self.writer = Writer::WriteBack;
        let stored = self.store_board(project_id, project, is_active);
        self.writer = Writer::Setting;
        self.end_write(project_id, project);
        match stored {
            Ok(reason) => reason,
            Err(error) => {
                tracing::warn!("[BOARD_CONFIG] Write-back failed: {error}");
                self.report(caught_error(&*error), "write_back");
                Some(write_back_failed())
            }
        }
    }

    /// Reads the open project's files again, and lets the watcher hear of the next change of the team's file.
    pub(super) fn end_write(&mut self, project_id: &str, project: &Path) {
        if self.is_active(project_id, project) {
            self.forget_files();
            if self.state.is_writing_back {
                self.release_suppression_soon();
            }
        }
    }

    fn skip_write_back(
        &mut self,
        project_id: &str,
        project: &Path,
        file: BoardFile,
        problem: &ReadProblem,
        attempt: u32,
    ) -> Option<String> {
        let host_file = self.host_file(project).filter(|_| file == BoardFile::Team);
        if problem.is_transient() && attempt < WRITE_BACK_RETRIES {
            if host_file.is_some() {
                self.write_back_after_read(project_id, project, attempt);
            } else {
                let (project_id, project) = (project_id.to_owned(), project.to_path_buf());
                self.after_reading(WRITE_BACK_RETRY_AFTER, Some(project.clone()), move |turn| {
                    turn.write_back(&project_id, &project, attempt + 1);
                });
            }
            return None;
        }
        if let Some(host_file) = host_file
            && host_file.trouble.is_some()
            && host_file.confirmed != HostText::Unread
        {
            host_file.has_unsaved_edit = true;
        }
        let reason = problem.reason(Text::english);
        // These reasons name the file themselves.
        let names_file = match problem {
            ReadProblem::Host(problem) => *problem != HostTeamProblem::Unreachable,
            problem => problem.is_newer_format(),
        };
        let skipped = if names_file {
            reason
        } else {
            format!("{} could not be read. {reason}", file.name())
        };
        tracing::warn!("[BOARD_CONFIG] Write-back skipped: {skipped}");
        Some(skipped)
    }

    /// Whether the team's file is a board that this project has no more.
    fn is_unknown_board(&self, project_id: &str, team: &Values) -> Result<bool, RepositoryError> {
        let databases = &self.inner.outside.databases;
        let connection = databases.project(project_id)?;
        let boards = BoardRepository::new(&connection, databases.stamps()).list()?;
        let lanes = SwimlaneRepository::new(&connection, databases.stamps()).list_all()?;
        Ok(is_unknown_board_file(&boards, &lanes, team))
    }

    /// The team's file has every board now. Until its text has landed the marks of their changes stay, because a file
    /// without the list would else never get it.
    fn note_boards_stored(
        &mut self,
        project: &Path,
        path: &Path,
        boards: BoardsInWrite,
    ) -> Result<(), RepositoryError> {
        if let Some(host_file) = self.host_file(project) {
            if host_file.pushes_in_flight > 0 || host_file.confirmed != host_file.content {
                host_file.boards_sent = Some((boards.project_id, boards.ids));
                return Ok(());
            }
        } else if self.state.files.is_waiting(path) {
            // A write that an earlier turn decided on clears its own, and the next one what is left.
            let mut own = self.writes.iter_mut().filter(|write| write.path == path);
            if let Some(write) = own.next_back() {
                write.boards = Some(boards);
            }
            return Ok(());
        }
        let databases = &self.inner.outside.databases;
        let connection = databases.project(&boards.project_id)?;
        BoardRepository::new(&connection, databases.stamps()).note_written(&boards.ids)
    }

    /// Whether the database has all that the local file says of columns. A project whose file this run did not apply
    /// counts as such.
    pub(super) fn is_local_applied(&self, project_id: &str, local: Option<&Values>) -> bool {
        let applied = self.state.applied_local.get(project_id);
        applied.is_none_or(|applied| has_same_columns(applied.as_ref(), local))
    }

    /// The write itself. The answer is why the files were left as they are.
    fn store_board(
        &mut self,
        project_id: &str,
        project: &Path,
        is_active: bool,
    ) -> Result<Option<String>, Box<dyn Error>> {
        let team = self.load_team(project);
        // A file that cannot be applied would lose what a hand can still repair.
        let checked = team.as_deref().filter(|team| carries_columns(team));
        if let Some(problem) = checked.and_then(|team| validate_board_config(team, Text::english)) {
            tracing::warn!(
                "[BOARD_CONFIG] Write-back skipped: {TEAM_FILE} was left as it is. {problem}"
            );
            return Ok(Some(problem));
        }
        // The apply left this file alone for the same reason. The columns of the home board would replace another one's.
        if let Some(team) = &team
            && self.is_unknown_board(project_id, team)?
        {
            let reason = unknown_board_reason().english();
            tracing::warn!("[BOARD_CONFIG] Write-back skipped: {reason}");
            return Ok(Some(reason));
        }
        if let Some(effective) = self.effective(project)
            && self.holds_unreadable_automations(project_id, &effective)
        {
            let reason = unreadable_automations_reason().english();
            tracing::warn!("[BOARD_CONFIG] Write-back skipped: {reason}");
            return Ok(Some(reason));
        }
        let local = self.load_local(project);
        // The database holds what was applied. A local file that changed since is not split by, or written.
        let is_local_applied = self.is_local_applied(project_id, local.as_deref());
        let split_by = if is_local_applied {
            local.as_deref().cloned()
        } else {
            let applied = self.state.applied_local.get(project_id);
            applied.cloned().flatten()
        };
        let (split, boards) = {
            let outside = &self.inner.outside;
            let connection = outside.databases.project(project_id)?;
            let levels = self.priority_levels(project_id);
            let stamps = outside.databases.stamps();
            let stored = StoredBoards::read(&connection, stamps, &*outside.log, levels)?;
            let repository = BoardRepository::new(&connection, stamps);
            let unwritten = repository.unwritten_team_sections()?;
            let team = team
                .as_deref()
                .map(|team| with_unwritten_team_boards(team, unwritten));
            let split = split_board_config(
                &stored,
                team.as_ref(),
                split_by.as_ref(),
                &self.inner.fingerprint,
            );
            let boards = BoardsInWrite {
                project_id: project_id.to_owned(),
                ids: repository.ids_not_written()?,
                needing_write: repository.ids_needing_write()?,
                write_back: self.state.write_back,
            };
            (split, boards)
        };
        if let Some(host_file) = self.host_file(project)
            && host_file.pushes_in_flight == 0
            && let HostText::Present(confirmed) = &host_file.confirmed
            && content_matches(confirmed, &split.team)
        {
            host_file.content = host_file.confirmed.clone();
            host_file.has_unsaved_edit = false;
        }
        let (matches, hash) = self.matches(project, BoardFile::Team, &split.team);
        if matches {
            if is_active {
                self.state.team_hash = hash;
            }
            self.send_unsent_text(project);
        } else {
            if is_active {
                self.state.is_writing_back = true;
            }
            self.write(project, BoardFile::Team, &split.team, is_active)?;
        }
        self.mark_host_file_applied(project);
        if split.team.contains_key("boards") && !boards.ids.is_empty() {
            let path = self.path_of(project, BoardFile::Team)?;
            self.note_boards_stored(project, &path, boards)?;
        }
        let has_changed = split.local_columns.is_some() || split.local_boards.is_some();
        if let Some(local) = local.filter(|_| is_local_applied && has_changed) {
            let mut local = Arc::unwrap_or_clone(local);
            for (key, value) in [
                ("columns", split.local_columns),
                ("boards", split.local_boards),
            ] {
                if let Some(value) = value {
                    local.insert(key.to_owned(), value);
                }
            }
            self.write_local_overrides(project_id, project, local)?;
        }
        Ok(None)
    }

    pub(super) fn write_local_overrides(
        &mut self,
        project_id: &str,
        project: &Path,
        config: Values,
    ) -> Result<(), BoardFileError> {
        if self.matches(project, BoardFile::Local, &config).0 {
            return Ok(());
        }
        let is_active = self.is_active(project_id, project);
        if is_active {
            self.state.is_writing_back = true;
        }
        self.write(project, BoardFile::Local, &config, is_active)?;
        self.applied_with_write(project_id, config);
        Ok(())
    }

    /// Puts this computer's settings of boards that the team's file does not list any more under their own ids. The
    /// columns at the top of the local file name no board, so the next open would add them to the board that is at the
    /// top now. They are kept, because another branch may still have the board.
    pub(super) fn keep_local_columns_of(
        &mut self,
        dropped_boards: &[DroppedBoard],
        project_id: &str,
        project: &Path,
        mut local: Values,
    ) {
        if self.inner.outside.is_ephemeral {
            return;
        }
        let Some(mut columns) = list(local.get("columns")).cloned() else {
            return;
        };
        let count = columns.len();
        let mut boards = list(local.get("boards")).cloned().unwrap_or_default();
        for dropped in dropped_boards {
            let is_its = |entry: &mut Value| {
                let id = entry.as_object().and_then(|entry| text(entry.get("id")));
                id.is_some_and(|id| dropped.column_ids.iter().any(|column| column == id))
            };
            let moved: Vec<Value> = columns.extract_if(.., is_its).collect();
            if moved.is_empty() {
                continue;
            }
            let mut sections = boards.iter_mut().filter_map(Value::as_object_mut);
            match sections.find(|section| text(section.get("id")) == Some(&dropped.id)) {
                Some(section) => {
                    let own = objects(section.get("columns")).cloned().map(Value::Object);
                    let own: Vec<Value> = own.chain(moved).collect();
                    section.insert("columns".to_owned(), own.into());
                }
                None => boards.push(json!({ "id": dropped.id, "columns": moved })),
            }
        }
        if columns.len() == count {
            return;
        }
        local.insert("columns".to_owned(), columns.into());
        local.insert("boards".to_owned(), boards.into());
        self.writer = Writer::DroppedBoard;
        let moved = self.write_local_overrides(project_id, project, local);
        self.writer = Writer::Setting;
        if let Err(error) = moved {
            tracing::warn!("{DROPPED_BOARD_NOT_MOVED} {error}");
            self.report(caught_error(&error), "local_dropped_board");
        }
        self.end_write(project_id, project);
    }

    pub(super) fn remove_local_columns(
        &mut self,
        project_id: &str,
        project: &Path,
        column_ids: Vec<String>,
        attempt: u32,
    ) {
        if self.inner.outside.is_ephemeral {
            return;
        }
        if let Some(problem) = self.read_problem(project, BoardFile::Local) {
            if problem.is_transient() && attempt < WRITE_BACK_RETRIES {
                let (project_id, project) = (project_id.to_owned(), project.to_path_buf());
                self.after_reading(WRITE_BACK_RETRY_AFTER, Some(project.clone()), move |turn| {
                    turn.remove_local_columns(&project_id, &project, column_ids, attempt + 1);
                });
            } else {
                tracing::warn!(
                    "[BOARD_CONFIG] {LOCAL_FILE} could not be read, so the deleted column's entry was left in it. {}",
                    problem.reason(Text::english)
                );
            }
            return;
        }
        self.writer = Writer::DeletedColumn;
        let dropped = self.drop_local_entries(project_id, project, &column_ids);
        self.writer = Writer::Setting;
        if let Err(error) = dropped {
            tracing::warn!(
                "[BOARD_CONFIG] Removing a deleted column from the local file failed: {error}"
            );
        }
        self.end_write(project_id, project);
    }

    fn drop_local_entries(
        &mut self,
        project_id: &str,
        project: &Path,
        column_ids: &[String],
    ) -> Result<(), BoardFileError> {
        let mut config = self.existing_for_write(project, BoardFile::Local)?;
        let mut is_changed = false;
        for columns in column_lists_mut(&mut config) {
            let count = columns.len();
            columns.retain(|column| {
                let id = column.as_object().and_then(|column| text(column.get("id")));
                !id.is_some_and(|id| column_ids.iter().any(|removed| removed == id))
            });
            is_changed |= columns.len() != count;
        }
        if !is_changed {
            return Ok(());
        }
        self.write_local_overrides(project_id, project, config)
    }
}
