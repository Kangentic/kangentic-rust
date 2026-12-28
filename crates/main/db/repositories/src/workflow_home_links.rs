//! Who removes a deleted task's links when its workflow lives in another project (`workflow-home-links.ts`). The
//! task repository has only its own project's database.

use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_shared_types::Task;

type Remover = Arc<dyn Fn(&Task) -> Result<(), Box<dyn Error + Send + Sync>> + Send + Sync>;

/// The app has one of these, and its workflow service sets the remover when it starts.
#[derive(Default)]
pub struct WorkflowHomeLinks(Mutex<Option<Remover>>);

impl WorkflowHomeLinks {
    pub fn set_remover(
        &self,
        remover: impl Fn(&Task) -> Result<(), Box<dyn Error + Send + Sync>> + Send + Sync + 'static,
    ) {
        self.replace(Some(Arc::new(remover)));
    }

    pub fn clear_remover(&self) {
        self.replace(None);
    }

    /// Removes the links of a task in its workflow's home. Does nothing when no remover is set.
    ///
    /// # Errors
    /// What the remover failed with.
    pub fn remove(&self, task: &Task) -> Result<(), Box<dyn Error + Send + Sync>> {
        // Not under the lock, so the remover may set another.
        let remover = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        remover.map_or(Ok(()), |remover| remover(task))
    }

    fn replace(&self, remover: Option<Remover>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = remover;
    }
}
