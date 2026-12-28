//! The saved prompts of a project, from its two board files.
//!
//! A project can still have the prompts that an earlier version kept in its settings. They are read as its Personal
//! prompts while its Personal file has no list. The first change of a prompt moves them there.

use std::sync::{Mutex, PoisonError};

use kangentic_i18n::Locale;
use kangentic_shared_content::board::older_prompts::legacy_library_to_entries;
use kangentic_shared_content::board::prompts::{
    apply_board_prompt_change, normalize_board_prompt_entries,
};
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptEntry, BoardPromptFiles,
    BoardPromptScope,
};
use serde_json::{Map, Value};

/// The key of the older prompts in a project's settings.
const OLDER_PROMPTS: &str = "boardPrompts";

/// The `prompts` of the two board files as they are, `Null` for one that has none.
#[derive(Debug, Clone, Default)]
pub struct RawPromptEntries {
    /// `kangentic.json`
    pub team: Value,
    /// `kangentic.local.json`
    pub local: Value,
}

pub trait PromptFilesHost {
    type Failure;

    /// `getPromptEntriesForPath`
    fn prompt_entries(&self, project_path: &str) -> RawPromptEntries;

    /// `setPrompts`
    ///
    /// # Errors
    /// When the file cannot be written.
    fn save_prompts(
        &self,
        project_path: &str,
        scope: BoardPromptScope,
        entries: &[BoardPromptEntry],
    ) -> Result<(), Self::Failure>;

    /// `loadProjectOverrides`: the settings of the project's own.
    fn project_settings(&self, project_path: &str) -> Option<Map<String, Value>>;

    /// `saveProjectOverrides`, which reports its own failure.
    fn save_project_settings(&self, project_path: &str, settings: Map<String, Value>);

    /// Tells every window that the prompts of this project changed: `BOARD_CONFIG_PROMPTS_CHANGED`.
    fn notify_prompts_changed(&self, project_path: &str);
}

/// Both lists of a project, without what is no prompt.
pub fn read_project_prompt_files(
    host: &impl PromptFilesHost,
    project_path: &str,
) -> BoardPromptFiles {
    read_files(host, project_path).0
}

/// Both lists, and whether the Personal one came from the project's settings.
fn read_files(host: &impl PromptFilesHost, project_path: &str) -> (BoardPromptFiles, bool) {
    let raw = host.prompt_entries(project_path);
    let older = raw
        .local
        .is_null()
        .then(|| host.project_settings(project_path));
    let older = older.flatten().and_then(|settings| {
        let prompts = settings.get(OLDER_PROMPTS)?;
        legacy_library_to_entries(prompts)
    });
    let is_older = older.is_some();
    let files = BoardPromptFiles {
        team: normalize_board_prompt_entries(&raw.team),
        local: older.unwrap_or_else(|| normalize_board_prompt_entries(&raw.local)),
    };
    (files, is_older)
}

/// Makes one change and saves the files it is in. A refused change writes nothing.
///
/// The file that gets longer is written first. When the second write then fails, a prompt that moved is in both
/// files and not in none.
///
/// # Errors
/// When a file cannot be written.
pub fn apply_project_board_prompt_change<Host: PromptFilesHost>(
    host: &Host,
    project_path: &str,
    change: &BoardPromptChange,
    locale: Locale,
) -> Result<BoardPromptChangeResult, Host::Failure> {
    /// Held from the read of the files to their last write, so that no change is made to an older list.
    static CHANGING: Mutex<()> = Mutex::new(());
    let changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let (files, is_older) = read_files(host, project_path);
    let result = apply_board_prompt_change(&files, change, locale);
    let BoardPromptChangeResult::Ok { files: changed, .. } = &result else {
        return Ok(result);
    };
    let team = (BoardPromptScope::Team, &files.team, &changed.team);
    let local = (BoardPromptScope::Personal, &files.local, &changed.local);
    let team_growth = i128::from(changed.team.len() as u64) - i128::from(files.team.len() as u64);
    let local_growth =
        i128::from(changed.local.len() as u64) - i128::from(files.local.len() as u64);
    let writes = if local_growth > team_growth {
        [local, team]
    } else {
        [team, local]
    };
    let mut has_written = false;
    for (scope, before, after) in writes {
        // To move the older prompts there is a change of the Personal file by itself.
        if before != after || (is_older && scope == BoardPromptScope::Personal) {
            host.save_prompts(project_path, scope, after)?;
            has_written = true;
        }
    }
    if is_older
        && let Some(mut settings) = host.project_settings(project_path)
        && settings.shift_remove(OLDER_PROMPTS).is_some()
    {
        host.save_project_settings(project_path, settings);
    }
    drop(changing);
    if has_written {
        host.notify_prompts_changed(project_path);
    }
    Ok(result)
}
