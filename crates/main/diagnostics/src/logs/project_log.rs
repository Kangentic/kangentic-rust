//! Which project the work now running is about.
//!
//! Work for many projects runs at the same time, at a start above all. The log writes each line with the name
//! of its project, and to the log of that project. The project is known where the work starts, so it is set
//! there, and every function called inside finds it here.
//!
//! The original keeps it in an `AsyncLocalStorage`, which everything started inside inherits. Here a future
//! keeps it over every `await`, and a new task or thread does not have it. Wrap what goes there in
//! [`carry_project_log`] or [`carry_project_log_into`]:
//!
//! ```
//! # use kangentic_diagnostics::logs::project_log::*;
//! # #[tokio::main(flavor = "current_thread")] async fn main() {
//! let project = ProjectLogTarget::new("kangentic", Some("/repos/kangentic"));
//! let inside = with_project_log(project, async {
//!     tokio::spawn(carry_project_log(async { current_project_log() })).await
//! });
//! assert_eq!(&*inside.await.unwrap().unwrap().name, "kangentic");
//! # }
//! ```
//!
//! Work that repeats for as long as the app runs is not wrapped as a whole, because every later round would
//! be about that project. Wrap each round.

use std::sync::Arc;

/// A project as a log line names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectLogTarget {
    pub name: Arc<str>,
    /// Its folder, where the caller has it. Without it the lines go to the log of the open project.
    pub path: Option<Arc<str>>,
}

impl ProjectLogTarget {
    #[must_use]
    pub fn new(name: &str, path: Option<&str>) -> Self {
        Self {
            name: name.into(),
            path: path.map(Into::into),
        }
    }
}

tokio::task_local! {
    static PROJECT: ProjectLogTarget;
}

/// Runs `work` as work for the project. A run inside another one hides the outer project until it ends.
pub fn run_with_project_log<T>(project: ProjectLogTarget, work: impl FnOnce() -> T) -> T {
    PROJECT.sync_scope(project, work)
}

/// [`run_with_project_log`] for a future.
pub async fn with_project_log<F: Future>(project: ProjectLogTarget, work: F) -> F::Output {
    PROJECT.scope(project, work).await
}

/// The project of the work now running, or `None` outside any run.
#[must_use]
pub fn current_project_log() -> Option<ProjectLogTarget> {
    PROJECT.try_with(ProjectLogTarget::clone).ok()
}

/// The future as work for the project that is current now, for a task of its own.
pub fn carry_project_log<F: Future>(work: F) -> impl Future<Output = F::Output> {
    let project = current_project_log();
    async move {
        match project {
            Some(project) => PROJECT.scope(project, work).await,
            None => work.await,
        }
    }
}

/// [`carry_project_log`] for a function that runs on another thread.
pub fn carry_project_log_into<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let project = current_project_log();
    move || match project {
        Some(project) => PROJECT.sync_scope(project, work),
        None => work(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name() -> Option<String> {
        current_project_log().map(|project| project.name.to_string())
    }

    fn named(name: &str) -> ProjectLogTarget {
        ProjectLogTarget::new(name, None)
    }

    #[test]
    fn a_run_has_its_project_and_leaves_none_behind() {
        assert_eq!(name(), None);
        run_with_project_log(ProjectLogTarget::new("outer", Some("/outer")), || {
            assert_eq!(
                run_with_project_log(named("inner"), name).as_deref(),
                Some("inner")
            );
            // A run that names no folder does not take the one around it.
            assert_eq!(
                run_with_project_log(named("inner"), current_project_log),
                Some(named("inner"))
            );
            assert_eq!(name().as_deref(), Some("outer"));
        });
        assert_eq!(name(), None);
    }

    #[tokio::test]
    async fn runs_at_the_same_time_keep_their_own_project() {
        let run = |project: &'static str| {
            with_project_log(named(project), async {
                tokio::task::yield_now().await;
                name()
            })
        };
        let (alpha, beta) = tokio::join!(run("alpha"), run("beta"));
        assert_eq!(
            (alpha.as_deref(), beta.as_deref()),
            (Some("alpha"), Some("beta"))
        );
        assert_eq!(name(), None);
    }

    #[tokio::test]
    async fn a_new_task_and_a_new_thread_take_the_project_along() {
        let seen = with_project_log(named("alpha"), async {
            let bare = tokio::spawn(async { name() }).await.unwrap();
            let task = tokio::spawn(carry_project_log(async { name() }))
                .await
                .unwrap();
            let thread = tokio::task::spawn_blocking(carry_project_log_into(name))
                .await
                .unwrap();
            (bare, task, thread)
        });
        assert_eq!(
            seen.await,
            (None, Some("alpha".to_owned()), Some("alpha".to_owned()))
        );
        assert_eq!(carry_project_log(async { name() }).await, None);
    }
}
