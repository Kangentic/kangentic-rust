use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_agent_launch::issue_links::*;
use kangentic_boards_shared::shared::adapter::IssueLookupResult;
use kangentic_shared_domain::issue_links::{IssueLinkServers, ParsedIssueLink};
use kangentic_shared_types::{ExternalSource, IssueLinkRefusal, IssueTracker};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::{assert_constant, each_case, finish};

const SITES: [&str; 2] = ["https://git.example.test", "https://example.test/gitlab"];

#[derive(Deserialize)]
struct Servers {
    gitlab: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Remote {
    Github {
        host: String,
        owner: String,
        repo: String,
    },
    AzureDevops {
        #[serde(rename = "org")]
        organization: String,
        project: String,
    },
}

#[derive(Deserialize, Clone)]
#[serde(tag = "status", rename_all = "kebab-case")]
enum Lookup {
    Found { title: String },
    NotFound,
    Unavailable,
}

/// The boards and remotes of a test.
#[derive(Default)]
struct Host {
    sites: Vec<String>,
    remote: Option<Remote>,
    /// `None` for a board that cannot look an issue up, and an error for one that fails.
    lookup: Option<Result<Lookup, String>>,
    /// A lookup waits here until the test lets it go on.
    gate: Option<Semaphore>,
    warming_fails: bool,
    asked: Mutex<Vec<Value>>,
    sources: Mutex<Vec<ExternalSource>>,
    reported: Mutex<Vec<(IssueLinkStage, String)>>,
}

impl Host {
    fn answering(title: &str) -> Self {
        Self {
            lookup: Some(Ok(Lookup::Found {
                title: title.to_owned(),
            })),
            ..Self::default()
        }
    }

    fn lookups(&self) -> usize {
        self.sources.lock().unwrap().len()
    }
}

impl IssueLinkHost for Host {
    type Failure = String;

    fn connected_gitlab_sites(&self) -> Vec<String> {
        self.sites.clone()
    }

    async fn warm_gitlab_sign_ins(&self) -> Result<(), String> {
        if self.warming_fails {
            Err("locked".to_owned())
        } else {
            Ok(())
        }
    }

    async fn primary_remote(&self, _project_path: &str) -> Option<IssueRemote> {
        self.asked.lock().unwrap().push(json!(["remote", "12"]));
        self.remote.as_ref().map(|remote| match remote {
            Remote::Github { host, owner, repo } => IssueRemote::Github {
                host: host.clone(),
                owner: owner.clone(),
                repo: repo.clone(),
            },
            Remote::AzureDevops {
                organization,
                project,
            } => IssueRemote::AzureDevops {
                organization: organization.clone(),
                project: project.clone(),
            },
        })
    }

    async fn get_issue(
        &self,
        source: ExternalSource,
        link: &ParsedIssueLink,
    ) -> Option<Result<IssueLookupResult, String>> {
        self.sources.lock().unwrap().push(source);
        self.asked.lock().unwrap().push(json!(["issue", link]));
        if let Some(gate) = &self.gate {
            gate.acquire().await.unwrap().forget();
        }
        let lookup = self.lookup.clone()?;
        Some(lookup.map(|lookup| match lookup {
            Lookup::Found { title } => IssueLookupResult::Found { title },
            Lookup::NotFound => IssueLookupResult::NotFound,
            Lookup::Unavailable => IssueLookupResult::Unavailable,
        }))
    }

