//! Which platform answers, against what `fixtures/record-registry.ts` recorded with the four real ones.

use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_boards_shared::error::{BoardError, DefectKind};
use kangentic_git_core::Git;
use kangentic_shared_types::{Number, PRCheck, PRCheckStatus, PRCreateBlock};
use serde_json::{Value, json};

use super::{Platforms, PullRequestHeadLocation, PullRequestRegistry};
use crate::PrError;
use crate::adapters::{azure_devops, bitbucket, github, gitlab};
use crate::report::PrReporter;
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrResolveOptions, Supported,
};
use crate::shared::remotes::{GitRemote, Remotes};
use crate::test_support::NoReports;
use crate::test_support::play::{Step, World, failure_of, outcome_of, replay_with};

async fn registry(world: Arc<World>, git: Git) -> PullRequestRegistry {
    let platforms = Platforms {
        github: github::tests::connector(world.clone(), git.clone()).await,
        azure_devops: azure_devops::tests::connector(world.clone(), git.clone()).await,
        gitlab: gitlab::tests::connector(world.clone(), git.clone()).await,
        bitbucket: bitbucket::tests::connector(world.clone(), git).await,
    };
    PullRequestRegistry::new(
        platforms,
        world,
        Arc::new(PrReporter::new(Arc::new(NoReports))),
    )
}

/// `step` of the recorder.
async fn answer(
    registry: &PullRequestRegistry,
    step: &Step,
    world: &World,
) -> Result<Value, PrError> {
    let here = world.repository();
    let text = || step.given::<String>(0);
    let input = PrCreateInput {
        head: "work".to_owned(),
        base: "main".to_owned(),
        title: "T".to_owned(),
        body: "B".to_owned(),
        draft: false,
    };
    Ok(match step.method.as_str() {
        "text" => {
            let text = text();
            let detected = registry.detect_pr(&text);
            let detected =
                detected.map(|found| json!({ "url": found.url, "number": found.number }));
            let promoted = registry.promoted_pull_request_fields(Some(&text));
            let fields =
                |found: DetectedPr| json!({ "pr_url": found.url, "pr_number": found.number });
            json!({
                "command": registry.matches_pr_command(&text),
                "detected": detected,
                "isPullRequest": registry.is_connector_pull_request_url(&text),
                "promoted": promoted.map(fields),
            })
        }
        "foreign" => json!([
            registry.is_foreign_pull_request(&text(), None),
            registry.is_foreign_pull_request(&text(), Some(&[])),
            registry.pull_request_is_foreign_to(&text(), here).await,
        ]),
        "by url" => {
            let url = text();
            let looking = registry.resolve_pr_by_url(&url, here, PrResolveOptions::default());
            json!(looking.await?.map(|found| found.url))
        }
        "verifies" => registry.commit_anchor_self_verifies(here).await.into(),
        "commit page" => {
            let links = registry.commit_web_links(here).await;
            json!(links.map(|links| (links.provider_name, links.url("abc"))))
        }
        "head" => match registry.pull_request_head_location(here, &text()).await {
            None => Value::Null,
            Some(PullRequestHeadLocation::Remote(name)) => json!({ "remote": name }),
            Some(PullRequestHeadLocation::Url(url)) => json!({ "url": url }),
        },
        "belongs" => registry
            .pull_request_belongs_to_repo(here, &text())
            .await
            .into(),
        "checks" => {
            let url = step.given::<Option<String>>(1);
            json!(
                registry
                    .list_pr_checks(here, step.given(0), url.as_deref())
                    .await?
            )
        }
        "log" => {
            let (check, url) = (step.given(0), step.given::<Option<String>>(1));
            let number = Number::from(7);
            json!(
                registry
                    .fetch_pr_check_log(here, number, &check, 100, url.as_deref())
                    .await?
            )
        }
        "availability" => {
            let found = registry.create_pull_request_availability(here).await;
            json!({ "canCreate": found.can_create, "blocked": found.blocked })
        }
        "create" => {
            let created = registry.create_pull_request(here, &input).await?;
            json!({ "number": created.number, "url": created.url })
        }
        "sign-ins" => {
            let urls: Vec<String> = step
                .given
                .iter()
                .map(|url| url.as_str().unwrap().to_owned())
                .collect();
            let missing = registry.pull_request_sign_ins_missing(&urls).await;
            let mut missing: Vec<(String, String)> = missing.into_iter().collect();
            missing.sort();
            json!(missing)
        }
        other => panic!("{other}"),
    })
}

async fn run(registry: &PullRequestRegistry, step: &Step, world: &World) -> Value {
    outcome_of(answer(registry, step, world).await, failure_of)
}

#[tokio::test]
async fn recognizes_a_command_and_an_address() {
    replay_with("registry-text", registry, run).await;
}

#[tokio::test]
async fn knows_which_platform_owns_a_repository() {
    replay_with("registry-repository", registry, run).await;
}

