//! Reads the two files, and says what is wrong with one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_i18n::{Text, text};
use kangentic_run_guard::RunRefused;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::BoardServeConfig;
use serde_json::{Value, json};

use super::host_file::HostText;
use super::{BoardFile, BoardPromptLists, ParsedFile, Turn};
use crate::config::Values;
use crate::config::board::file::{BoardFileError, config_matches, hash_text};
use crate::config::board::format::{
    file_format_version_for, is_newer_file_format, migrate_board_column_fields,
    newer_format_reason, parse_config_json, read_serve_config,
};
use crate::config::board::host::HostTeamProblem;
use crate::config::board::json::{is_same, is_truthy, objects, text};
use crate::config::board::merge::merge_board_configs;
use crate::config::board::warnings::Translate;
use crate::disk::errno_name;

/// Why a file is not written over (`ReadProblem`).
pub(super) enum ReadProblem {
    /// Reading it failed with this code.
    Failed(&'static str),
    /// It is no JSON. The parser's own words, which are not the original's.
    NotJson(String),
    NotAnObject,
    NewerFormat(Text),
    Host(HostTeamProblem),
    /// The port may not use the project's folder. The port's own limit.
    Refused(RunRefused),
}

impl ReadProblem {
    pub(super) fn reason(&self, translate: Translate) -> String {
        match self {
            Self::Failed(code) => translate(&text!("Reading it failed with {code}.", code = *code)),
            Self::NotJson(message) => message.clone(),
            Self::NotAnObject => translate(&not_an_object_reason()),
            Self::NewerFormat(reason) => translate(reason),
            Self::Host(problem) => translate(&problem.reason()),
            Self::Refused(refused) => refused.to_string(),
        }
    }

    /// Another program holds the file, or the host was not asked yet, so it is worth another try.
    pub(super) fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Failed("EBUSY" | "EPERM" | "EAGAIN") | Self::Host(HostTeamProblem::Pending)
        )
    }

    pub(super) fn is_newer_format(&self) -> bool {
        matches!(self, Self::NewerFormat(_))
    }

    pub(super) fn refusal(&self, file: BoardFile) -> BoardFileError {
        BoardFileError::unreadable(
            file.name(),
            &self.reason(Text::english),
            self.is_newer_format(),
        )
    }
}

pub(super) fn not_an_object_reason() -> Text {
    text!("The file is not a JSON object.")
}

/// The file's object, or why it has none.
pub(super) fn parse_object(raw: &str) -> Result<Values, ReadProblem> {
    match parse_config_json(raw) {
        Ok(Value::Object(config)) => Ok(config),
        Ok(_) => Err(ReadProblem::NotAnObject),
        Err(error) => Err(ReadProblem::NotJson(error.to_string())),
    }
}

pub(super) fn is_blank(raw: &str) -> bool {
    trim(raw).is_empty()
}

/// What a write starts from when there is no file.
pub(super) fn empty_config(file: BoardFile) -> Values {
    let mut config = Values::new();
    if file == BoardFile::Team {
        let version = file_format_version_for(&[], None, None, None);
        config.insert("version".to_owned(), version.into());
        for list in ["columns", "actions", "transitions"] {
            config.insert(list.to_owned(), json!([]));
        }
    }
    config
}

