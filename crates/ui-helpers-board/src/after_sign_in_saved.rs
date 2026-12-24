//! What follows when a Connect dialog saves a sign-in.

use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, HandledErrorContexts};
use kangentic_shared_types::Task;

use crate::renderer_failure::RendererFailures;

/// What it reads from the stores and asks of main.
pub trait SignInHost {
    /// Each pull request link asked about: the host's name while it has no sign-in, else `None`
    /// (`missingByUrl` in `src/renderer/stores/pr-sign-in-store.ts`).
    fn missing_by_url(&self) -> IndexMap<String, Option<String>>;
    /// Asks again for every link.
    fn load_sign_ins(&self) -> LocalBoxFuture<'static, ()>;
    fn current_project_id(&self) -> Option<String>;
    /// The tasks on the board.
    fn tasks(&self) -> Vec<Task>;
    /// Reads a task's pull request again.
    fn resolve_pr(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
}

/// Asks again which hosts have no sign-in, so a tip's Connect line goes. Then reads the pull request of every
/// task on the board whose host just got one, so it need not wait for the next refresh.
pub async fn after_sign_in_saved(host: &impl SignInHost, failures: &RendererFailures) {
    let before = host.missing_by_url();
    host.load_sign_ins().await;
    let after = host.missing_by_url();
    let is_connected = |url: &str| {
        let was_missing = before.get(url).is_some_and(Option::is_some);
        was_missing && after.get(url).is_some_and(Option::is_none)
    };
    if !before.keys().any(|url| is_connected(url)) {
        return;
    }
    let project_id = host.current_project_id();
    let mut tasks = host.tasks();
    tasks.retain(|task| task.pr_url.as_deref().is_some_and(is_connected));
    let reads = tasks.iter().map(|task| async {
        if let Err(error) = host.resolve_pr(&task.id, project_id.as_deref()).await {
            failures.report_renderer_failure(
                "pr-sign-in",
                "resolve",
                &error,
                HandledErrorContexts::default(),
            );
        }
    });
    join_all(reads).await;
}
