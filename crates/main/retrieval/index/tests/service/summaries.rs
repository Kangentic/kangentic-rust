//! Who writes the summaries, and when they are asked for.

use std::sync::atomic::Ordering;
use std::time::Duration;

use kangentic_retrieval_index::retrieval_service::{
    BRANCH_FULL_READ_DELAY, SUMMARY_PUSH_DEBOUNCE, SummaryWriter,
};
use kangentic_shared_types::{
    AgentCallUsage, BackgroundCallJob, KnowledgeGraphSummaryCountsState as State,
};
use serde_json::{Value, json};

use super::fakes::{App, pass, settle};

const MARGIN: Duration = Duration::from_millis(100);

/// The settings changed, and the search for a writer ended.
async fn reconcile(app: &App) {
    app.service.reconcile_embed_worker();
    settle().await;
}

/// An app that found its writer, some time after the launch.
async fn settled(projects: &[&'static str]) -> App {
    let app = App::new(projects);
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), [format!("request {}", projects[0])]);
    assert_eq!(app.cli.resolves(), 1);
    app
}

#[tokio::test(start_paused = true)]
async fn leaves_a_backoff_alone_while_the_writer_is_the_same() {
    let app = settled(&["a", "b"]).await;
    reconcile(&app).await;
    assert_eq!(app.cli.resolves(), 1);
    assert_eq!(app.scheduler.told(), ["request a"]);

    // What another project found is nothing to compare with.
    *app.desk.open.lock().unwrap() = Some("b");
    app.set("agent", "codex");
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request b"]);
    app.set("agent", "claude");
    reconcile(&app).await;
    assert_eq!(
        app.scheduler.told(),
        ["request b", "end backoff b", "request b"]
    );
}

