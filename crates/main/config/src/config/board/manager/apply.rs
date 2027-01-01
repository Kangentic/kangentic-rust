//! From the files to the database.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use kangentic_db_repositories::RepositoryError;
use kangentic_i18n::{Text, text};
use kangentic_shared_domain::js::trim;
use serde_json::Value;

use super::load::{is_blank, parse_object};
use super::{AppliedEarly, BoardApplied, BoardContentApplied, BoardFile, Turn};
use crate::config::Values;
use crate::config::board::apply::{
    ApplyContext, ColumnFieldResets, DroppedBoard, apply_board_config,
};
use crate::config::board::automations::{AutomationReading, holds_unreadable_automations};
use crate::config::board::columns::column_field_default;
use crate::config::board::format::{
    LOCAL_FILE, TEAM_FILE, all_file_columns, migrate_board_column_fields,
};
use crate::config::board::json::text;
use crate::config::board::merge::{is_ownership_key, owns_column_automations};
use crate::config::board::warnings::Translate;

const AUTOMATIONS: &str = "automations";

pub(super) fn unreadable_automations_reason() -> Text {
    text!(
        "kangentic.json holds automations this build cannot read, so board edits are not saved to it until the file is fixed."
    )
}

/// Whether a column gets the key's default back once the local file has it no more.
fn is_resettable(key: &str) -> bool {
    column_field_default(key).is_some() || matches!(key, "planExitTarget" | AUTOMATIONS)
}

/// The columns of every board in the file.
fn columns_by_id(config: Option<&Values>) -> HashMap<&str, &Values> {
    config
        .into_iter()
        .flat_map(all_file_columns)
        .filter_map(|column| Some((text(column.get("id"))?, column)))
        .collect()
}

/// The fields that the local file set when it was last applied, and that neither file sets now. Without this
/// the column would keep the user's own value, and the next write-back would give it to the team.
fn removed_keys(
    previous: Option<&Values>,
    current: Option<&Values>,
    team: Option<&Values>,
) -> ColumnFieldResets {
    let team = columns_by_id(team);
    let current = columns_by_id(current);
    let mut resets = ColumnFieldResets::new();
    for (id, previous) in columns_by_id(previous) {
        let Some(team_column) = team.get(id) else {
            continue;
        };
        let is_set = |key: &str| {
            current.get(id).is_some_and(|entry| {
                if key == AUTOMATIONS {
                    owns_column_automations(entry)
                } else {
                    entry.contains_key(key)
                }
            })
        };
        let team_sets = |key: &str| {
            team_column.contains_key(key)
                || key == AUTOMATIONS && team_column.contains_key("autoCommand")
        };
        let keys = previous.keys().map(|key| {
            if is_ownership_key(key) {
                AUTOMATIONS
            } else {
                key.as_str()
            }
        });
        let removed: HashSet<String> = keys
            .filter(|key| is_resettable(key) && !is_set(key) && !team_sets(key))
            .map(str::to_owned)
            .collect();
        if !removed.is_empty() {
            resets.insert(id.to_owned(), removed);
        }
    }
    resets
}

/// The fields that the local file clears with a null.
fn add_cleared_keys(resets: &mut ColumnFieldResets, local: Option<&Values>) {
    for (id, entry) in columns_by_id(local) {
        let cleared = entry
            .iter()
            .filter(|(key, value)| value.is_null() && *key != AUTOMATIONS && is_resettable(key))
            .map(|(key, _)| key.clone());
        resets.entry(id.to_owned()).or_default().extend(cleared);
    }
}

