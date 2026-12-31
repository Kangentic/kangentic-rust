//! The pull requests of a project's tasks, as the commands ask for them.

use std::sync::{Arc, Mutex, PoisonError};

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::CommandError;
use kangentic_agent_commands::app::{ProjectSettings, PullRequestLookup, PullRequests};
use kangentic_pr::linking::{OnLinked, PrLinkRequest};
use kangentic_pr::shared::connector::{PrLookupCaller, PrResolveOptions};
use kangentic_shared_types::{PrLinkResult, Task};

use super::ProjectContext;
use super::tasks::tell_link_changed;

impl PullRequests for ProjectContext {
    fn link<'a>(
        &'a self,
        task_id: &'a str,
        lookup: PullRequestLookup,
        keep_on_not_found: bool,
        linked: &'a dyn Fn(&Task),
    ) -> LocalBoxFuture<'a, Result<PrLinkResult, CommandError>> {
        Box::pin(async move {
            let found: Arc<Mutex<Vec<Task>>> = Arc::default();
            let heard = Arc::clone(&found);
            let on_linked: OnLinked = Arc::new(move |task| {
                heard
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(task.clone());
            });
            // A later look runs on its own, when the call that began it is long over.
            let (announcements, project_id) =
                (Arc::clone(&self.app.announcements), self.project_id.clone());
            let on_repoll_linked: OnLinked =
                Arc::new(move |task| tell_link_changed(&*announcements, &project_id, task));
            let request = PrLinkRequest {
                default_base_branch: self.default_base_branch(),
                resolve_options: PrResolveOptions {
                    lookup_caller: Some(match lookup {
                        PullRequestLookup::Agent => PrLookupCaller::Agent,
                        PullRequestLookup::LinkPass => PrLookupCaller::LinkPass,
                    }),
                    ..self.pr_resolve_options()
                },
                force: true,
                preserve_link_on_not_found: keep_on_not_found,
                repoll_in_flight_verdict: self.pr_repoll_in_flight(),
                on_repoll_linked: Some(on_repoll_linked),
                ..PrLinkRequest::new(&self.project_id, Some(&self.project_path), on_linked)
            };
            let result = self.app.pull_requests.link(task_id, &request).await;
            let found = std::mem::take(&mut *found.lock().unwrap_or_else(PoisonError::into_inner));
            found.iter().for_each(linked);
            Ok(result?)
        })
    }

    fn is_pull_request_url(&self, url: &str) -> bool {
        self.app.pull_requests.is_pull_request_url(url)
    }

    fn link_promoted<'a>(
        &'a self,
        task_id: &'a str,
        external_url: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Task>, CommandError>> {
        let pull_requests = &self.app.pull_requests;
        let linking =
            pull_requests.link_promoted(&self.project_id, task_id, external_url, project_path);
        Box::pin(async move { Ok(linking.await?) })
    }
}
