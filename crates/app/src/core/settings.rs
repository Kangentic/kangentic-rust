//! The settings and the board's files: the `CONFIG_*` handlers of `system.ts` and the `BOARD_CONFIG_*` ones of
//! `board.ts`.

use std::path::{Path, PathBuf};

use kangentic_agent_launch::board_prompts::{
    PromptFilesHost, RawPromptEntries, apply_project_board_prompt_change, read_project_prompt_files,
};
use kangentic_app_config::config::{BoardFile, BoardFileError, Values, app_config};
use kangentic_artifact_viewer::bridge::messages::{board_config, config};
use kangentic_shared_content::board::prompts::is_board_prompt_change;
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{
    AppConfig, BoardConfigGetShortcutsResultItem, BoardConfigSetShortcutsTarget, BoardProfile,
    BoardPromptChangeResult, BoardPromptEntry, BoardPromptFiles, BoardPromptScope, ConfigPatch,
    ConfigSetResult, Number, Project,
};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::desk::{Desk, DeskError, Result};
use super::tasks::count;

/// A project by its folder, or the refusal for one nobody knows.
fn known_path(desk: &Desk, path: &str) -> Result<Project> {
    let known = desk.projects(|projects| projects.list())?;
    let found = known.into_iter().find(|project| project.path == path);
    found.ok_or_else(|| DeskError::refusal("Unknown project path"))
}

pub fn get(desk: &Desk, asked: config::Get) -> Result<AppConfig> {
    let asked = asked.project_id.filter(|id| !id.is_empty());
    let project = match &asked {
        Some(id) => match desk.about(Some(id)) {
            Err(DeskError::NoProject) => return Err(DeskError::refusal("Unknown project")),
            project => Some(project?),
        },
        None => desk.current()?,
    };
    let Some(project) = project else {
        return Ok(app_config(&desk.configs.effective_config(None)));
    };
    let path = Path::new(&project.path);
    let mut settings = (*desk.configs.effective_config(Some(path))).clone();
    let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
    let branch = filled(desk.board_files.default_base_branch_for_path(path));
    let stop_script = filled(desk.board_files.stop_script_for_path(path));
    if (branch.is_some() || stop_script.is_some())
        && let Some(git) = settings.get_mut("git").and_then(Value::as_object_mut)
    {
        if let Some(branch) = branch {
            git.insert("defaultBaseBranch".to_owned(), Value::String(branch));
        }
        git.insert(
            "stopScript".to_owned(),
            stop_script.map_or(Value::Null, Value::String),
        );
    }
    Ok(app_config(&settings))
}

pub fn get_global(desk: &Desk, _: config::GetGlobal) -> Result<AppConfig> {
    Ok(app_config(&desk.configs.load()))
}

pub fn set(desk: &Desk, asked: config::Set) -> Result<ConfigSetResult> {
    let persisted = desk.configs.save(&asked.config.0);
    desk.pushes.send(&config::OnChanged {});
    Ok(ConfigSetResult { persisted })
}

/// A window sends it as it closes, and hears nothing back.
pub fn set_sync(desk: &Desk, asked: config::SetSync) -> Result<()> {
    desk.configs.save(&asked.config.0);
    Ok(())
}

pub fn overrides(desk: &Desk, _: config::GetProjectOverrides) -> Result<Option<ConfigPatch>> {
    let Some(project) = desk.current()? else {
        return Ok(None);
    };
    let overrides = desk.configs.load_project_overrides(Path::new(&project.path));
    Ok(overrides.map(ConfigPatch))
}

pub fn set_overrides(desk: &Desk, asked: config::SetProjectOverrides) -> Result<ConfigSetResult> {
    let project = desk.current()?;
    let project = project.ok_or_else(|| DeskError::refusal("No project open"))?;
    let persisted = desk
        .configs
        .save_project_overrides(Path::new(&project.path), asked.overrides.0);
    desk.pushes.send(&config::OnChanged {});
    Ok(ConfigSetResult { persisted })
}

