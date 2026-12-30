//! Links on a task, and the first Design agent. The cases are the ones of `artifact-linking.test.ts`,
//! `artifact-detection.test.ts`, `artifact-detection-wiring.test.ts` and `first-design-agent.test.ts`.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_artifacts::artifacts::ArtifactError;
use kangentic_artifacts::artifacts::detection::{
    ArtifactDetection, PublishedArtifactLinks, published_artifacts,
};
use kangentic_artifacts::artifacts::domain_report::ArtifactDomainReports;
use kangentic_artifacts::artifacts::first_design_agent::{HostPrograms, choose_first_design_agent};
use kangentic_artifacts::artifacts::linking::{ArtifactLinks, ArtifactLinksParts, LinkArtifacts};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_types::{
    ArtifactsConfig, LocalArtifactSummary, Task, TaskArtifact, TaskArtifactInput,
    TaskArtifactSource, ipc,
};
use serde_json::{Value, json};

use super::artifact_app::{
    Detect, FakeAgent, FakeAgents, FakeAnnouncements, FakeDatabases, FakeProjects, FakeSessions,
    FakeSettings, PROJECT, Reports,
};

const FIGMA: &str = "https://www.figma.com/design/AbC123xyz/My-File";
const MIRO: &str = "https://miro.com/app/board/uXjVabc123=/";
const GOOGLE_DOC: &str = "https://docs.google.com/document/d/1xR4abc/edit";
const UNKNOWN: &str = "https://example.org/x";

fn link(url: &str) -> TaskArtifactInput {
    serde_json::from_value(json!({ "url": url })).unwrap()
}

fn named(url: &str, name: Option<&str>) -> TaskArtifactInput {
    serde_json::from_value(json!({ "url": url, "name": name })).unwrap()
}

fn domain_reports(reports: &Arc<Reports>) -> (ArtifactDomainReports, Arc<Mutex<HashSet<String>>>) {
    let claimed = Arc::new(Mutex::new(HashSet::new()));
    let claims = Arc::clone(&claimed);
    let claim = move |domain: &str| claims.lock().unwrap().insert(domain.to_owned());
    (ArtifactDomainReports::new(reports.clone(), claim), claimed)
}

struct App {
    databases: Arc<FakeDatabases>,
    sessions: Arc<FakeSessions>,
    announcements: Arc<FakeAnnouncements>,
    reports: Arc<Reports>,
    links: Arc<ArtifactLinks>,
    task: String,
}

fn app_in(current: Option<&str>, publish_link: Option<&'static str>) -> App {
    let (databases, sessions) = (FakeDatabases::new(), Arc::new(FakeSessions::default()));
    let (announcements, reports) = (
        Arc::new(FakeAnnouncements::default()),
        Arc::new(Reports::default()),
    );
    let projects = FakeProjects {
        current: current.map(str::to_owned),
        ..FakeProjects::default()
    };
    let task = databases.add_task();
    let links = ArtifactLinks::new(ArtifactLinksParts {
        databases: databases.clone(),
        projects: Arc::new(projects),
        sessions: sessions.clone(),
        announcements: announcements.clone(),
        domain_reports: Arc::new(domain_reports(&reports).0),
        is_publish_link: Box::new(move |_, url| Some(url) == publish_link),
        reports: reports.clone(),
    });
    App {
        databases,
        sessions,
        announcements,
        reports,
        links: Arc::new(links),
        task,
    }
}

fn app() -> App {
    app_in(Some(PROJECT), None)
}

impl App {
    fn stored(&self) -> Vec<TaskArtifact> {
        let task = self
            .databases
            .tasks(|tasks| tasks.get_by_id(&self.task).unwrap().unwrap());
        task.artifacts
    }

    fn urls(&self) -> Vec<String> {
        self.stored()
            .into_iter()
            .map(|artifact| artifact.url)
            .collect()
    }