impl Turn<'_> {
    /// Where a file is, once the port may use the project's folder. Every read, write and watch asks.
    pub(super) fn path_of(&self, project: &Path, file: BoardFile) -> Result<PathBuf, RunRefused> {
        if let Some(folder) = self.known_folder(project) {
            return Ok(folder.join(file.name()));
        }
        let paths = self.inner.outside.databases.paths();
        Ok(paths.check_project(project)?.join(file.name()))
    }

    /// The text of a file on this computer. None when it cannot be read, whatever the reason.
    fn local_text(&self, project: &Path, file: BoardFile) -> Option<String> {
        let path = self.path_of(project, file).ok()?;
        self.text_at(&path).ok()
    }

    /// The text of a file, or None when there is none.
    fn raw(&mut self, project: &Path, file: BoardFile) -> Result<Option<String>, ReadProblem> {
        if file == BoardFile::Team && self.host_file(project).is_some() {
            self.request_unread_host_file(project);
            return match self.host_file(project) {
                Some(host_file) => match host_file.problem() {
                    Some(problem) => Err(ReadProblem::Host(problem)),
                    None => Ok(host_file.content.text().map(str::to_owned)),
                },
                None => Ok(None),
            };
        }
        let path = self.path_of(project, file).map_err(ReadProblem::Refused)?;
        match self.text_at(&path) {
            Ok(raw) => Ok(Some(raw)),
            Err(error) => match errno_name(&error) {
                "ENOENT" => Ok(None),
                code => Err(ReadProblem::Failed(code)),
            },
        }
    }

    /// The object in a file as it stands, or None when there is no file, or nothing in it.
    fn read_object(
        &mut self,
        project: &Path,
        file: BoardFile,
    ) -> Result<Option<Arc<Values>>, ReadProblem> {
        match self.raw(project, file)? {
            Some(raw) if !is_blank(&raw) => {
                let parsed = self.parse(project, file, raw)?;
                Ok(Some(Arc::clone(&parsed.config)))
            }
            _ => Ok(None),
        }
    }

    /// Reads the text of a file, unless it is still the last one.
    fn parse(
        &mut self,
        project: &Path,
        file: BoardFile,
        raw: String,
    ) -> Result<&mut ParsedFile, ReadProblem> {
        let files = self.state.parsed.entry(project.to_path_buf()).or_default();
        let known = match file {
            BoardFile::Team => &mut files.team,
            BoardFile::Local => &mut files.local,
        };
        if known.as_ref().is_some_and(|known| known.raw != raw) {
            *known = None;
        }
        match known {
            Some(known) => Ok(known),
            None => Ok(known.insert(ParsedFile {
                config: Arc::new(parse_object(&raw)?),
                migrated: None,
                raw,
            })),
        }
    }

    /// What keeps the file from being written over, or None.
    pub(super) fn read_problem(&mut self, project: &Path, file: BoardFile) -> Option<ReadProblem> {
        match self.read_object(project, file) {
            Err(problem) => Some(problem),
            Ok(Some(config))
                if file == BoardFile::Team && is_newer_file_format(config.get("version")) =>
            {
                Some(ReadProblem::NewerFormat(newer_format_reason(
                    config.get("version"),
                )))
            }
            Ok(_) => None,
        }
    }

    pub(super) fn check_writable(
        &mut self,
        project: &Path,
        file: BoardFile,
        operation: &str,
    ) -> Result<(), BoardFileError> {
        let Some(problem) = self.read_problem(project, file) else {
            return Ok(());
        };
        tracing::warn!(
            "[BOARD_CONFIG] {operation} refused: {} was left as it is. {}",
            file.name(),
            problem.reason(Text::english)
        );
        Err(problem.refusal(file))
    }

    /// The file as it stands, to change it.
    pub(super) fn existing_for_write(
        &mut self,
        project: &Path,
        file: BoardFile,
    ) -> Result<Values, BoardFileError> {
        let existing = self.read_object(project, file);
        let existing = existing.map_err(|problem| problem.refusal(file))?;
        Ok(existing.map_or_else(|| empty_config(file), Arc::unwrap_or_clone))
    }

    pub(super) fn exists(&mut self, project: &Path) -> bool {
        if let Some(file) = self.host_file(project) {
            return file.is_too_large
                || file
                    .content
                    .text()
                    .is_some_and(|content| !is_blank(content));
        }
        let path = self.path_of(project, BoardFile::Team);
        path.is_ok_and(|path| self.is_there(&path))
    }

    /// The hash of a file's text, or None when it cannot be read.
    pub(super) fn hash_of(&mut self, project: &Path, file: BoardFile) -> Option<String> {
        if file == BoardFile::Team
            && let Some(host_file) = self.host_file(project)
        {
            let content = host_file
                .content
                .text()
                .filter(|content| !content.is_empty());
            return content.map(hash_text);
        }
        self.local_text(project, file).map(|raw| hash_text(&raw))
    }

    /// Whether the file holds what would be written, and the hash of its text.
    pub(super) fn matches(
        &mut self,
        project: &Path,
        file: BoardFile,
        config: &Values,
    ) -> (bool, Option<String>) {
        let raw = if file == BoardFile::Team
            && let Some(host_file) = self.host_file(project)
        {
            host_file.content.text().map(str::to_owned)
        } else {
            self.local_text(project, file)
        };
        match raw {
            Some(raw) => {
                let hash = hash_text(&raw);
                let is_same = !raw.starts_with('\u{feff}')
                    && self
                        .parse(project, file, raw)
                        .is_ok_and(|parsed| config_matches(&parsed.config, config));
                (is_same, Some(hash))
            }
            None => (false, None),
        }
    }

    /// The team's file, or None when it is not there or cannot be read.
    pub(super) fn load_team(&mut self, project: &Path) -> Option<Arc<Values>> {
        self.load(project, BoardFile::Team)
    }

    pub(super) fn load_local(&mut self, project: &Path) -> Option<Arc<Values>> {
        self.load(project, BoardFile::Local)
    }

    pub(super) fn load(&mut self, project: &Path, file: BoardFile) -> Option<Arc<Values>> {
        let is_active = self.is_active_path(project);
        let known = match file {
            BoardFile::Team => &self.state.team,
            BoardFile::Local => &self.state.local,
        };
        if is_active && let Some(known) = known {
            return known.clone();
        }
        let config = self.text_to_load(project, file).and_then(|raw| {
            let parsed = self.parse(project, file, raw).ok()?;
            let migrated = parsed.migrated.get_or_insert_with(|| {
                let mut config = Values::clone(&parsed.config);
                migrate_board_column_fields(&mut config);
                Arc::new(config)
            });
            Some(Arc::clone(migrated))
        });
        if is_active {
            let known = match file {
                BoardFile::Team => &mut self.state.team,
                BoardFile::Local => &mut self.state.local,
            };
            *known = Some(config.clone());
        }
        config
    }

    /// A text that was read before is still used while its host is away.
    fn text_to_load(&mut self, project: &Path, file: BoardFile) -> Option<String> {
        if file == BoardFile::Local || self.host_file(project).is_none() {
            return self.local_text(project, file);
        }
        self.request_unread_host_file(project);
        let host_file = self.host_file(project)?;
        match &host_file.content {
            HostText::Present(content) if !host_file.is_too_large => Some(content.clone()),
            _ => None,
        }
    }

    pub(super) fn effective(&mut self, project: &Path) -> Option<Arc<Values>> {
        let team = self.load_team(project)?;
        let Some(local) = self.load_local(project) else {
            return Some(team);
        };
        let files = self.state.parsed.entry(project.to_path_buf()).or_default();
        if let Some([merged_team, merged_local, merged]) = &files.merged
            && Arc::ptr_eq(merged_team, &team)
            && Arc::ptr_eq(merged_local, &local)
        {
            return Some(Arc::clone(merged));
        }
        let merged = Arc::new(merge_board_configs(&team, &local));
        files.merged = Some([team, local, Arc::clone(&merged)]);
        Some(merged)
    }

    /// None also for a value that is no text and names no branch. The original hands that on as it is.
    pub(super) fn default_base_branch(&mut self, project: &Path) -> Option<String> {
        let config = self.effective(project)?;
        text(config.get("defaultBaseBranch")).map(str::to_owned)
    }

    pub(super) fn stop_script(&mut self, project: &Path) -> Option<String> {
        let config = self
            .effective(project)
            .or_else(|| self.load_local(project))?;
        let script = trim(text(config.get("stopScript"))?);
        (!script.is_empty()).then(|| script.to_owned())
    }

    pub(super) fn serve(&mut self, project: &Path) -> Option<BoardServeConfig> {
        let config = self
            .effective(project)
            .or_else(|| self.load_local(project))?;
        read_serve_config(config.get("serve"))
    }

    pub(super) fn board_profiles(&mut self, project: Option<&Path>) -> Vec<Values> {
        let project = project
            .map(Path::to_path_buf)
            .or_else(|| self.active_project());
        let config = project.and_then(|project| self.effective(&project));
        list_of(config.as_deref(), "profiles")
    }

    pub(super) fn shortcuts(&mut self, project: &Path) -> Vec<Values> {
        let team = list_of(self.load_team(project).as_deref(), "shortcuts");
        let local = list_of(self.load_local(project).as_deref(), "shortcuts");
        let from = |shortcut: &Values, file: BoardFile| {
            let mut shortcut = shortcut.clone();
            shortcut.insert("source".to_owned(), file.word().into());
            shortcut
        };
        let has_id = |shortcut: &Values| is_truthy(shortcut.get("id"));
        let is_same_one = |left: &Values, right: &Values| is_same(left.get("id"), right.get("id"));
        let mut shortcuts: Vec<Values> = team
            .iter()
            .map(|shortcut| {
                let own = local
                    .iter()
                    .find(|own| has_id(shortcut) && is_same_one(own, shortcut));
                match own {
                    Some(own) => from(own, BoardFile::Local),
                    None => from(shortcut, BoardFile::Team),
                }
            })
            .collect();
        let added = local
            .iter()
            .filter(|own| !has_id(own) || !team.iter().any(|shortcut| is_same_one(shortcut, own)));
        shortcuts.extend(added.map(|own| from(own, BoardFile::Local)));
        shortcuts
    }

    pub(super) fn prompt_entries(&mut self, project: &Path) -> BoardPromptLists {
        let local = self.load_local(project);
        BoardPromptLists {
            team: list_of(self.load_team(project).as_deref(), "prompts"),
            local: local
                .filter(|local| local.contains_key("prompts"))
                .map(|local| list_of(Some(&local), "prompts")),
        }
    }
}

fn list_of(config: Option<&Values>, key: &str) -> Vec<Values> {
    objects(config.and_then(|config| config.get(key)))
        .cloned()
        .collect()
}
