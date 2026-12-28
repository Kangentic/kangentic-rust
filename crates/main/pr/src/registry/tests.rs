//! Which platform answers, against what `fixtures/record-registry.ts` recorded with the four real ones.

use std::sync::Arc;

use kangentic_git_core::Git;
use kangentic_shared_types::Number;
use serde_json::{Value, json};

use super::{Platforms, PullRequestHeadLocation, PullRequestRegistry};
use crate::PrError;
use crate::adapters::{azure_devops, bitbucket, github, gitlab};
use crate::report::PrReporter;
use crate::shared::connector::{DetectedPr, PrCreateInput, PrResolveOptions};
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