pub fn overrides_by_path(
    desk: &Desk,
    asked: config::GetProjectOverridesByPath,
) -> Result<Option<ConfigPatch>> {
    let project = known_path(desk, &asked.project_path)?;
    let overrides = desk.configs.load_project_overrides(Path::new(&project.path));
    Ok(overrides.map(ConfigPatch))
}

pub fn set_overrides_by_path(
    desk: &Desk,
    asked: config::SetProjectOverridesByPath,
) -> Result<ConfigSetResult> {
    let project = known_path(desk, &asked.project_path)?;
    let persisted = desk
        .configs
        .save_project_overrides(Path::new(&project.path), asked.overrides.0);
    if desk.is_current(&project.id) {
        desk.pushes.send(&config::OnChanged {});
    }
    Ok(ConfigSetResult { persisted })
}

pub fn sync_default(desk: &Desk, asked: config::SyncDefaultToProjects) -> Result<Number> {
    let mut written = 0;
    for project in desk.projects(|projects| projects.list())? {
        let path = Path::new(&project.path);
        let existing = desk.configs.load_project_overrides(path).unwrap_or_default();
        let merged = deep_merge_config(existing, &asked.partial.0);
        written += usize::from(desk.configs.save_project_overrides(path, merged));
    }
    Ok(count(written))
}

/// An entry of a board's file by its type.
fn read<T: DeserializeOwned>(entry: Values) -> serde_json::Result<T> {
    serde_json::from_value(Value::Object(entry))
}

/// Entries of a board's file by their type. One with another shape, which only a hand edit leaves, is left
/// out. The original hands it on as it is.
fn typed<T: DeserializeOwned>(what: &str, entries: Vec<Values>) -> Vec<T> {
    let read = |entry| match read(entry) {
        Ok(entry) => Some(entry),
        Err(error) => {
            eprintln!("[BOARD_CONFIG] {what} that cannot be read is left out: {error}");
            None
        }
    };
    entries.into_iter().filter_map(read).collect()
}

fn members<T: serde::Serialize>(entries: &[T]) -> Result<Vec<Values>> {
    Ok(serde_json::from_value(serde_json::to_value(entries)?)?)
}

pub fn exists(desk: &Desk, _: board_config::Exists) -> Result<bool> {
    Ok(desk.board_files.exists())
}

pub fn export(desk: &Desk, _: board_config::Export) -> Result<()> {
    desk.board_files.export_from_database();
    Ok(())
}

pub fn apply(desk: &Desk, asked: board_config::Apply) -> Result<Vec<String>> {
    let project = by_id(desk, &asked.project_id)?;
    let files = &desk.board_files;
    Ok(files.apply_file_change(&project.id, Path::new(&project.path))?)
}

fn by_id(desk: &Desk, id: &str) -> Result<Project> {
    match desk.about(Some(id)) {
        Err(DeskError::NoProject) => Err(DeskError::Refusal(format!("Project {id} not found"))),
        project => project,
    }
}

pub fn last_warnings(desk: &Desk, asked: board_config::GetLastWarnings) -> Result<Vec<String>> {
    Ok(desk.board_files.last_warnings(&asked.project_id))
}

/// The folder of a project that is not the open one. None is the open one.
fn elsewhere(desk: &Desk, asked: Option<&str>) -> Result<Option<PathBuf>> {
    match asked.filter(|id| !id.is_empty() && !desk.is_current(id)) {
        Some(id) => Ok(Some(PathBuf::from(by_id(desk, id)?.path))),
        None => Ok(None),
    }
}

pub fn profiles(desk: &Desk, asked: board_config::GetBoardProfiles) -> Result<Vec<BoardProfile>> {
    let path = match elsewhere(desk, asked.project_id.as_deref()) {
        Err(DeskError::Refusal(_)) => return Ok(Vec::new()),
        path => path?,
    };
    Ok(typed(
        "a profile",
        desk.board_files.board_profiles(path.as_deref()),
    ))
}