impl Turn<'_> {
    pub(super) fn holds_unreadable_automations(&self, project_id: &str, config: &Values) -> bool {
        let reading = AutomationReading {
            format_version: config.get("version"),
            priority_levels: &self.priority_levels(project_id),
            translate: Text::english,
            unique_name: &*self.inner.outside.unique_name,
        };
        holds_unreadable_automations(all_file_columns(config), reading)
    }

    pub(super) fn apply_config(
        &mut self,
        project_id: &str,
        project: &Path,
        translate: Translate,
    ) -> Result<BoardApplied, RepositoryError> {
        let team_problem = self.read_problem(project, BoardFile::Team);
        let is_newer = team_problem
            .as_ref()
            .is_some_and(|problem| problem.is_newer_format());
        if let Some(problem) = team_problem.filter(|_| !is_newer) {
            let warning = text!(
                "kangentic.json could not be read, so board edits are not saved to it until it is fixed. {reason}",
                reason = problem.reason(translate)
            );
            return Ok(BoardApplied {
                warnings: vec![translate(&warning)],
                is_applied: false,
            });
        }
        let mut warnings = Vec::new();
        let local_problem = self.read_problem(project, BoardFile::Local);
        if let Some(problem) = &local_problem {
            warnings.push(translate(&text!(
                "kangentic.local.json could not be read, so its overrides were not applied. {reason}",
                reason = problem.reason(translate)
            )));
        }
        let config = self.effective(project);
        if let Some(config) = &config
            && !is_newer
            && self.holds_unreadable_automations(project_id, config)
        {
            warnings.push(translate(&unreadable_automations_reason()));
        }
        let is_local_read = local_problem.is_none();
        let local = if is_local_read {
            self.load_local(project)
        } else {
            None
        };
        let team = self.load_team(project);
        let mut resets = match self.state.applied_local.get(project_id) {
            Some(previous) if is_local_read => {
                removed_keys(previous.as_ref(), local.as_deref(), team.as_deref())
            }
            _ => ColumnFieldResets::new(),
        };
        add_cleared_keys(&mut resets, local.as_deref());
        let (applied, dropped_boards) = self.apply_to_database(
            project_id,
            config.map(Arc::unwrap_or_clone),
            team.as_deref(),
            &resets,
            translate,
        )?;
        if is_local_read && applied.is_applied {
            let local = local.map(Arc::unwrap_or_clone);
            self.state
                .applied_local
                .insert(project_id.to_owned(), local.clone());
            if let Some(local) = local {
                self.keep_local_columns_of(&dropped_boards, project_id, project, local);
            }
        }
        warnings.extend(applied.warnings);
        Ok(BoardApplied {
            warnings,
            is_applied: applied.is_applied,
        })
    }

    fn apply_to_database(
        &mut self,
        project_id: &str,
        config: Option<Values>,
        team: Option<&Values>,
        resets: &ColumnFieldResets,
        translate: Translate,
    ) -> Result<(BoardApplied, Vec<DroppedBoard>), RepositoryError> {
        let mut answer = BoardApplied::default();
        let mut dropped_boards = Vec::new();
        if let Some(config) = config {
            let outside = &self.inner.outside;
            let connection = outside.databases.project(project_id)?;
            let context = ApplyContext {
                connection: &connection,
                stamps: outside.databases.stamps(),
                log: &*outside.log,
                priority_levels: &self.priority_levels(project_id),
                translate,
                unique_name: &*outside.unique_name,
            };
            let applied = apply_board_config(&context, config, team, resets)?;
            answer.warnings = applied.warnings;
            answer.is_applied = applied.is_applied;
            dropped_boards = applied.dropped_boards;
        }
        // One of them may call the manager, so they are told after the turn.
        for listener in self.state.on_applied.clone() {
            let project_id = project_id.to_owned();
            self.say(move || listener(&project_id));
        }
        Ok((answer, dropped_boards))
    }

    pub(super) fn apply_config_from_content(
        &mut self,
        project_id: &str,
        content: Option<&str>,
    ) -> Result<BoardContentApplied, RepositoryError> {
        let Some(content) = content.filter(|content| !is_blank(content)) else {
            return Ok(BoardContentApplied::default());
        };
        let mut team = match parse_object(content) {
            Ok(team) => team,
            Err(problem) => {
                let reason = problem.reason(Text::english);
                return Ok(BoardContentApplied {
                    applied: BoardApplied {
                        warnings: vec![format!(
                            "{TEAM_FILE} could not be read, so the default columns were kept. {reason}"
                        )],
                        is_applied: false,
                    },
                    default_base_branch: None,
                });
            }
        };
        migrate_board_column_fields(&mut team);
        let branch = team.get("defaultBaseBranch").and_then(Value::as_str);
        let default_base_branch = branch
            .filter(|branch| !trim(branch).is_empty())
            .map(str::to_owned);
        let (applied, _) = self.apply_to_database(
            project_id,
            Some(team),
            None,
            &ColumnFieldResets::new(),
            Text::english,
        )?;
        Ok(BoardContentApplied {
            applied,
            default_base_branch,
        })
    }

    pub(super) fn apply_config_early(&mut self) -> Result<(), RepositoryError> {
        let warnings = self.apply_config_on_open()?;
        self.state.applied_early = self.active().map(|(project_id, _)| AppliedEarly {
            project_id,
            team_hash: self.state.team_hash.clone(),
            local_hash: self.state.local_hash.clone(),
            warnings,
        });
        Ok(())
    }

    pub(super) fn apply_config_on_open(&mut self) -> Result<Vec<String>, RepositoryError> {
        let early = self.state.applied_early.take();
        let Some((project_id, project)) = self.active() else {
            return Ok(Vec::new());
        };
        if let Some(early) = early.filter(|early| early.project_id == project_id) {
            self.remember_hashes(&project);
            if self.state.team_hash == early.team_hash && self.state.local_hash == early.local_hash
            {
                return Ok(early.warnings);
            }
        }
        // A change that did not reach the host yet is only in the database.
        let host_file = self.host_file(&project);
        let is_on_host = host_file.is_some();
        let warnings = if host_file.is_some_and(|file| file.has_unsaved_edit) {
            Vec::new()
        } else {
            self.apply_config(&project_id, &project, Text::show)?
                .warnings
        };
        self.remember_hashes(&project);
        self.mark_host_file_applied(&project);
        if is_on_host {
            self.send_local_applied(&project_id);
        }
        Ok(warnings)
    }

    fn remember_hashes(&mut self, project: &Path) {
        self.state.team_hash = self.hash_of(project, BoardFile::Team);
        self.state.local_hash = self.hash_of(project, BoardFile::Local);
        let active = self.state.active.as_mut();
        if let Some(active) = active.filter(|active| active.project == project) {
            active.is_applied = true;
        }
    }

    pub(super) fn apply_file_change(
        &mut self,
        project_id: &str,
        project: &Path,
    ) -> Result<Vec<String>, RepositoryError> {
        self.forget_files();
        let applied = self.apply_config(project_id, project, Text::show)?;
        self.remember_hashes(project);
        self.state
            .warnings
            .insert(project_id.to_owned(), applied.warnings.clone());
        Ok(applied.warnings)
    }

    /// The watcher saw a change of a file of the project attached under `number`.
    pub(super) fn file_changed(&mut self, number: u64, file: BoardFile) {
        if !self.is_current(number) {
            return;
        }
        self.forget_files();
        let Some((project_id, project)) = self.active() else {
            return;
        };
        if file == BoardFile::Team && self.state.is_writing_back {
            return;
        }
        let hash = self.hash_of(&project, file);
        match file {
            BoardFile::Local => {
                if hash != self.state.local_hash {
                    self.state.local_hash = hash;
                    self.apply_local_change(&project_id, &project);
                }
            }
            // A team's file that is gone changes nothing. The next write-back makes it again.
            BoardFile::Team => {
                if hash.is_some() && hash != self.state.team_hash {
                    self.state.team_hash = hash;
                    self.send_changed(&project_id);
                }
            }
        }
    }

    /// The user's own file asks for no confirmation.
    fn apply_local_change(&mut self, project_id: &str, project: &Path) {
        let applied = match self.apply_config(project_id, project, Text::show) {
            Ok(applied) => applied,
            Err(error) => {
                tracing::warn!("[BOARD_CONFIG] Applying a {LOCAL_FILE} change failed: {error}");
                return;
            }
        };
        self.send_warnings(project_id, applied.warnings);
        self.send_local_applied(project_id);
        if self.exists(project) {
            self.write_back_soon();
        }
    }
}