    fn report(&self, stage: IssueLinkStage, failure: String) {
        self.reported.lock().unwrap().push((stage, failure));
    }
}

#[test]
fn says_why_a_text_is_no_link() {
    assert_constant(
        "issue-link-limits",
        &(ISSUE_LINK_TITLE_MAX_LENGTH, ISSUE_TITLE_REFRESH_LIMIT),
    );
    each_case("issue-link-refusals", |case| {
        let refusals = [
            IssueLinkRefusal::Empty,
            IssueLinkRefusal::NotAnIssue,
            IssueLinkRefusal::OwnPullRequest,
            IssueLinkRefusal::NoRemote,
            IssueLinkRefusal::NotFound,
        ];
        let messages: serde_json::Map<String, Value> = refusals
            .into_iter()
            .map(|refusal| {
                (
                    refusal.as_str().to_owned(),
                    issue_link_refusal_message(refusal).into(),
                )
            })
            .collect();
        case.assert_returns(&messages);
    });
}

#[test]
fn stores_links_as_their_address_says() {
    each_case("canonical-issue-links", |case| {
        let Servers { gitlab } = case.argument(1);
        let links: Vec<Value> = case.argument(0);
        case.assert_returns(&canonical_issue_links(&links, &IssueLinkServers { gitlab }));
    });
    each_case("issue-link-removals", |case| {
        case.assert_returns(&issue_link_removals(&case.argument(0)));
    });
}

#[test]
fn makes_a_link_of_what_was_pasted() {
    each_case("resolve-issue-link", |case| {
        let host = Host {
            sites: SITES.map(str::to_owned).to_vec(),
            remote: case.argument(3),
            lookup: Some(Ok(case.argument(4))),
            ..Host::default()
        };
        let text: String = case.argument(0);
        let project_path: Option<String> = case.argument(1);
        let own_pull_request: Option<String> = case.argument(2);
        let result = finish(resolve_issue_link(
            &host,
            &text,
            project_path.as_deref(),
            own_pull_request.as_deref(),
        ));
        let asked = host.asked.lock().unwrap().clone();
        case.assert_returns(&json!({ "result": result, "asked": asked }));
    });
}

fn link(tracker: IssueTracker) -> ParsedIssueLink {
    ParsedIssueLink {
        tracker,
        issue_id: "1".to_owned(),
        display_id: "#1".to_owned(),
        repository: None,
        url: "u".to_owned(),
        pull_request: false,
    }
}

#[test]
fn asks_the_board_of_each_tracker() {
    each_case("look-up-issue", |case| {
        let mut host = Host::answering("Fix login");
        if case.argument::<String>(1) != "answers" {
            host.lookup = None;
        }
        let lookup = finish(look_up_issue(&host, &link(case.argument(0))));
        let asked = host.sources.lock().unwrap().clone();
        case.assert_returns(&json!({ "asked": asked, "lookup": lookup }));
    });
}

#[test]
fn has_no_remote_without_a_project() {
    let host = Host::answering("Fix login");
    for project_path in [None, Some("")] {
        let result = finish(resolve_issue_link(&host, "#12", project_path, None));
        assert_eq!(
            serde_json::to_value(result).unwrap()["refusal"],
            "no-remote"
        );
    }
    assert!(host.asked.lock().unwrap().is_empty());
}

#[test]
fn reports_what_fails_and_goes_on() {
    let host = Host {
        lookup: Some(Err("worker down".to_owned())),
        warming_fails: true,
        ..Host::default()
    };
    let pasted = "https://github.com/octo/app/issues/12";
    let result = finish(resolve_issue_link(&host, pasted, None, None));
    let result = serde_json::to_value(result).unwrap();
    assert_eq!(result["link"]["url"], pasted);
    assert_eq!(result["link"]["title"], Value::Null);
    let reported = host.reported.lock().unwrap().clone();
    assert_eq!(
        reported,
        [
            (IssueLinkStage::ServersWarm, "locked".to_owned()),
            (
                IssueLinkStage::Lookup(IssueTracker::Github),
                "worker down".to_owned()
            ),
        ]
    );
}

/// The links of a project, as (task, address, title).
struct Links {
    rows: Mutex<Vec<(String, String, Option<String>)>>,
    is_open: AtomicBool,
}

impl Links {
    fn untitled(rows: impl IntoIterator<Item = (String, String)>) -> Self {
        let rows = rows
            .into_iter()
            .map(|(task, url)| (task, url, None))
            .collect();
        Self {
            rows: Mutex::new(rows),
            is_open: AtomicBool::new(true),
        }
    }

    /// `count` links, the newest first.
    fn numbered(count: usize) -> Self {
        Self::untitled(
            (1..=count)
                .rev()
                .map(|number| (format!("t{number}"), issue(number))),
        )
    }

    fn titles(&self) -> Vec<Option<String>> {
        let rows = self.rows.lock().unwrap();
        rows.iter().map(|(_, _, title)| title.clone()).collect()
    }
}

fn issue(number: usize) -> String {
    format!("https://github.com/octo/app/issues/{number}")
}

impl IssueLinkTitles for Links {
    type Failure = String;

    async fn list_untitled(
        &self,
        limit: usize,
        except: HashSet<String>,
    ) -> Result<Option<Vec<String>>, String> {
        if !self.is_open.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let mut seen = HashSet::new();
        let rows = self.rows.lock().unwrap();
        let untitled = rows.iter().filter(|(_, url, title)| {
            title.is_none() && !except.contains(url) && seen.insert(url.clone())
        });
        Ok(Some(
            untitled
                .map(|(_, url, _)| url.clone())
                .take(limit)
                .collect(),
        ))
    }

