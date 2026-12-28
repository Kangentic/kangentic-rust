//! How the commands' lookups of a pull request reach the links of the app. What each is asked with is what
//! `handleLinkPr` and `scheduleLinkTimeResolve` in `task-commands.ts` pass to `linkPRForTask`.

use std::cell::RefCell;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::app::{PullRequestLookup, PullRequests};
use kangentic_agent_core::project_context::{ContextApp, ProjectContext, PullRequestLinks};
use kangentic_artifacts::error::ArtifactError;
use kangentic_pr::linking::{PrLinkRequest, PrLinkResult};
use kangentic_pr::shared::connector::PrLookupCaller;
use kangentic_shared_types::{PRLinkStatus, Task};
use serde_json::{Value, json};

use super::bench::Log;
use super::rows::task;
use super::world::World;

/// Links every task it is asked for, and keeps what it was asked with.
#[derive(Default)]
struct Links(RefCell<Vec<PrLinkRequest>>);

impl PullRequestLinks for Links {
    fn link<'a>(
        &'a self,
        task_id: &'a str,
        request: &'a PrLinkRequest,
    ) -> LocalBoxFuture<'a, Result<PrLinkResult, ArtifactError>> {
        Box::pin(async move {
            self.0.borrow_mut().push(request.clone());
            let linked = task(&json!({ "id": task_id }));
            (request.on_linked)(&linked);
            if task_id == "fails" {
                return Err(ArtifactError::Refused("The database is busy.".to_owned()));
            }
            Ok(PrLinkResult {
                status: PRLinkStatus::Linked,
                task: Some(linked),
                message: None,
            })
        })
    }

    fn link_promoted<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        external_url: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Task>, ArtifactError>> {
        let title = [project_id, external_url, project_path].join(" ");
        Box::pin(async move { Ok(Some(task(&json!({ "id": task_id, "title": title })))) })
    }

    fn is_pull_request_url(&self, url: &str) -> bool {
        url == "https://example.org/pull/1"
    }
}

fn project_with(scene: &Value, links: &Rc<Links>, log: &Log) -> ProjectContext {
    let app = ContextApp {
        pull_requests: links.clone(),
        ..World::new(scene, log.clone()).app()
    };
    ProjectContext::of(app, "p1").unwrap().unwrap()
}

#[tokio::test]
async fn a_lookup_goes_out_with_the_settings_of_the_project() {
    let git = json!({ "prBypassCountsAsReady": true, "prAutoRefresh": true });
    let scene =
        json!({ "settings": { "git": git }, "answers": { "board base branch": "release" } });
    let (links, log) = (Rc::new(Links::default()), Log::default());
    let project = project_with(&scene, &links, &log);
    let heard = RefCell::new(Vec::new());
    let linked = |task: &Task| heard.borrow_mut().push(task.id.clone());

    let found = project
        .link("t1", PullRequestLookup::Agent, false, &linked)
        .await;
    assert_eq!(found.unwrap().status, PRLinkStatus::Linked);
    let pass = PullRequestLookup::LinkPass;
    let failed = project
        .link("fails", pass, true, &linked)
        .await
        .unwrap_err();
    assert_eq!(failed.to_string(), "The database is busy.");
    // Each is told of its change, the one that then failed too.
    assert_eq!(*heard.borrow(), ["t1", "fails"]);

    let asked = links.0.borrow();
    let callers = [
        (PrLookupCaller::Agent, false),
        (PrLookupCaller::LinkPass, true),
    ];
    assert_eq!(asked.len(), callers.len());
    for (request, (caller, keeps)) in asked.iter().zip(callers) {
        assert_eq!(request.project_id, "p1");
        assert_eq!(request.project_path.as_deref(), Some("/work/p1"));
        assert_eq!(request.default_base_branch.as_deref(), Some("release"));
        assert_eq!(request.resolve_options.lookup_caller, Some(caller));
        assert_eq!(request.resolve_options.bypass_counts_as_ready, Some(true));
        assert_eq!(request.preserve_link_on_not_found, keeps);
        assert!(request.force && request.repoll_in_flight_verdict);
        assert!(!request.bypass_throttle && request.scrollback.is_none());
    }
}

#[tokio::test]
async fn a_later_look_tells_the_app_without_a_notice() {
    let (links, log) = (Rc::new(Links::default()), Log::default());
    let project = project_with(&json!({}), &links, &log);
    let found = project
        .link("t1", PullRequestLookup::Agent, false, &|_| {})
        .await;
    found.unwrap();
    drop(project);
    log.take();

    let request = links.0.borrow()[0].clone();
    (request.on_repoll_linked.unwrap())(&task(&json!({ "id": "t1" })));
    // As the recording of `onTaskPrLinkChanged` has it.
    assert_eq!(
        log.take(),
        [
            json!(["push", "task:prLinkChanged", "p1"]),
            json!(["board event", { "change": "task-updated", "ids": ["t1"], "projectId": "p1" }]),
        ]
    );
}

#[tokio::test]
async fn a_promoted_item_is_linked_in_its_own_project() {
    let project = project_with(&json!({}), &Rc::default(), &Log::default());
    let url = "https://example.org/pull/1";
    assert!(project.is_pull_request_url(url));
    assert!(!project.is_pull_request_url("https://example.org/issues/1"));
    let linked = project.link_promoted("t1", url, "/work/p1").await;
    let linked = linked.unwrap().unwrap();
    assert_eq!(linked.title, format!("p1 {url} /work/p1"));
}