#[tokio::test(start_paused = true)]
async fn ends_a_backoff_once_another_writer_is_found() {
    for changed in ["agent", "model", "effort"] {
        let app = settled(&["a"]).await;
        match changed {
            "agent" => app.set("agent", "codex"),
            "model" => app.set("model", "model-2"),
            _ => app.cli.efforts.lock().unwrap().clear(),
        }
        let found = app.cli.hold();
        reconcile(&app).await;
        assert_eq!(app.scheduler.told(), ["request a"], "{changed}");
        found.send(true).unwrap();
        settle().await;
        assert_eq!(
            app.scheduler.told(),
            ["end backoff a", "request a"],
            "{changed}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn no_writer_is_not_another_writer() {
    let app = settled(&["a"]).await;
    // Summaries are off, the CLI is gone, and the projects cannot be read.
    app.set("taskSummaries", false);
    reconcile(&app).await;
    assert_eq!(app.cli.resolves(), 0);
    app.set("taskSummaries", true);
    reconcile(&app).await;
    app.cli.installed.store(false, Ordering::Relaxed);
    reconcile(&app).await;
    app.cli.installed.store(true, Ordering::Relaxed);
    reconcile(&app).await;
    app.desk.get_fails.store(true, Ordering::Relaxed);
    reconcile(&app).await;
    app.desk.get_fails.store(false, Ordering::Relaxed);
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request a"; 6]);

    app.cli.installed.store(false, Ordering::Relaxed);
    reconcile(&app).await;
    app.cli.installed.store(true, Ordering::Relaxed);
    app.set("agent", "codex");
    app.scheduler.told();
    reconcile(&app).await;
    assert_eq!(
        app.scheduler.told(),
        ["request a", "end backoff a", "request a"]
    );
}

#[tokio::test(start_paused = true)]
async fn of_two_searches_for_a_writer_the_newer_counts() {
    // Both find the writer there was.
    let app = settled(&["a"]).await;
    let (first, second) = (app.cli.hold(), app.cli.hold());
    reconcile(&app).await;
    reconcile(&app).await;
    first.send(true).unwrap();
    settle().await;
    second.send(true).unwrap();
    settle().await;
    assert_eq!(app.scheduler.told(), ["request a", "request a"]);

    // The newer one finds another writer, and the older one ends later.
    let (first, second) = (app.cli.hold(), app.cli.hold());
    reconcile(&app).await;
    app.set("agent", "codex");
    reconcile(&app).await;
    app.scheduler.told();
    second.send(true).unwrap();
    settle().await;
    assert_eq!(app.scheduler.told(), ["end backoff a", "request a"]);
    first.send(true).unwrap();
    settle().await;
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request a"]);
}

#[tokio::test(start_paused = true)]
async fn asks_every_project_once_after_the_launch() {
    let app = App::new(&["other", "open", "moved"]);
    *app.desk.open.lock().unwrap() = Some("open");
    app.service.attach();
    pass(BRANCH_FULL_READ_DELAY / 2).await;
    app.service.attach();
    pass(BRANCH_FULL_READ_DELAY / 2 - MARGIN).await;
    assert!(app.scheduler.told().is_empty());
    pass(MARGIN * 2).await;
    // The folder of the third is gone.
    assert_eq!(app.scheduler.told(), ["request open", "request other"]);
    pass(BRANCH_FULL_READ_DELAY * 3).await;
    assert!(app.scheduler.told().is_empty());
}

#[tokio::test(start_paused = true)]
async fn asks_no_project_when_it_could_not_write() {
    let summaries_off = |app: &App| app.set("taskSummaries", false);
    let unsupported = |app: &App| app.models.supported.store(false, Ordering::Relaxed);
    let unreadable = |app: &App| app.desk.list_fails.store(true, Ordering::Relaxed);
    let cases: [&dyn Fn(&App); 3] = [&summaries_off, &unsupported, &unreadable];
    for prevent in cases {
        let app = App::new(&["open", "other"]);
        prevent(&app);
        app.service.attach();
        pass(BRANCH_FULL_READ_DELAY + MARGIN).await;
        assert!(app.scheduler.told().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn asks_every_project_when_a_writer_is_found_where_none_was() {
    const EVERY: [&str; 3] = ["request open", "request open", "request other"];
    let app = App::new(&["open", "other"]);
    // Before the launch's own request, that one covers all.
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request open"]);
    pass(BRANCH_FULL_READ_DELAY).await;
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request open"]);

    app.cli.installed.store(false, Ordering::Relaxed);
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request open"]);
    app.cli.installed.store(true, Ordering::Relaxed);
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), EVERY);
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request open"]);

    app.set("taskSummaries", false);
    reconcile(&app).await;
    app.set("taskSummaries", true);
    app.scheduler.told();
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), EVERY);

    app.desk.get_fails.store(true, Ordering::Relaxed);
    reconcile(&app).await;
    app.desk.get_fails.store(false, Ordering::Relaxed);
    app.scheduler.told();
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), EVERY);

    // An older search does not count, whether it finds a writer or none.
    let (older, newer) = (app.cli.hold(), app.cli.hold());
    reconcile(&app).await;
    reconcile(&app).await;
    app.scheduler.told();
    newer.send(false).unwrap();
    settle().await;
    older.send(true).unwrap();
    settle().await;
    assert!(app.scheduler.told().is_empty());
    let older = app.cli.hold();
    reconcile(&app).await;
    reconcile(&app).await;
    assert_eq!(
        app.scheduler.told(),
        [
            "request open",
            "request open",
            "request open",
            "request other"
        ]
    );
    older.send(false).unwrap();
    settle().await;
    reconcile(&app).await;
    assert_eq!(app.scheduler.told(), ["request open"]);
}

#[tokio::test(start_paused = true)]
async fn finds_no_writer_where_no_model_runs() {
    let app = App::new(&["project"]);
    app.models.supported.store(false, Ordering::Relaxed);
    assert!(!app.work.is_enabled());
    reconcile(&app).await;
    let plan = app.service.rebuild_plan().await.unwrap();
    assert!(plan.summaries_to_rewrite == 0.0);
    assert_eq!(app.cli.resolves(), 0);
    assert!(app.worker.asked("index.rebuildPlan").is_empty());

    app.models.supported.store(true, Ordering::Relaxed);
    assert!(app.work.is_enabled());
    let plan = app.service.rebuild_plan().await.unwrap();
    assert!(plan.summaries_to_rewrite == 4.0);
    assert_eq!(app.cli.resolves(), 1);
    let choice = json!({ "agent": "claude", "model": "model-1", "effort": "low" });
    assert_eq!(
        app.worker.asked("index.rebuildPlan"),
        [json!({ "projectIds": ["project"], "choice": choice })]
    );
    app.set("indexingEnabled", false);
    assert!(!app.work.is_enabled());
}