    fn by_session(
        &self,
        session: &str,
        artifacts: Vec<TaskArtifactInput>,
        source: TaskArtifactSource,
    ) -> Option<String> {
        self.ask(LinkArtifacts {
            task_id: None,
            session_id: Some(session.to_owned()),
            project_id: None,
            artifacts,
            source,
        })
        .map(|task| task.id)
    }

    fn by_task(&self, project: Option<&str>, artifacts: Vec<TaskArtifactInput>) -> Option<String> {
        self.ask(LinkArtifacts {
            task_id: Some(self.task.clone()),
            session_id: None,
            project_id: project.map(str::to_owned),
            artifacts,
            source: TaskArtifactSource::Agent,
        })
        .map(|task| task.id)
    }

    fn ask(&self, options: LinkArtifacts) -> Option<Task> {
        self.links.link(options).unwrap()
    }

    fn told(&self) -> Value {
        json!([
            [ipc::TASK_PR_LINK_CHANGED, PROJECT],
            { "projectId": PROJECT, "change": "task-updated", "ids": [self.task] },
        ])
    }
}

#[test]
fn a_command_terminal_has_no_task_but_a_design_agent_has() {
    let app = app();
    let source = TaskArtifactSource::Detected;
    app.sessions
        .add("terminal-1", |row| row.transient = Some(true));
    app.sessions.work_on("terminal-1", &app.task);
    assert_eq!(
        app.by_session("terminal-1", vec![link(FIGMA)], source),
        None
    );
    assert!(app.urls().is_empty());
    assert!(app.announcements.take().is_empty());
    app.sessions.add("design-1", |row| {
        row.transient = Some(true);
        row.design_agent_for = Some(Some(app.task.clone()));
    });
    let linked = app.by_session("design-1", vec![link(FIGMA)], source);
    assert_eq!(linked.as_ref(), Some(&app.task));
    assert_eq!(app.urls(), [FIGMA]);
}

#[test]
fn leaves_off_a_link_the_app_published_itself() {
    let app = app_in(Some(PROJECT), Some(FIGMA));
    app.sessions.add("design-1", |row| {
        row.transient = Some(true);
        row.design_agent_for = Some(Some(app.task.clone()));
    });
    let publish = TaskArtifactSource::Publish;
    assert_eq!(app.by_session("design-1", vec![link(FIGMA)], publish), None);
    app.by_session(
        "design-1",
        vec![link(FIGMA), link(MIRO)],
        TaskArtifactSource::Detected,
    );
    assert_eq!(app.urls(), [MIRO]);
}

#[test]
fn leaves_off_the_page_of_a_local_artifact() {
    let app = app();
    app.sessions.add("session-1", |_| ());
    app.sessions.work_on("session-1", &app.task);
    let summary: LocalArtifactSummary = serde_json::from_value(json!({
        "id": "art000000001", "name": "Pricing page", "kind": "page", "originalKind": null,
        "originalUrl": null, "latestVersion": 1, "createdAt": "", "updatedAt": "",
        "published": { "url": FIGMA, "version": 1, "publishedAt": "" },
    }))
    .unwrap();
    app.databases
        .tasks(|tasks| tasks.set_local_artifacts(&app.task, &[summary]).unwrap());
    let own_page = vec![link(FIGMA)];
    let detected = TaskArtifactSource::Detected;
    assert_eq!(app.by_session("session-1", own_page, detected), None);
    assert!(app.announcements.take().is_empty());
    assert!(app.urls().is_empty());
    let both = vec![link(FIGMA), link(MIRO)];
    app.by_session("session-1", both, TaskArtifactSource::Detected);
    assert_eq!(app.urls(), [MIRO]);
}

