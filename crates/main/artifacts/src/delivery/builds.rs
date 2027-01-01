//! Which version an agent's turn is building, so that the saves of one turn stay one version.

use std::sync::Mutex;

use indexmap::IndexMap;

const MAX_OPEN_BUILDS: usize = 500;

/// A turn of a session: the session and when the turn began.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildTurn {
    pub session_id: String,
    pub turn_started_at: i64,
}

/// The turn a save belongs to, or `None` for a save outside every turn.
#[must_use]
pub fn build_turn_of(
    session_id: Option<&str>,
    turn_started_at: impl FnOnce(&str) -> Option<i64>,
) -> Option<BuildTurn> {
    let session_id = session_id.filter(|id| !id.is_empty())?;
    Some(BuildTurn {
        session_id: session_id.to_owned(),
        turn_started_at: turn_started_at(session_id)?,
    })
}

#[derive(PartialEq, Eq, Hash)]
struct BuildKey {
    project_id: String,
    task_id: String,
    artifact_id: String,
}

impl BuildKey {
    fn new(project_id: &str, task_id: &str, artifact_id: &str) -> Self {
        Self {
            project_id: project_id.to_owned(),
            task_id: task_id.to_owned(),
            artifact_id: artifact_id.to_owned(),
        }
    }
}

/// The versions that are still being built. The app has one.
#[derive(Default)]
pub struct ArtifactBuilds(Mutex<IndexMap<BuildKey, (BuildTurn, u32)>>);

impl ArtifactBuilds {
    /// The version this turn already made of the artifact, which its next save replaces.
    #[must_use]
    pub fn version_for(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        turn: Option<&BuildTurn>,
    ) -> Option<u32> {
        let builds = crate::lock(&self.0);
        let (open, version) = builds.get(&BuildKey::new(project_id, task_id, artifact_id))?;
        (Some(open) == turn).then_some(*version)
    }

    pub fn note_save(
        &self,
        project_id: &str,
        task_id: &str,
        artifact_id: &str,
        turn: Option<&BuildTurn>,
        version: u32,
    ) {
        let Some(turn) = turn else { return };
        let key = BuildKey::new(project_id, task_id, artifact_id);
        let mut builds = crate::lock(&self.0);
        builds.shift_remove(&key);
        builds.insert(key, (turn.clone(), version));
        while builds.len() > MAX_OPEN_BUILDS {
            builds.shift_remove_index(0);
        }
    }

    /// Ends the build of an artifact, so that its next save is a new version.
    pub fn close(&self, project_id: &str, task_id: &str, artifact_id: &str) {
        crate::lock(&self.0).shift_remove(&BuildKey::new(project_id, task_id, artifact_id));
    }

    /// Ends every build of a task.
    pub fn close_task(&self, project_id: &str, task_id: &str) {
        crate::lock(&self.0)
            .retain(|key, _| key.project_id != project_id || key.task_id != task_id);
    }
}