#[tokio::test(start_paused = true)]
async fn tells_the_map_of_a_state_that_holds() {
    let app = App::new(&["project"]);
    app.service.attach();
    let status_changed = |state| {
        app.scheduler.is("project", state, None);
        app.work.on_status_changed("project");
    };
    // No map shows the project yet.
    status_changed(State::Writing);
    pass(SUMMARY_PUSH_DEBOUNCE + MARGIN).await;
    app.scheduler
        .skips
        .lock()
        .unwrap()
        .insert("project".to_owned(), 1);
    status_changed(State::Idle);
    pass(SUMMARY_PUSH_DEBOUNCE + MARGIN).await;
    assert!(app.changed().is_empty());

    let snapshot = async || {
        let none = json!({ "documents": 0, "chunks": 0, "tone": "neutral" });
        let wire = json!({
            "projectId": "project",
            "coverage": {
                "indexed": none, "sourceMissingButSearchable": none, "empty": none, "failed": none,
                "notYetIndexed": none, "totalDocumentsWithChunks": 0, "totalChunks": 0,
                "totalEmbeddedChunks": 0, "embeddedFraction": 0, "knownDocumentIdsMatched": 0,
            },
            "index": {
                "corpora": [],
                "summaries": { "written": 0, "finishedTasks": 0, "awaitingRewrite": 0, "writtenWith": [],
                               "skipped": 0, "state": "idle", "retryInMs": null, "choice": null },
                "storageBytes": 0,
            },
            "building": false, "buildProgress": null, "stale": false, "semanticAvailable": true,
        });
        app.worker.answers("graph.snapshot", Ok(wire));
        let wire = app
            .graph
            .snapshot_wire("project", "model", None)
            .await
            .unwrap();
        let summaries = serde_json::to_value(wire.index.summaries).unwrap();
        (summaries["state"].clone(), summaries["skipped"].clone())
    };
    assert_eq!(snapshot().await, (json!("idle"), json!(1)));

    // A pass that ends as it began is no news.
    status_changed(State::Writing);
    status_changed(State::Idle);
    pass(SUMMARY_PUSH_DEBOUNCE + MARGIN).await;
    assert!(app.changed().is_empty());
    status_changed(State::Writing);
    pass(SUMMARY_PUSH_DEBOUNCE + MARGIN).await;
    assert_eq!(app.changed(), ["project"]);
    status_changed(State::Writing);
    pass(SUMMARY_PUSH_DEBOUNCE + MARGIN).await;
    assert!(app.changed().is_empty());

    // The map read it before the pass ended.
    status_changed(State::Writing);
    assert_eq!(snapshot().await.0, "writing");
    app.scheduler.is("project", State::Idle, None);
    pass(SUMMARY_PUSH_DEBOUNCE + MARGIN).await;
    assert_eq!(app.changed(), ["project"]);

    // Another time of the next try is no news either.
    app.scheduler.is(
        "project",
        State::Retrying,
        Some(app.clock.now_ms() + 90_000),
    );
    snapshot().await;
    app.scheduler.is(
        "project",
        State::Retrying,
        Some(app.clock.now_ms() + 150_000),
    );
    app.work.on_status_changed("project");
    pass(SUMMARY_PUSH_DEBOUNCE + MARGIN).await;
    assert!(app.changed().is_empty());
}

async fn writer_of(app: &App, project_id: &str) -> SummaryWriter {
    app.work.resolve_writer(project_id).await.unwrap().unwrap()
}