#[test]
fn finds_the_task_and_the_project() {
    let app = app();
    assert_eq!(
        app.by_task(None, vec![link(FIGMA)]).as_ref(),
        Some(&app.task)
    );
    assert_eq!(*app.sessions.project_questions.lock().unwrap(), 0);
    assert_eq!(json!(app.announcements.take()), app.told());

    app.sessions.add("session-1", |_| ());
    app.sessions.work_on("session-1", &app.task);
    let both = vec![named(FIGMA, Some("Checkout")), link(MIRO)];
    app.by_session("session-1", both, TaskArtifactSource::Agent);
    let stored = app.stored();
    let rows = stored
        .iter()
        .map(|row| json!([row.url, row.name, row.source, row.account_id]));
    assert_eq!(
        rows.collect::<Vec<_>>(),
        [
            json!([FIGMA, "Checkout", "agent", null]),
            json!([MIRO, null, "agent", null])
        ]
    );

    let app = self::app();
    app.sessions.add("session-2", |_| ());
    let update = json!({ "id": app.task, "session_id": "session-2" });
    app.databases.tasks(|tasks| {
        tasks
            .update(serde_json::from_value(update).unwrap())
            .unwrap()
    });
    let detected = TaskArtifactSource::Detected;
    let linked = app.by_session("session-2", vec![link(MIRO)], detected);
    assert_eq!(linked.as_ref(), Some(&app.task));
    app.sessions.add("session-3", |_| ());
    assert_eq!(
        app.by_session("session-3", vec![link(FIGMA)], detected),
        None
    );

    let nowhere = app_in(None, None);
    assert_eq!(nowhere.by_task(None, vec![link(MIRO)]), None);
    assert!(nowhere.urls().is_empty());
}

#[test]
fn the_named_task_comes_first_then_the_one_designed_for_and_then_the_sessions() {
    // The project of the session comes before the one that is open.
    let app = app_in(Some("project-2"), None);
    let (designed, worked_on) = (app.databases.add_task(), app.databases.add_task());
    let link_to = |named: Option<&String>, url: &str| {
        let linked = app.ask(LinkArtifacts {
            task_id: named.cloned(),
            session_id: Some("session-1".to_owned()),
            project_id: None,
            artifacts: vec![link(url)],
            source: TaskArtifactSource::Detected,
        });
        linked.unwrap().id
    };
    app.sessions.add("session-1", |row| {
        row.design_agent_for = Some(Some(designed.clone()));
    });
    app.sessions.work_on("session-1", &worked_on);
    assert_eq!(link_to(Some(&app.task), FIGMA), app.task);
    assert_eq!(json!(app.announcements.take()), app.told());
    assert_eq!(link_to(None, FIGMA), designed);
    app.sessions.add("session-1", |_| ());
    assert_eq!(link_to(None, FIGMA), worked_on);
}

#[test]
fn the_board_hears_of_a_link_whose_task_cannot_be_read_again() {
    let app = app();
    app.databases.connection(|connection| {
        // The write itself goes in, and leaves a title that is no text.
        let trigger = "CREATE TRIGGER damage AFTER UPDATE OF artifacts ON tasks
            BEGIN UPDATE tasks SET title = x'80' WHERE id = NEW.id; END";
        connection.execute_batch(trigger).unwrap();
    });
    let linked = app.links.link(LinkArtifacts {
        task_id: Some(app.task.clone()),
        session_id: None,
        project_id: None,
        artifacts: vec![link(FIGMA)],
        source: TaskArtifactSource::Agent,
    });
    assert!(linked.is_err());
    assert_eq!(json!(app.announcements.take()), app.told());
}

#[test]
fn keeps_the_account_of_a_publish_alone() {
    let app = app();
    app.sessions.add("session-1", |row| {
        row.account_id = Some("account-2".to_owned())
    });
    app.sessions.work_on("session-1", &app.task);
    app.by_session("session-1", vec![link(FIGMA)], TaskArtifactSource::Publish);
    app.by_session("session-1", vec![link(MIRO)], TaskArtifactSource::Detected);
    let accounts: Vec<_> = app.stored().into_iter().map(|row| row.account_id).collect();
    assert_eq!(accounts, [Some("account-2".to_owned()), None]);
}