pub fn set_profiles(desk: &Desk, asked: board_config::SetBoardProfiles) -> Result<()> {
    let path = elsewhere(desk, asked.project_id.as_deref())?;
    let mut profiles = members(&asked.profiles)?;
    // The page never saw the ones that [`profiles`] left out, so it cannot have deleted them.
    let there = desk.board_files.board_profiles(path.as_deref());
    let unseen = there
        .into_iter()
        .filter(|entry| read::<BoardProfile>(entry.clone()).is_err());
    profiles.extend(unseen);
    Ok(desk.board_files.set_board_profiles(profiles, path.as_deref())?)
}

pub fn shortcuts(
    desk: &Desk,
    _: board_config::GetShortcuts,
) -> Result<Vec<BoardConfigGetShortcutsResultItem>> {
    Ok(typed("a shortcut", desk.board_files.shortcuts()))
}

pub fn set_shortcuts(desk: &Desk, asked: board_config::SetShortcuts) -> Result<()> {
    let file = match asked.target {
        BoardConfigSetShortcutsTarget::Team => BoardFile::Team,
        BoardConfigSetShortcutsTarget::Local => BoardFile::Local,
    };
    Ok(desk.board_files.set_shortcuts(&asked.actions, file)?)
}

struct PromptFiles<'desk>(&'desk Desk);

impl PromptFilesHost for PromptFiles<'_> {
    type Failure = BoardFileError;

    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries {
        let lists = self
            .0
            .board_files
            .prompt_entries_for_path(Path::new(project_path));
        let list = |entries: Vec<Values>| Value::Array(entries.into_iter().map(Value::Object).collect());
        RawPromptEntries {
            team: list(lists.team),
            local: lists.local.map_or(Value::Null, list),
        }
    }

    fn save_prompts(
        &self,
        project_path: &str,
        scope: BoardPromptScope,
        entries: &[BoardPromptEntry],
    ) -> std::result::Result<(), BoardFileError> {
        let file = match scope {
            BoardPromptScope::Team => BoardFile::Team,
            BoardPromptScope::Personal => BoardFile::Local,
        };
        let entries = entries
            .iter()
            .filter_map(|entry| match serde_json::to_value(entry) {
                Ok(Value::Object(entry)) => Some(entry),
                _ => None,
            });
        self.0
            .board_files
            .set_prompts(entries.collect(), file, Path::new(project_path))
    }

    fn notify_prompts_changed(&self, project_path: &str) {
        self.0.pushes.send(&board_config::OnPromptsChanged {
            project_path: project_path.to_owned(),
        });
    }
}

pub fn prompts(desk: &Desk, asked: board_config::GetPrompts) -> Result<BoardPromptFiles> {
    let project = known_path(desk, &asked.project_path)?;
    Ok(read_project_prompt_files(&PromptFiles(desk), &project.path))
}

pub fn change_prompts(
    desk: &Desk,
    asked: board_config::ApplyPromptChange,
) -> Result<BoardPromptChangeResult> {
    let project = known_path(desk, &asked.project_path)?;
    if !is_board_prompt_change(&serde_json::to_value(&asked.change)?) {
        return Err(DeskError::refusal("Invalid prompt change"));
    }
    let locale = kangentic_i18n::language();
    let files = PromptFiles(desk);
    Ok(apply_project_board_prompt_change(
        &files,
        &project.path,
        &asked.change,
        locale,
    )?)
}

pub fn set_base_branch(desk: &Desk, asked: board_config::SetDefaultBaseBranch) -> Result<()> {
    Ok(desk.board_files.set_default_base_branch(&asked.branch)?)
}

pub fn set_stop_script(desk: &Desk, asked: board_config::SetStopScript) -> Result<()> {
    let project = match desk.about(Some(&asked.project_id)) {
        Err(DeskError::NoProject) => return Err(DeskError::refusal("Unknown project")),
        project => project?,
    };
    let files = &desk.board_files;
    Ok(files.set_stop_script(Path::new(&project.path), asked.script.as_deref())?)
}
