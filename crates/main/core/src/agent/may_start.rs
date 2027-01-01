//! Where this program may start agents and terminals and end processes.
//!
//! [`MayStart`] is the proof, and all that starts or ends one takes it. Two places have it: the test container, and a preview
//! whose launcher has put it in a job (`kangentic_run_guard::fence`). Everywhere else nobody can make one.

use std::path::Path;
use std::rc::Rc;

use kangentic_pty_lifecycle::spawn::start_gate::StartGate;
use kangentic_run_guard::{NotInAPreview, NotTheTestBox, PreviewJob, RunGuard, TestBox};

use super::agents::home_folder;
use kangentic_agent_preview_limits::agents::{PreviewAgents, mock_agent};
use kangentic_agent_preview_limits::programs::PreviewGate;

/// See the module. A copy is the same one.
#[derive(Debug, Clone, Copy)]
pub enum MayStart {
    InTestBox(TestBox),
    InPreview(PreviewJob, PreviewAgents),
}

/// Why this is neither of the two places.
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("{no_box}. And {no_preview}")]
pub struct MayNotStart {
    no_box: NotTheTestBox,
    no_preview: NotInAPreview,
}

impl MayStart {
    /// # Errors
    /// When this is neither of the two places.
    pub fn here(guard: &RunGuard) -> Result<Self, MayNotStart> {
        TestBox::here().map(Self::InTestBox).or_else(|no_box| {
            let job =
                PreviewJob::here(guard).map_err(|no_preview| MayNotStart { no_box, no_preview })?;
            Ok(Self::InPreview(job, PreviewAgents::here()))
        })
    }

    /// [`Self::here`] for the core. That of a test has no agents in the container either, unless the test asks for them, so an
    /// ordinary test finds the same core on every computer.
    pub fn of_core(guard: &RunGuard) -> Option<Self> {
        let here = Self::here(guard).ok();
        #[cfg(test)]
        let here = here.filter(|_| asked_for::agents(guard));
        here
    }

    /// The home folder that the agents have. `None` is the user's own. The mock agent has one in the preview's data.
    pub fn own_home(self, data_folder: &Path) -> Option<String> {
        matches!(self, Self::InPreview(_, PreviewAgents::Mock)).then(|| home_folder(data_folder))
    }

    /// What is asked before each start of a session.
    pub fn gate(self, guard: &RunGuard) -> Option<Rc<dyn StartGate>> {
        match self {
            Self::InTestBox(_) => None,
            Self::InPreview(_, agents) => Some(Rc::new(PreviewGate::new(
                agents,
                &mock_agent(guard.data_dir()),
            ))),
        }
    }

    /// For what a preview does not do. It connects to no SSH host, and to no relay of the phones.
    pub const fn in_test_box(self) -> Option<TestBox> {
        match self {
            Self::InTestBox(in_box) => Some(in_box),
            Self::InPreview(..) => None,
        }
    }

    /// Whether every agent that runs costs the owner tokens, so what is typed into one is looked at too.
    pub fn has_real_agents(self) -> bool {
        matches!(self, Self::InPreview(_, PreviewAgents::Real))
    }
}

/// The tests that want a core with agents.
#[cfg(test)]
pub mod asked_for {
    use std::path::PathBuf;
    use std::sync::{Mutex, PoisonError};

    use kangentic_run_guard::RunGuard;

    static DATA_FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    /// Call it before the core of `guard` is made.
    pub fn ask(guard: &RunGuard) {
        let mut folders = DATA_FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
        folders.push(guard.data_dir().to_owned());
    }

    pub fn agents(guard: &RunGuard) -> bool {
        let folders = DATA_FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
        folders.iter().any(|folder| folder == guard.data_dir())
    }
}