fn sqlite_failure() -> ArtifactError {
    let error = CaughtError {
        name: Some("SqliteError".to_owned()),
        message: r"disk I/O error at C:\Users\dev\Acme.db".to_owned(),
        code: Some(ErrorCode::Text("SQLITE_IOERR".to_owned())),
        ..CaughtError::default()
    };
    let facts = kangentic_analytics::analytics::caught::Facts {
        error,
        ..Default::default()
    };
    Caught::new(facts, None).into()
}

#[test]
fn a_project_that_is_gone_or_does_not_open_gets_no_link() {
    let app = app();
    assert_eq!(app.by_task(Some("deleted-project"), vec![link(MIRO)]), None);
    assert!(app.announcements.take().is_empty());

    let unopened = Caught::named("Error", "unable to open database file");
    unopened.mark_reported();
    app.databases
        .break_project("unopened-project", move || unopened.clone().into());
    assert_eq!(
        app.by_task(Some("unopened-project"), vec![link(MIRO)]),
        None
    );
    let closing = || Caught::named("TypeError", "The database connection is not open").into();
    app.databases.break_project("closing-project", closing);
    app.reports.is_quitting.store(true, Ordering::Relaxed);
    assert_eq!(app.by_task(Some("closing-project"), vec![link(MIRO)]), None);
    app.reports.is_quitting.store(false, Ordering::Relaxed);
    assert!(app.reports.errors.lock().unwrap().is_empty());

    app.databases
        .break_project("broken-project", sqlite_failure);
    assert_eq!(app.by_task(Some("broken-project"), vec![link(MIRO)]), None);
    let errors = app.reports.errors.lock().unwrap();
    let [(_, details)] = errors.as_slice() else {
        panic!("one report")
    };
    assert_eq!(details.tags["source"], "artifact_link");
    assert_eq!(details.tags["link_source"], "agent");
}

#[test]
fn announces_only_what_a_write_changed() {
    let app = app();
    assert!(app.by_task(None, vec![link(UNKNOWN)]).is_some());
    assert_eq!(json!(app.announcements.take()), app.told());
    assert_eq!(app.reports.take_messages().len(), 1);
    assert_eq!(app.by_task(None, vec![link(UNKNOWN)]), None);
    assert!(app.announcements.take().is_empty());
    let named_again = named(UNKNOWN, Some("Named"));
    let other = link("https://example.net/new");
    assert!(app.by_task(None, vec![named_again, other]).is_some());
    let domains = app.reports.take_messages();
    assert_eq!(domains.len(), 1);
    assert_eq!(domains[0][1]["artifact_domain"], "example.net");
    assert_eq!(app.by_task(None, Vec::new()), None);
}

#[test]
fn keeps_the_published_links_it_knows() {
    let ask = |urls: &[&str], title: Option<&str>| {
        let urls: Vec<String> = urls.iter().map(|&url| url.to_owned()).collect();
        published_artifacts(&urls, title)
    };
    assert_eq!(
        ask(&[FIGMA, "https://example.org/page", MIRO], Some("Mock")),
        [named(FIGMA, None), named(MIRO, None)]
    );
    assert_eq!(ask(&[GOOGLE_DOC], None), [named(GOOGLE_DOC, None)]);
    let tracker = "https://github.com/owner/repo/issues/3";
    assert_eq!(ask(&[tracker], Some("Issue")), []);
    let checkout = [named(FIGMA, Some("Checkout"))];
    assert_eq!(ask(&[FIGMA], Some("Checkout")), checkout);
    assert_eq!(ask(&[FIGMA, UNKNOWN], Some("Checkout")), checkout);
    assert_eq!(ask(&[], Some("x")), []);
}