#[tokio::test]
async fn asks_the_platform_of_the_first_remote() {
    replay_with("registry-lookups", registry, run).await;
}

/// A platform that knows its addresses and nothing more.
struct Bare;

impl PrConnector for Bare {
    fn name(&self) -> &'static str {
        "bare"
    }

    fn matches_remote(&self, _: &[String]) -> bool {
        true
    }

    fn matches_command(&self, _: &str) -> bool {
        false
    }

    fn extract(&self, _: &str) -> Option<DetectedPr> {
        None
    }
}

/// Each question a platform may lack. `None` is what makes the app leave that platform alone.
#[test]
fn a_platform_says_of_each_thing_it_cannot_do_that_it_cannot() {
    let options = PrResolveOptions::default();
    let number = Number::from(1);
    let check = PRCheck {
        id: "1".to_owned(),
        name: "build".to_owned(),
        group: None,
        url: String::new(),
        status: PRCheckStatus::Failed.into(),
        has_log: true,
    };
    let input = PrCreateInput::default();
    assert!(
        Bare.resolve_for_branch("/repo", "work", None, options)
            .is_none()
    );
    assert!(Bare.resolve_by_number("/repo", number, options).is_none());
    assert!(Bare.resolve_by_url("url", "/repo", options).is_none());
    assert!(
        Bare.resolve_by_commit("/repo", "abc", None, options)
            .is_none()
    );
    assert!(!Bare.verifies_commit_ownership());
    assert!(Bare.pull_request_repository("url").is_none());
    assert!(Bare.remote_repository("url").is_none());
    assert!(Bare.head_repository_url("origin", "fork/repo").is_none());
    assert!(Bare.commit_web_url(&["url".to_owned()], "abc").is_none());
    assert!(Bare.list_checks("/repo", number).is_none());
    assert!(Bare.fetch_check_log("/repo", number, &check, 10).is_none());
    assert!(Bare.create_pull_request("/repo", &input).is_none());
    assert!(Bare.create_blocked_reason("/repo").is_none());
    assert!(Bare.sign_in_missing_for("url").is_none());
}

/// A platform whose two questions about a new pull request break.
struct Breaks;

fn broken() -> PrError {
    PrError::Board(BoardError::Defect {
        kind: DefectKind::Type,
        message: "made up".to_owned(),
    })
}

impl PrConnector for Breaks {
    fn name(&self) -> &'static str {
        "breaks"
    }

    fn matches_remote(&self, _: &[String]) -> bool {
        true
    }

    fn matches_command(&self, _: &str) -> bool {
        false
    }

    fn extract(&self, _: &str) -> Option<DetectedPr> {
        Some(DetectedPr {
            url: "https://example.com/pull/1".to_owned(),
            number: Number::from(1),
        })
    }

    fn create_pull_request<'call>(
        &'call self,
        _: &'call str,
        _: &'call PrCreateInput,
    ) -> Supported<'call, PrCreated> {
        Some(Box::pin(async { Err(broken()) }))
    }

    fn create_blocked_reason<'call>(
        &'call self,
        _: &'call str,
    ) -> Supported<'call, Option<PRCreateBlock>> {
        Some(Box::pin(async { Err(broken()) }))
    }

    fn sign_in_missing_for<'call>(&'call self, _: &'call str) -> Supported<'call, Option<String>> {
        Some(Box::pin(async { Err(broken()) }))
    }
}

struct OneRemote;

impl Remotes for OneRemote {
    fn read_remotes<'call>(
        &'call self,
        _: &'call str,
    ) -> BoxFuture<'call, Option<Arc<[GitRemote]>>> {
        Box::pin(async {
            let origin = GitRemote {
                name: "origin".to_owned(),
                url: "https://example.com/dev/repo.git".to_owned(),
            };
            Some(vec![origin].into())
        })
    }
}

#[derive(Default)]
struct Stages(Mutex<Vec<String>>);

impl ErrorReports for Stages {
    fn report_handled_error(&self, _: &Caught, details: ReportDetails) -> bool {
        self.0.lock().unwrap().push(details.tags["stage"].clone());
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// The user can still try to open a pull request, and nobody is told to sign in because of a defect.
#[tokio::test]
async fn a_question_about_a_new_pull_request_that_breaks_is_reported_and_blocks_nothing() {
    let stages = Arc::new(Stages::default());
    let registry = PullRequestRegistry::of(
        vec![Arc::new(Breaks)],
        Arc::new(OneRemote),
        Arc::new(PrReporter::new(stages.clone())),
    );
    let availability = registry.create_pull_request_availability("/repo").await;
    assert!(availability.can_create);
    assert!(availability.blocked.is_none());
    let urls = ["https://example.com/pull/1".to_owned()];
    assert!(
        registry
            .pull_request_sign_ins_missing(&urls)
            .await
            .is_empty()
    );
    assert_eq!(
        *stages.0.lock().unwrap(),
        ["create_blocked_reason", "sign_in_missing"]
    );
}
