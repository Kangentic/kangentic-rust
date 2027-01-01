//! `session-resume-controllers.ts`: the resumes that are under way, so that a pause can call them off.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_automations::AbortController;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::ResumeControllers;

#[derive(Debug, Default)]
struct Running {
    count: u64,
    by_task: HashMap<String, Vec<(u64, AbortController)>>,
}

/// A clone is the same one.
#[derive(Debug, Clone, Default)]
pub struct ResumesInFlight(Rc<RefCell<Running>>);

/// One resume, until this is dropped (`releaseResumeController`).
#[derive(Debug)]
#[must_use = "the resume is over when this is dropped"]
pub struct ResumeInFlight {
    resumes: ResumesInFlight,
    task_id: String,
    number: u64,
}

impl ResumesInFlight {
    /// `registerResumeController`
    pub fn register(&self, task_id: &str, controller: AbortController) -> ResumeInFlight {
        let mut running = self.0.borrow_mut();
        running.count += 1;
        let number = running.count;
        let of_task = running.by_task.entry(task_id.to_owned()).or_default();
        of_task.push((number, controller));
        ResumeInFlight {
            resumes: self.clone(),
            task_id: task_id.to_owned(),
            number,
        }
    }

    /// `abortInFlightResume`
    pub fn abort(&self, task_id: &str) {
        let of_task = self.0.borrow().by_task.get(task_id).cloned();
        for (_, controller) in of_task.unwrap_or_default() {
            controller.abort();
        }
    }

    /// `isResumeInFlight`
    #[must_use]
    pub fn is_in_flight(&self, task_id: &str) -> bool {
        self.0.borrow().by_task.contains_key(task_id)
    }
}

impl ResumeControllers for ResumesInFlight {
    fn register(&self, task_id: &str, controller: &AbortController) -> Box<dyn Any> {
        Box::new(Self::register(self, task_id, controller.clone()))
    }
}

impl Drop for ResumeInFlight {
    fn drop(&mut self) {
        let mut running = self.resumes.0.borrow_mut();
        if let Some(of_task) = running.by_task.get_mut(&self.task_id) {
            of_task.retain(|(number, _)| *number != self.number);
            if of_task.is_empty() {
                running.by_task.remove(&self.task_id);
            }
        }
    }
}