#[test]
fn reports_each_unknown_site_once() {
    let reports = Arc::new(Reports::default());
    let agent = TaskArtifactSource::Agent;
    let (domains, _) = domain_reports(&reports);
    let first = [
        "https://www.example.org/a?x=1",
        "https://example.org/b",
        "https://example.net/c",
    ];
    domains.report(first, agent);
    let report = |domain: &str| {
        json!([
            "Unrecognised artifact domain",
            { "artifact_domain": domain, "artifact_source": "agent" },
            ["unrecognised-artifact-domain", domain],
        ])
    };
    assert_eq!(
        reports.take_messages(),
        [report("example.org"), report("example.net")]
    );
    let tenants = [
        "https://acme.tenant-host.example.com/x",
        "https://globex.tenant-host.example.com/y",
        "https://acme.example.co.uk/z",
    ];
    domains.report(tenants, agent);
    assert_eq!(
        reports.take_messages(),
        [report("*.example.com"), report("*.example.co.uk")]
    );
    domains.report(
        [FIGMA, "http://localhost:3000/x", "https://wiki.internal/y"],
        agent,
    );
    assert!(reports.take_messages().is_empty());

    let (domains, claimed) = domain_reports(&reports);
    reports.is_silent.store(true, Ordering::Relaxed);
    domains.report(first, agent);
    assert!(claimed.lock().unwrap().is_empty());
    reports.is_silent.store(false, Ordering::Relaxed);
    let row = |url: &str| -> TaskArtifact {
        let row = json!({ "url": url, "name": null, "source": "user", "added_at": "2026-01-01T00:00:00.000Z" });
        serde_json::from_value(row).unwrap()
    };
    let old = row("https://example.org/old");
    domains.report_added(
        std::slice::from_ref(&old),
        &[old.clone(), row("https://example.net/new")],
        agent,
    );
    assert_eq!(reports.take_messages(), [report("example.net")]);
    domains.report_added(&[], &[], agent);
    assert!(reports.take_messages().is_empty());
}

/// An app whose session prints to a terminal that has no other record.
fn scanning(scrollback: Option<&str>, reads_transcripts: bool) -> (App, ArtifactDetection) {
    let app = app();
    app.sessions.add("session-1", |_| ());
    app.sessions.work_on("session-1", &app.task);
    let agent = ("session-1".to_owned(), "scrollback-only".to_owned());
    app.sessions.agents.lock().unwrap().extend([agent]);
    *app.sessions.scrollback.lock().unwrap() = scrollback.map(str::to_owned);
    let agents = FakeAgents::default();
    let agent = FakeAgent {
        reads_transcripts,
        ..FakeAgent::default()
    };
    agents.add("scrollback-only", agent);
    let detection = ArtifactDetection::new(
        app.links.clone(),
        app.sessions.clone(),
        Arc::new(agents),
        app.reports.clone(),
    );
    (app, detection)
}

fn published(urls: &[&str], title: Option<&str>) -> PublishedArtifactLinks {
    PublishedArtifactLinks {
        urls: urls.iter().map(|&url| url.to_owned()).collect(),
        title: title.map(str::to_owned),
        source: TaskArtifactSource::Agent,
    }
}

#[test]
fn links_what_an_agent_publishes_and_names() {
    let (app, detection) = scanning(None, false);
    detection.published("session-1", &published(&[FIGMA, UNKNOWN], Some("Checkout")));
    detection.named_in_message("session-1", vec![link(MIRO)], PROJECT);
    let rows: Vec<_> = app
        .stored()
        .iter()
        .map(|row| json!([row.url, row.name, row.source]))
        .collect();
    assert_eq!(
        rows,
        [
            json!([FIGMA, "Checkout", "agent"]),
            json!([MIRO, null, "detected"])
        ]
    );
}

#[tokio::test]
async fn a_write_that_fails_stops_nothing_and_is_reported_once() {
    let (app, detection) = scanning(Some(FIGMA), false);
    app.databases.connection(|connection| {
        connection
            .execute_batch("ALTER TABLE tasks RENAME TO gone")
            .unwrap()
    });
    detection.published("session-1", &published(&[FIGMA], None));
    detection.named_in_message("session-1", vec![link(FIGMA)], PROJECT);
    detection.turn_ended("session-1", &app.task, PROJECT).await;
    assert_eq!(app.reports.stages(), ["detect"]);
    let errors = app.reports.errors.lock().unwrap();
    assert_eq!(errors[0].1.tags["source"], "artifact_detection");
}

