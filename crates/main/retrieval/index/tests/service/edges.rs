//! What the service does when it cannot ask, cannot make a folder, or was overtaken by the app.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use kangentic_retrieval_index::retrieval_service::{FINALIZE_DEBOUNCE, RebuildError};
use kangentic_retrieval_index::worker::retrieval_client::RetrievalEvent;
use serde_json::{Value, json};

use super::fakes::{App, pass, settle};
use kangentic_port_fixtures::Log;

#[tokio::test(start_paused = true)]
async fn says_why_a_summary_could_not_be_written() {
    // Nobody can say which CLI this project uses.
    let app = App::new(&["project"]);
    app.desk.get_fails.store(true, Ordering::Relaxed);
    let error = app.work.resolve_writer("project").await.err().unwrap();
    assert_eq!(
        (error.name.as_deref(), error.message.as_str()),
        (Some("Error"), "the registry could not be read")
    );

    // The run gets no folder of its own.
    app.desk.get_fails.store(false, Ordering::Relaxed);
    let writer = app.work.resolve_writer("project").await.unwrap().unwrap();
    app.files.fill_up();
    let error = (writer.write)("batch".to_owned()).await.unwrap_err();
    assert_eq!(
        (error.name.as_deref(), error.message.as_str()),
        (Some("Error"), "no space left on the device")
    );
    assert!(app.cli.prompts.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn does_nothing_for_the_scheduler_once_the_service_is_gone() {
    let app = App::new(&["project"]);
    let App {
        service,
        work,
        worker,
        cli,
        ..
    } = app;
    drop(service);
    assert!(!work.is_enabled());
    assert_eq!(work.read_fingerprint("project").await, Ok(None));
    assert!(work.resolve_writer("project").await.unwrap().is_none());
    assert_eq!(work.before_pass("project").await, Ok(()));
    work.on_written("project", true);
    work.on_status_changed("project");
    settle().await;
    assert!(worker.methods().is_empty());
    assert_eq!(cli.resolves(), 0);
}

#[tokio::test(start_paused = true)]
async fn plans_a_rebuild_with_the_first_project_when_none_is_open() {
    let app = App::new(&["a", "b"]);
    *app.desk.open.lock().unwrap() = None;
    let plan = app.service.rebuild_plan().await.unwrap();
    assert!(plan.summaries_to_rewrite == 4.0);
    // The writer is the one that the first project would use.
    assert_eq!(*app.desk.settings_read_of.lock().unwrap(), ["/mock/a"]);
    let choice = json!({ "agent": "claude", "model": "model-1", "effort": "low" });
    assert_eq!(
        app.worker.asked("index.rebuildPlan"),
        [json!({ "projectIds": ["a", "b"], "choice": choice })]
    );

    // There is no CLI to write with, and then no project at all.
    app.worker.forget();
    app.cli.installed.store(false, Ordering::Relaxed);
    let plan = app.service.rebuild_plan().await.unwrap();
    assert!(plan.summaries_to_rewrite == 0.0);
    app.cli.installed.store(true, Ordering::Relaxed);
    app.desk.projects.lock().unwrap().clear();
    let plan = app.service.rebuild_plan().await.unwrap();
    assert!(plan.summaries_to_rewrite == 0.0);
    assert!(app.worker.methods().is_empty());

    app.desk.list_fails.store(true, Ordering::Relaxed);
    let refused = app.service.rebuild_plan().await;
    assert!(
        matches!(&refused, Err(RebuildError::Projects(error))
            if error.message == "the registry could not be read"),
        "{refused:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn looks_for_no_writer_with_settings_that_changed_while_it_read_them() {
    let app = App::new(&["project"]);
    let service = Arc::clone(&app.service);
    let desk = Arc::clone(&app.desk);
    // The summaries are turned off while the first search reads that they are on.
    *app.desk.on_settings.lock().unwrap() = Some(Box::new(move || {
        desk.knowledge_graph.lock().unwrap()["taskSummaries"] = Value::from(false);
        service.reconcile_embed_worker();
    }));
    app.service.reconcile_embed_worker();
    settle().await;
    assert_eq!(app.cli.resolves(), 0);
}

#[tokio::test(start_paused = true)]
async fn writes_down_that_the_open_project_could_not_be_swept_after_a_restart() {
    let log = Log::listen();
    let app = App::new(&["project"]);
    app.service.attach();
    app.desk.get_fails.store(true, Ordering::Relaxed);
    app.worker.tells(&RetrievalEvent::Respawned);
    settle().await;
    log.assert_says(
        &[
            "WARN",
            "could not sweep the open project after a worker restart: the registry could not be read",
        ],
        &[],
    );
    assert!(app.worker.asked("index.sweep").is_empty());

    // A project the app no longer knows is nothing to write about.
    app.desk.get_fails.store(false, Ordering::Relaxed);
    app.desk.projects.lock().unwrap().clear();
    app.worker.tells(&RetrievalEvent::Respawned);
    settle().await;
    assert!(app.worker.asked("index.sweep").is_empty());
}

#[tokio::test(start_paused = true)]
async fn starts_the_embedding_worker_ahead_of_a_question_until_the_app_ends() {
    let app = App::new(&["project"]);
    app.service.prewarm_embed_worker();
    assert_eq!(*app.engine.prewarmed.lock().unwrap(), 1);
    app.service.dispose();
    app.service.prewarm_embed_worker();
    assert_eq!(*app.engine.prewarmed.lock().unwrap(), 1);
}

#[tokio::test(start_paused = true)]
async fn downloads_no_model_once_the_app_ends() {
    let app = App::new(&["project"]);
    app.models.present.store(false, Ordering::Relaxed);
    app.service.dispose();
    app.service.status().await;
    assert!(app.models.downloads.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn reads_no_conversation_when_indexing_was_turned_off_while_it_settled() {
    let app = App::new(&["project"]);
    app.service.attach();
    app.sessions.add("one", "project");
    app.sessions.exits("one");
    app.set("indexingEnabled", false);
    pass(FINALIZE_DEBOUNCE * 2).await;
    assert!(app.worker.asked("index.session").is_empty());
    // Its copy is kept all the same.
    assert_eq!(app.worker.asked("archive.session").len(), 1);
}

/// Opened with indexing off, so that only the copy of the conversations is left to do.
#[tokio::test(start_paused = true)]
async fn copies_nothing_of_a_project_that_was_left_while_the_servers_were_asked() {
    let app = App::new(&["project", "other"]);
    app.set("indexingEnabled", false);
    let desk = Arc::clone(&app.desk);
    app.opens("project");
    *app.on_servers.lock().unwrap() = Some(Box::new(move || {
        *desk.open.lock().unwrap() = Some("other");
    }));
    settle().await;
    assert!(app.on_servers.lock().unwrap().is_none());
    assert!(app.worker.asked("archive.sweep").is_empty());
}

/// The upkeep of the project that was left takes no further step.
#[tokio::test(start_paused = true)]
async fn goes_on_with_the_upkeep_of_the_project_that_is_open_now() {
    let app = App::new(&["one", "two"]);
    app.set("indexingEnabled", false);
    let converted = || Ok(json!({ "converted": 0, "bytes": 0, "moved": 0 }));
    let first = app.worker.hold("transcripts.convertLegacy");
    app.opens("one");
    settle().await;
    let second = app.worker.hold("transcripts.convertLegacy");
    app.opens("two");
    settle().await;
    first.send(converted()).unwrap();
    settle().await;
    assert!(app.worker.asked("vec.migrateLayout").is_empty());
    second.send(converted()).unwrap();
    settle().await;
    let migrated = app.worker.asked("vec.migrateLayout");
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0]["projectId"], "two");
}