    async fn set_title(&self, url: &str, title: &str) -> Result<Option<Vec<String>>, String> {
        if !self.is_open.load(Ordering::SeqCst) {
            return Ok(None);
        }
        if title == "refused" {
            return Err("disk full".to_owned());
        }
        let mut rows = self.rows.lock().unwrap();
        let held = rows.iter_mut().filter(|(_, held, _)| held == url);
        let titled = held.map(|(task, _, row_title)| {
            *row_title = Some(title.to_owned());
            task.clone()
        });
        Ok(Some(titled.collect()))
    }
}

// The cases below are those of the original's `issue-link-refresh.test.ts`.

#[test]
fn titles_every_task_that_holds_a_link() {
    let links = Links::untitled(["t1", "t2"].map(|task| (task.to_owned(), issue(1))));
    let host = Host::answering("Shared");
    let touched = finish(IssueTitleRefresher::new().refresh(&host, "p1", &links));
    assert_eq!(touched.unwrap(), ["t1", "t2"]);
    assert_eq!(
        links.titles(),
        [Some("Shared".to_owned()), Some("Shared".to_owned())]
    );
    assert_eq!(host.lookups(), 1);
}

#[test]
fn a_later_refresh_passes_over_links_with_no_answer() {
    let links = Links::numbered(ISSUE_TITLE_REFRESH_LIMIT + 1);
    let refresher = IssueTitleRefresher::new();
    let silent = Host {
        lookup: Some(Ok(Lookup::NotFound)),
        ..Host::default()
    };
    assert!(
        finish(refresher.refresh(&silent, "p1", &links))
            .unwrap()
            .is_empty()
    );
    assert_eq!(silent.lookups(), ISSUE_TITLE_REFRESH_LIMIT);
    let host = Host::answering("Reached");
    assert_eq!(
        finish(refresher.refresh(&host, "p1", &links)).unwrap(),
        ["t1"]
    );
    assert_eq!(host.lookups(), 1);
}

#[test]
fn a_link_that_no_longer_parses_is_not_asked_about() {
    let links = Links::untitled([(
        "t1".to_owned(),
        "https://git.example.test/a/b/-/issues/1".to_owned(),
    )]);
    let host = Host::answering("Fix login");
    let refresher = IssueTitleRefresher::new();
    assert!(
        finish(refresher.refresh(&host, "p1", &links))
            .unwrap()
            .is_empty()
    );
    assert_eq!(host.lookups(), 0);
    let connected = Host {
        sites: SITES.map(str::to_owned).to_vec(),
        ..Host::answering("Fix login")
    };
    assert!(
        finish(refresher.refresh(&connected, "p1", &links))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        finish(refresher.refresh(&connected, "p2", &links)).unwrap(),
        ["t1"]
    );
}

#[test]
fn refreshes_a_project_once_at_a_time() {
    let links = Links::numbered(1);
    let refresher = IssueTitleRefresher::new();
    let slow = Host {
        gate: Some(Semaphore::new(0)),
        ..Host::answering("Slow")
    };
    let quick = Host::answering("Quick");
    let (first, ()) = finish(async {
        tokio::join!(refresher.refresh(&slow, "p1", &links), async {
            let second = refresher.refresh(&quick, "p1", &links).await;
            assert!(second.unwrap().is_empty());
            assert_eq!(quick.lookups(), 0);
            let other = Links::numbered(1);
            assert_eq!(
                refresher.refresh(&quick, "p2", &other).await.unwrap(),
                ["t1"]
            );
            slow.gate.as_ref().unwrap().add_permits(1);
        })
    });
    assert_eq!(first.unwrap(), ["t1"]);
}

#[test]
fn writes_nothing_once_the_database_is_closed() {
    let links = Links::numbered(2);
    let slow = Host {
        gate: Some(Semaphore::new(0)),
        ..Host::answering("Late")
    };
    let refresher = IssueTitleRefresher::new();
    let (touched, ()) = finish(async {
        tokio::join!(refresher.refresh(&slow, "p1", &links), async {
            links.is_open.store(false, Ordering::SeqCst);
            slow.gate.as_ref().unwrap().add_permits(2);
        })
    });
    assert!(touched.unwrap().is_empty());
    assert_eq!((slow.lookups(), links.titles()), (1, vec![None, None]));
    let host = Host::answering("Late");
    assert!(
        finish(refresher.refresh(&host, "p1", &links))
            .unwrap()
            .is_empty()
    );
    assert_eq!(host.lookups(), 0);
}

#[test]
fn a_failed_refresh_lets_the_next_one_start() {
    let links = Links::numbered(1);
    let refresher = IssueTitleRefresher::new();
    let failed = finish(refresher.refresh(&Host::answering("refused"), "p1", &links));
    assert_eq!(failed.unwrap_err(), "disk full");
    let host = Host::answering("Fix login");
    assert_eq!(
        finish(refresher.refresh(&host, "p1", &links)).unwrap(),
        ["t1"]
    );
}