#[tokio::test]
async fn scans_the_newest_part_of_a_terminal() {
    let printed = format!("done, see {FIGMA}. And {MIRO}\n");
    let (app, detection) = scanning(Some(&printed), false);
    detection.turn_ended("session-1", &app.task, PROJECT).await;
    assert_eq!(app.urls(), [FIGMA, MIRO]);
    assert_eq!(
        *app.sessions.scrollback_reads.lock().unwrap(),
        [Some(256 * 1024)]
    );

    let (app, detection) = scanning(Some(&format!("read {GOOGLE_DOC}")), false);
    detection.turn_ended("session-1", &app.task, PROJECT).await;
    assert!(app.urls().is_empty());

    // The part is counted in UTF-16 units, and an emoji has two of them.
    for (filler, urls) in [
        ("x".repeat(300 * 1024), vec![MIRO]),
        ("\u{1f600}".repeat(150 * 1024), vec![MIRO]),
        ("\u{1f600}".repeat(120 * 1024), vec![FIGMA, MIRO]),
    ] {
        let printed = format!("{FIGMA}\n{filler}\n{MIRO}");
        let (app, detection) = scanning(Some(&printed), false);
        detection.turn_ended("session-1", &app.task, PROJECT).await;
        assert_eq!(app.urls(), urls);
    }

    // A link that shows only its label.
    let printed = format!("see \x1b]8;;{FIGMA}\x1b\\the mock\x1b]8;;\x1b\\");
    let (app, detection) = scanning(Some(&printed), false);
    detection.turn_ended("session-1", &app.task, PROJECT).await;
    assert_eq!(app.urls(), [FIGMA]);
}

#[tokio::test]
async fn leaves_a_terminal_alone_that_needs_no_scan() {
    let (app, detection) = scanning(Some(FIGMA), true);
    detection.turn_ended("session-1", &app.task, PROJECT).await;
    let (other, detection) = scanning(Some(FIGMA), false);
    detection.turn_ended("gone", &other.task, PROJECT).await;
    other
        .sessions
        .add("session-1", |row| row.transient = Some(true));
    detection
        .turn_ended("session-1", &other.task, PROJECT)
        .await;
    other.sessions.add("session-1", |_| ());
    other.sessions.agents.lock().unwrap().clear();
    detection
        .turn_ended("session-1", &other.task, PROJECT)
        .await;
    for app in [app, other] {
        assert!(app.sessions.scrollback_reads.lock().unwrap().is_empty());
        assert!(app.urls().is_empty());
    }
    let (app, detection) = scanning(None, false);
    detection.turn_ended("session-1", &app.task, PROJECT).await;
    assert_eq!(app.sessions.scrollback_reads.lock().unwrap().len(), 1);
    assert!(app.reports.errors.lock().unwrap().is_empty());
}

fn publisher(detect: Detect, remote_cli_name: Option<&'static str>) -> FakeAgent {
    FakeAgent {
        publishes: true,
        remote_cli_name,
        detect,
        ..FakeAgent::default()
    }
}

fn found(is_found: bool) -> Detect {
    Box::new(move || Ok(is_found))
}

fn artifacts(value: Value) -> Option<ArtifactsConfig> {
    serde_json::from_value(value).unwrap()
}

fn chosen(agent: &str) -> Value {
    json!([{ "artifacts": { "designAgent": { "agent": agent } } }])
}