#[tokio::test(start_paused = true)]
async fn records_each_batch_as_a_call_of_its_project() {
    let app = App::new(&["open", "other"]);
    let usage = json!({ "model": "model-1", "inputTokens": 16000, "cacheCreationInputTokens": 2000,
                        "cacheReadInputTokens": 5000, "outputTokens": 1500, "costUsd": 0.074 });
    let usage: AgentCallUsage = serde_json::from_value(usage).unwrap();
    *app.cli.usage.lock().unwrap() = Some(usage.clone());
    let writer = writer_of(&app, "other").await;
    let written_by = (
        writer.agent.as_str(),
        writer.model.as_deref(),
        writer.effort.as_deref(),
    );
    assert_eq!(written_by, ("claude", Some("model-1"), Some("low")));
    assert_eq!(
        (writer.write)("batch".to_owned()).await.unwrap(),
        "summaries"
    );
    let (call, recorded, outcome) = app.ledger.lock().unwrap().remove(0);
    assert_eq!(
        (recorded, outcome),
        (Some(usage), Ok("summaries".to_owned()))
    );
    assert_eq!(
        (call.project_id.as_str(), call.job, call.agent.as_str()),
        ("other", BackgroundCallJob::TaskSummary, "claude")
    );
    assert_eq!((call.task_id, call.swimlane_id), (None, None));
    assert_eq!(
        (call.requested_model.as_deref(), call.effort.as_deref()),
        (Some("model-1"), Some("low"))
    );
    let [prompt, cli_path, folder, model, effort, run_directory] =
        app.cli.prompts.lock().unwrap().remove(0);
    assert_eq!(
        [prompt, cli_path, model, effort],
        ["batch", "/usr/bin/agent", "model-1", "low"]
    );
    assert!(folder.starts_with("/tmp/"), "{folder}");
    assert!(run_directory.starts_with("/tmp/"), "{run_directory}");
    assert_ne!(folder, run_directory);

    // One that reports no cost, and one that fails.
    *app.cli.usage.lock().unwrap() = None;
    (writer.write)("batch".to_owned()).await.unwrap();
    *app.cli.fails.lock().unwrap() = Some("the agent exited 1");
    let failed = (writer.write)("batch".to_owned()).await.unwrap_err();
    assert_eq!(failed.message, "the agent exited 1");
    let ledger = app.ledger.lock().unwrap();
    let outcomes: Vec<_> = ledger
        .iter()
        .map(|(_, usage, outcome)| (usage, outcome))
        .collect();
    assert_eq!(
        outcomes,
        [
            (&None, &Ok("summaries".to_owned())),
            (&None, &Err("the agent exited 1".to_owned()))
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn has_no_writer_for_a_project_that_is_gone() {
    let app = App::new(&["project"]);
    app.worker
        .answers("summary.fingerprint", Ok(Value::from("fingerprint")));
    assert_eq!(app.work.read_fingerprint("deleted").await, Ok(None));
    assert!(app.work.resolve_writer("deleted").await.unwrap().is_none());
    assert!(app.worker.methods().is_empty());
    assert_eq!(app.cli.resolves(), 0);
    let fingerprint = app.work.read_fingerprint("project").await.unwrap();
    assert_eq!(fingerprint.as_deref(), Some("fingerprint"));
}

#[tokio::test(start_paused = true)]
async fn reads_the_changes_and_the_commits_before_a_pass() {
    let app = App::new(&["project"]);
    let before = tokio::spawn(app.work.before_pass("project"));
    settle().await;
    // The commits wait until the whole branch may be read.
    assert_eq!(
        app.worker.asked("index.sweep"),
        [
            json!({ "projectId": "project", "changes": { "projectPath": "/mock/project" }, "remoteTargets": [] })
        ]
    );
    pass(BRANCH_FULL_READ_DELAY).await;
    before.await.unwrap().unwrap();
    let commits =
        json!({ "projectPath": "/mock/project", "baseBranch": "main", "allowFullRead": true });
    assert_eq!(
        app.worker.asked("index.sweep")[1],
        json!({ "projectId": "project", "commits": commits, "remoteTargets": [] })
    );

    // Afterwards what was written is indexed, and the regions get their names.
    app.worker.forget();
    app.work.on_written("project", true);
    settle().await;
    assert_eq!(app.worker.asked("index.sweep").len(), 1);
    let named = &app.worker.asked("graph.requestRegionNames")[0];
    assert_eq!(
        (&named["projectId"], &named["urgent"]),
        (&json!("project"), &json!(true))
    );
}

#[tokio::test(start_paused = true)]
async fn reads_the_summary_of_a_task_while_they_are_on() {
    let app = App::new(&["project"]);
    let method = "summary.forTask";
    app.worker.answers(method, Ok(json!("What it did.")));
    let summary = app.service.task_summary("project", "task").await;
    assert_eq!(summary.as_deref(), Some("What it did."));
    assert_eq!(
        app.worker.asked(method),
        [json!({ "projectId": "project", "taskId": "task" })]
    );
    app.set("taskSummaries", false);
    assert_eq!(app.service.task_summary("project", "task").await, None);
    assert_eq!(app.worker.methods().len(), 1);
}
