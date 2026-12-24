//! The saved prompts of a project, from its two board files.
//!
//! The original also reads the prompts that versions before 0.74.0 kept in the project's settings. The port
//! takes no older data, so a Personal file without prompts has none.

use std::sync::{Mutex, PoisonError};

use kangentic_i18n::Locale;
use kangentic_shared_content::board::prompts::{apply_board_prompt_change, normalize_board_prompt_entries};
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptEntry, BoardPromptFiles, BoardPromptScope,
};
use serde_json::Value;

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

    /// Tells every window that the prompts of this project changed: `BOARD_CONFIG_PROMPTS_CHANGED`.
    fn notify_prompts_changed(&self, project_path: &str);
}

/// Both lists of a project, without what is no prompt.
pub fn read_project_prompt_files(host: &impl PromptFilesHost, project_path: &str) -> BoardPromptFiles {
    let raw = host.prompt_entries(project_path);
    BoardPromptFiles {
        team: normalize_board_prompt_entries(&raw.team),
        local: normalize_board_prompt_entries(&raw.local),
    }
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
    let files = read_project_prompt_files(host, project_path);
    let result = apply_board_prompt_change(&files, change, locale);
    let BoardPromptChangeResult::Ok { files: changed, .. } = &result else {
        return Ok(result);
    };
    let team = (BoardPromptScope::Team, &files.team, &changed.team);
    let local = (BoardPromptScope::Personal, &files.local, &changed.local);
    let team_growth = i128::from(changed.team.len() as u64) - i128::from(files.team.len() as u64);
    let local_growth = i128::from(changed.local.len() as u64) - i128::from(files.local.len() as u64);
    let writes = if local_growth > team_growth {
        [local, team]
    } else {
        [team, local]
    };
    let mut has_written = false;
    for (scope, before, after) in writes {
        if before != after {
            host.save_prompts(project_path, scope, after)?;
            has_written = true;
        }
    }
    drop(changing);
    if has_written {
        host.notify_prompts_changed(project_path);
    }
    Ok(result)
}