#[tokio::test]
async fn picks_the_first_installed_agent_that_publishes() {
    let agents = FakeAgents::default();
    let plain = agents.add("plain", FakeAgent::default());
    let picked = agents.add("publisher", publisher(found(true), None));
    let settings = FakeSettings::new(artifacts(json!({ "onDone": "keep" })));
    let path = ("publisher".to_owned(), Some("/opt/publisher".to_owned()));
    settings
        .config
        .lock()
        .unwrap()
        .agent
        .cli_paths
        .extend([path]);
    let projects = FakeProjects::default();
    choose_first_design_agent(&projects, &*settings, &agents, None)
        .await
        .unwrap();
    assert_eq!(json!(*settings.saved.lock().unwrap()), chosen("publisher"));
    assert_eq!(
        *picked.looked_for.lock().unwrap(),
        [Some("/opt/publisher".to_owned())]
    );
    assert!(plain.looked_for.lock().unwrap().is_empty());

    agents.add("publisher", publisher(found(false), None));
    let broken: Detect = Box::new(|| Err(Caught::named("Error", "EACCES").into()));
    agents.add("broken", publisher(broken, None));
    let settings = FakeSettings::new(None);
    choose_first_design_agent(&projects, &*settings, &agents, None)
        .await
        .unwrap();
    assert!(settings.saved.lock().unwrap().is_empty());
}

#[tokio::test]
async fn changes_no_choice_that_was_made() {
    let agents = FakeAgents::default();
    agents.add("publisher", publisher(found(true), None));
    let none = json!({ "designAgent": { "agent": null } });
    let other = json!({ "designAgent": { "agent": "plain" } });
    for (any, has_run, chosen) in [
        (true, false, json!({})),
        (false, true, json!({})),
        (false, false, none.clone()),
        (false, false, other),
    ] {
        let settings = FakeSettings::new(artifacts(chosen));
        settings.config.lock().unwrap().has_completed_first_run = has_run;
        let projects = FakeProjects {
            any,
            ..FakeProjects::default()
        };
        choose_first_design_agent(&projects, &*settings, &agents, None)
            .await
            .unwrap();
        assert!(settings.saved.lock().unwrap().is_empty());
    }
    let settings = FakeSettings::new(None);
    let changed = settings.clone();
    let detect: Detect = Box::new(move || {
        changed.config.lock().unwrap().artifacts = artifacts(none.clone());
        Ok(true)
    });
    agents.add("publisher", publisher(detect, None));
    choose_first_design_agent(&FakeProjects::default(), &*settings, &agents, None)
        .await
        .unwrap();
    assert!(settings.saved.lock().unwrap().is_empty());
}

#[derive(Default)]
struct Host(Mutex<Vec<String>>);

#[async_trait]
impl HostPrograms for Host {
    async fn has(&self, program: &str) -> Result<bool, ArtifactError> {
        self.0.lock().unwrap().push(program.to_owned());
        Ok(program == "there-cli")
    }
}

#[tokio::test]
async fn asks_the_host_of_a_project_that_is_on_one() {
    let agents = FakeAgents::default();
    let here = [
        agents.add("local-only", publisher(found(true), None)),
        agents.add("not-there", publisher(found(true), Some("not-there-cli"))),
        agents.add("there", publisher(found(false), Some("there-cli"))),
    ];
    let (settings, host) = (FakeSettings::new(None), Host::default());
    choose_first_design_agent(&FakeProjects::default(), &*settings, &agents, Some(&host))
        .await
        .unwrap();
    assert_eq!(json!(*settings.saved.lock().unwrap()), chosen("there"));
    assert_eq!(*host.0.lock().unwrap(), ["not-there-cli", "there-cli"]);
    for agent in here {
        assert!(agent.looked_for.lock().unwrap().is_empty());
    }
}

struct SilentHost;

#[async_trait]
impl HostPrograms for SilentHost {
    async fn has(&self, _program: &str) -> Result<bool, ArtifactError> {
        Err(ArtifactError::Refused(
            "The host did not answer.".to_owned(),
        ))
    }
}

/// `A host that could not answer is a no, and the Design agent stays unset.`
#[tokio::test]
async fn a_host_that_does_not_answer_has_no_agent() {
    let agents = FakeAgents::default();
    let there = agents.add("there", publisher(found(true), Some("there-cli")));
    let settings = FakeSettings::new(None);
    let projects = FakeProjects::default();
    choose_first_design_agent(&projects, &*settings, &agents, Some(&SilentHost))
        .await
        .unwrap();
    assert!(settings.saved.lock().unwrap().is_empty());
    assert!(there.looked_for.lock().unwrap().is_empty());
}
