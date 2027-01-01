//! `task-profile.ts`: the Board Profile a task runs with.

use kangentic_shared_domain::js;
use kangentic_shared_types::BoardProfile;
use kangentic_transition_engine::spawn::column_strategy::find_task_profile;

use crate::app::Failure;

/// `boardConfigManager`, as far as this crate asks it.
pub trait BoardProfileList {
    /// `getBoardProfiles`. Without a folder, those of the project the board has open.
    ///
    /// # Errors
    /// When the board's file cannot be read.
    fn list(&self, project_path: Option<&str>) -> Result<Vec<BoardProfile>, Failure>;
}

/// `loadTaskProfile`. `None` for a task without one, and when the profiles cannot be read.
#[must_use]
pub fn load_task_profile(
    profiles: &dyn BoardProfileList,
    task_id: &str,
    profile_id: Option<&str>,
    project_path: Option<&str>,
) -> Option<BoardProfile> {
    let profile_id = profile_id.filter(|id| !id.is_empty())?;
    let listed = match profiles.list(project_path) {
        Ok(listed) => listed,
        Err(error) => {
            tracing::warn!(
                "[task-profile] Could not read Board Profiles for task {}: {error}",
                js::first_units(task_id, 8)
            );
            return None;
        }
    };
    find_task_profile(&listed, Some(profile_id), Some(task_id)).cloned()
}
