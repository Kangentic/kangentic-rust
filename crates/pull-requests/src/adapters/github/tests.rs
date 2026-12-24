//! The connector against what `fixtures/record-github.ts` recorded, over the same scripted `gh` and git.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use kangentic_boards_github_linear::github::{GitHubClient, GitHubParts};
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{Number, PRCheck, PRCheckStatus};
use serde::Deserialize;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{GitHubConnector, GitHubConnectorParts};
use crate::shared::connector::{PrConnector as _, PrCreateInput, PrResolveOptions};
use crate::shared::errors::PrError;
use crate::test_support::ScriptedGit;
use crate::test_support::play::{Step, World, created_json, play, resolved_json};

struct Rig {
    connector: GitHubConnector,
    world: Arc<World>,
    folder: TempDir,
}

fn rig(world: &Arc<World>, git: ScriptedGit) -> Rig {
    let folder = tempfile::tempdir().unwrap();
    let client = GitHubClient::new(GitHubParts {
        commands: world.clone(),
        http: world.clone(),
        clock: world.clone(),
        reports: world.clone(),
    });
    let connector = GitHubConnector::new(GitHubConnectorParts {
        client: Arc::new(client),
        git: git.git,
        remotes: world.clone(),
        clock: world.clone(),
        files: Arc::new(SystemFiles),
        temp_directory: folder.path().to_str().unwrap().to_owned(),
    });
    Rig {
        connector,
        world: world.clone(),
        folder,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    lookup_caller: Option<String>,
    bypass_counts_as_ready: Option<bool>,
}

fn options(step: &Step, index: usize) -> PrResolveOptions {
    step.given::<Option<Options>>(index)
        .map_or_else(PrResolveOptions::default, |options| {
            // It only names the asker in a report, and what is asked does not change.
            assert!(matches!(
                options.lookup_caller.as_deref(),
                None | Some("refresh_poll")
            ));
            PrResolveOptions {
                lookup_caller: None,
                bypass_counts_as_ready: options.bypass_counts_as_ready,
            }
        })
}

async fn run(rig: &Rig, step: &Step) -> Result<Value, PrError> {
    let (connector, here) = (&rig.connector, rig.world.repository());
    let text = |index| step.given::<Option<String>>(index);
    match step.method.as_str() {
        "branch" => {
            let (branch, base) = (text(0).unwrap(), text(1));
            let asking = connector.resolve_for_branch(here, &branch, base.as_deref(), options(step, 2));
            asking.unwrap().await.map(resolved_json)
        }
        "number" => {
            let asking = connector.resolve_by_number(here, step.given(0), options(step, 1));
            asking.unwrap().await.map(resolved_json)
        }
        "readiness" => {
            let asking = connector.resolve_by_number(here, step.given(0), options(step, 1));
            let found = asking.unwrap().await?;
            Ok(json!(found.and_then(|found| found.merge_readiness)))
        }
        "commit" => {
            let (sha, hint) = (text(0).unwrap(), text(1));
            let asking = connector.resolve_by_commit(here, &sha, hint.as_deref(), options(step, 2));
            asking.unwrap().await.map(resolved_json)
        }
        "url" => {
            let url = text(0).unwrap();
            let asking = connector.resolve_by_url(&url, here, options(step, 1));
            asking.unwrap().await.map(resolved_json)
        }
        "checks" => {
            let asking = connector.list_checks(here, step.given(0));
            asking.unwrap().await.map(|checks| json!(checks))
        }
        "log" => {
            let check = PRCheck {
                id: String::new(),
                name: String::new(),
                group: None,
                url: text(0).unwrap(),
                status: PRCheckStatus::Failed.into(),
                has_log: true,
            };
            let asking = connector.fetch_check_log(here, Number::from(1), &check, step.given(1));
            asking.unwrap().await.map(|log| json!(log))
        }
        "create" => {
            let input = step.given::<Value>(0);
            let field = |name: &str| input[name].as_str().unwrap().to_owned();
            let input = PrCreateInput {
                head: field("head"),
                base: field("base"),
                title: field("title"),
                body: field("body"),
                draft: input["draft"].as_bool().unwrap(),
            };
            let created = connector.create_pull_request(here, &input).unwrap().await;
            // The file with the description is gone, whatever came of it.
            assert_eq!(rig.folder.path().read_dir().unwrap().count(), 0);
            created.map(|created| created_json(&created))
        }
        other => panic!("{other}"),
    }
}

async fn replay(recording: &str) {
    for case in cases(recording) {
        play(&case, rig, run).await;
    }
}

fn cases(recording: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), recording)
}

#[tokio::test]
async fn judges_whether_it_can_merge() {
    replay("github-readiness").await;
}

#[tokio::test]
async fn reads_who_may_pass_a_ruleset_and_remembers_it() {
    replay("github-ruleset-bypass").await;
}

#[tokio::test]
async fn finds_a_pull_request() {
    replay("github-pull-request").await;
}

#[tokio::test]
async fn finds_the_pull_request_of_a_commit() {
    replay("github-commit").await;
}

#[tokio::test]
async fn reads_checks_and_their_logs() {
    replay("github-checks").await;
}

#[tokio::test]
async fn creates_a_pull_request() {
    replay("github-create-pull-request").await;
}

#[tokio::test]
async fn reads_addresses_and_terminal_text() {
    for case in cases("github-text") {
        let text: String = case.argument(0);
        let remotes = [text.clone()];
        play_text(&case, &text, &remotes);
    }
}

fn play_text(case: &Case, text: &str, remotes: &[String]) {
    let world = World::empty();
    let Rig { connector, .. } = rig(&world, ScriptedGit::local(|line| panic!("{line}")));
    let extracted = connector
        .extract(text)
        .map(|found| json!({ "url": found.url, "number": found.number }));
    case.assert_returns(&json!({
        "remote": connector.matches_remote(remotes),
        "command": connector.matches_command(text),
        "extract": extracted,
        "commit": connector.commit_web_url(remotes, "abc"),
        "pullRequest": connector.pull_request_repository(text).unwrap(),
        "repository": connector.remote_repository(text).unwrap(),
        "head": connector.head_repository_url(text, "fork/web"),
    }));
}
