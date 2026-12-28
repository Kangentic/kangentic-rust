//! What follows when a Connect dialog saves a sign-in.

use futures_util::future::{LocalBoxFuture, join_all};
use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};

use crate::renderer_failure::RendererFailures;

/// What it reads from the stores and asks of main.
pub trait SignInHost {
    /// Each pull request link asked about: the host's name while it has no sign-in, else `None`
    /// (`missingByUrl` in `src/renderer/stores/pr-sign-in-store.ts`).
    fn missing_by_url(&self) -> IndexMap<String, Option<String>>;
    /// Asks again for every link.
    fn load_sign_ins(&self) -> LocalBoxFuture<'static, ()>;
    fn current_project_id(&self) -> Option<String>;
    /// The id and the pull request link of each task on the board that has one.
    fn pull_request_links(&self) -> Vec<(String, String)>;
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
    let mut tasks = host.pull_request_links();
    tasks.retain(|(_, url)| is_connected(url));
    let reads = tasks.iter().map(|(task_id, _)| async {
        if let Err(error) = host.resolve_pr(task_id, project_id.as_deref()).await {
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
