//! Long work the app can stop between two of its steps (`runJob` of `index-methods.ts`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use crate::lock;

#[derive(Default)]
struct Known {
    running: HashSet<String>,
    cancelled: HashSet<String>,
}

/// The jobs that run, by the name the app gave them.
#[derive(Clone, Default)]
pub struct Jobs(Arc<Mutex<Known>>);

impl Jobs {
    /// Stops a job. One that does not run is not remembered, so a name can be used again.
    pub fn cancel(&self, job_id: &str) {
        let mut known = lock(&self.0);
        if known.running.contains(job_id) {
            known.cancelled.insert(job_id.to_owned());
        }
    }

    /// Notes a job for as long as the result is there. Work without a name cannot be stopped.
    #[must_use]
    pub fn begin(&self, job_id: Option<&str>) -> Job {
        // The original takes an empty name for none.
        let job_id = job_id.filter(|job_id| !job_id.is_empty());
        if let Some(job_id) = job_id {
            lock(&self.0).running.insert(job_id.to_owned());
        }
        Job {
            jobs: self.clone(),
            job_id: job_id.map(str::to_owned),
        }
    }
}

pub struct Job {
    jobs: Jobs,
    job_id: Option<String>,
}

impl Job {
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.job_id
            .as_ref()
            .is_some_and(|job_id| lock(&self.jobs.0).cancelled.contains(job_id))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(job_id) = &self.job_id {
            let mut known = lock(&self.jobs.0);
            known.running.remove(job_id);
            known.cancelled.remove(job_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_stops_only_a_job_that_runs() {
        let jobs = Jobs::default();
        jobs.cancel("sweep");
        let job = jobs.begin(Some("sweep"));
        let other = jobs.begin(Some("other"));
        assert!(!job.is_cancelled());
        jobs.cancel("sweep");
        assert!(job.is_cancelled());
        assert!(!other.is_cancelled());
        drop(job);
        assert!(!jobs.begin(Some("sweep")).is_cancelled());

        let unnamed = [jobs.begin(None), jobs.begin(Some(""))];
        jobs.cancel("");
        assert!(unnamed.iter().all(|job| !job.is_cancelled()));
    }
}
