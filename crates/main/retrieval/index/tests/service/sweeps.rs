//! What the worker is asked to read, and when.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use kangentic_protocol::events::event::BoardChange;
use kangentic_retrieval_index::retrieval_service::{
    BRANCH_FULL_READ_DELAY, COMMAND_TERMINAL_INDEX_DEBOUNCE, FINALIZE_DEBOUNCE, IndexedSession,
    LIVE_INDEX_DEBOUNCE, SessionNews, TASK_RECORD_DEBOUNCE,
};
use kangentic_retrieval_index::worker::calls::{CallError, WorkerFailure};
use kangentic_retrieval_index::worker::retrieval_client::RetrievalEvent;
use kangentic_shared_types::{ActivityState, SessionStatus};
use serde_json::{Value, json};

use super::fakes::{App, pass, settle};

/// Longer than any task needs, and much shorter than a wait of the service.
const MARGIN: Duration = Duration::from_millis(100);

fn ids(asked: &[Value], name: &str) -> Vec<String> {
    let mut ids: Vec<String> = asked
        .iter()
        .map(|params| params[name].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn attached(projects: &[&'static str]) -> App {
    let app = App::new(projects);
    app.service.attach();
    app
}

fn activity(session_id: &str, activity: ActivityState) -> SessionNews<'_> {
    SessionNews::Activity {
        session_id,
        activity,
    }
}

#[tokio::test(start_paused = true)]
async fn reads_a_conversation_once_after_it_ended() {
    let app = attached(&["project"]);
    app.sessions.add("one", "project");
    // A suspend is told twice, and the second time restarts the wait.
    app.sessions.suspends("one");
    pass(FINALIZE_DEBOUNCE - MARGIN).await;
    app.sessions.suspends("one");
    pass(FINALIZE_DEBOUNCE - MARGIN).await;
    assert!(app.worker.methods().is_empty());
    pass(MARGIN * 2).await;
    let read = json!({ "projectId": "project", "sessionId": "one", "subagents": true,
                       "changes": { "projectPath": "/mock/project" }, "remoteTargets": [] });
    assert_eq!(app.worker.asked("index.session"), [read]);
    let copy = json!({ "projectId": "project", "sessionId": "one", "remoteTargets": [] });
    assert_eq!(app.worker.asked("archive.session"), [copy]);
    assert_eq!(app.engine.marked(), ["project"]);
    pass(FINALIZE_DEBOUNCE * 2).await;
    assert_eq!(app.worker.methods().len(), 2);

    // Another status is no end, and each session has its own wait.
    app.worker.forget();
    app.sessions.add("two", "other");
    app.sessions.tells(SessionNews::Changed {
        session_id: "one",
        status: SessionStatus::Running,
    });
    pass(FINALIZE_DEBOUNCE + MARGIN).await;
    assert!(app.worker.methods().is_empty());
    app.sessions.suspends("one");
    app.sessions.exits("two");
    pass(FINALIZE_DEBOUNCE + MARGIN).await;
    for method in ["index.session", "archive.session"] {
        let asked = app.worker.asked(method);
        assert_eq!(ids(&asked, "sessionId"), ["one", "two"]);
        assert_eq!(ids(&asked, "projectId"), ["other", "project"]);
    }
}

#[tokio::test(start_paused = true)]
async fn reads_a_conversation_when_its_agent_waits() {
    let app = attached(&["project"]);
    for (session, state) in [
        ("idle", ActivityState::Idle),
        ("permission", ActivityState::Permission),
        ("thinking", ActivityState::Thinking),
    ] {
        app.sessions.add(session, "project");
        app.sessions.tells(activity(session, state));
    }
    pass(LIVE_INDEX_DEBOUNCE - MARGIN).await;
    assert!(app.worker.methods().is_empty());
    pass(MARGIN * 2).await;
    let read = app.worker.asked("index.session");
    assert_eq!(ids(&read, "sessionId"), ["idle", "permission"]);
    assert_eq!(
        (&read[0]["subagents"], &read[0]["changes"]),
        (&json!(false), &Value::Null)
    );
    assert_eq!(
        ids(&app.worker.asked("archive.session"), "sessionId"),
        ["idle", "permission"]
    );

    // The end of a turn and of the session are one copy.
    app.worker.forget();
    app.sessions.tells(activity("idle", ActivityState::Idle));
    app.sessions.suspends("idle");
    pass(FINALIZE_DEBOUNCE * 2).await;
    assert_eq!(app.worker.asked("archive.session").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_last_text_from_a_server() {
    let app = attached(&["project"]);
    app.sessions.add("held", "project");
    app.sessions.add("other", "elsewhere");
    let settled = app.sessions.hold_transcript("held");
    app.sessions.exits("held");
    app.sessions.exits("other");
    pass(FINALIZE_DEBOUNCE * 2).await;
    // It holds up nobody else.
    assert_eq!(
        ids(&app.worker.asked("index.session"), "sessionId"),
        ["other"]
    );
    settled.send(()).unwrap();
    settle().await;
    assert_eq!(
        ids(&app.worker.asked("index.session"), "sessionId"),
        ["held", "other"]
    );

    let late = app.sessions.hold_transcript("held");
    app.sessions.exits("held");
    pass(FINALIZE_DEBOUNCE + MARGIN).await;
    app.worker.forget();
    app.engine.marked();
    app.service.dispose();
    late.send(()).unwrap();
    settle().await;
    assert!(app.worker.methods().is_empty());
    assert!(app.engine.marked().is_empty());
}

#[tokio::test(start_paused = true)]
async fn copies_only_conversations_of_tasks() {
    let app = attached(&["project"]);
    let terminal = IndexedSession {
        transient: true,
        workflow_id: None,
    };
    let workflow = IndexedSession {
        transient: false,
        workflow_id: Some("workflow".to_owned()),
    };
    app.sessions.add_as("terminal", "project", terminal);
    app.sessions.add_as("workflow", "project", workflow);
    app.sessions.add("task", "project");
    for session in ["terminal", "workflow", "task", "unknown"] {
        app.sessions.exits(session);
    }
    // It has left the app before its copy is made.
    app.sessions.remove("task");
    pass(FINALIZE_DEBOUNCE + MARGIN).await;
    assert_eq!(
        ids(&app.worker.asked("archive.session"), "sessionId"),
        ["task"]
    );
    assert_eq!(
        ids(&app.worker.asked("index.session"), "sessionId"),
        ["workflow"]
    );
}

#[tokio::test(start_paused = true)]
async fn copies_also_while_indexing_is_off() {
    let app = attached(&["project"]);
    app.set("indexingEnabled", false);
    app.sessions.add("one", "project");
    app.sessions.add("two", "project");
    app.sessions.suspends("one");
    app.sessions.tells(activity("two", ActivityState::Idle));
    pass(FINALIZE_DEBOUNCE + MARGIN).await;
    assert_eq!(
        ids(&app.worker.asked("archive.session"), "sessionId"),
        ["one", "two"]
    );
    assert_eq!(app.worker.methods().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn does_nothing_once_the_app_ends() {
    let app = attached(&["project"]);
    app.sessions.add("one", "project");
    app.sessions.exits("one");
    app.sessions
        .board_changes("project", BoardChange::TaskUpdated);
    app.service
        .schedule_command_terminal_index("project", "conversation");
    app.service.dispose();
    app.sessions.exits("one");
    app.sessions
        .board_changes("project", BoardChange::TaskUpdated);
    app.service
        .schedule_command_terminal_index("project", "conversation");
    app.service.refresh_records("project");
    app.opens("project");
    app.worker.tells(&RetrievalEvent::Respawned);
    let plan = app.service.rebuild_everything().await.unwrap();
    assert!(plan.summaries_to_rewrite == 0.0);
    pass(BRANCH_FULL_READ_DELAY * 2).await;
    assert!(app.worker.methods().is_empty());
    assert_eq!(app.scheduler.told(), ["dispose "]);
}

#[tokio::test(start_paused = true)]
async fn reads_a_command_terminal_conversation_once_it_ended() {
    let app = App::new(&["project"]);
    let schedule = |conversation| {
        app.service
            .schedule_command_terminal_index("project", conversation);
    };
    let method = "index.commandTerminalConversation";
    schedule("a");
    pass(COMMAND_TERMINAL_INDEX_DEBOUNCE - MARGIN).await;
    schedule("a");
    pass(COMMAND_TERMINAL_INDEX_DEBOUNCE - MARGIN).await;
    assert!(app.worker.asked(method).is_empty());
    pass(MARGIN * 2).await;
    let read = json!({ "projectId": "project", "agentSessionId": "a", "remoteTargets": [] });
    assert_eq!(app.worker.asked(method), [read]);

    app.worker.forget();
    schedule("a");
    schedule("b");
    pass(COMMAND_TERMINAL_INDEX_DEBOUNCE + MARGIN).await;
    assert_eq!(ids(&app.worker.asked(method), "agentSessionId"), ["a", "b"]);

    // Off before the wait is over, and off from the start.
    app.worker.forget();
    schedule("a");
    app.set("indexingEnabled", false);
    pass(COMMAND_TERMINAL_INDEX_DEBOUNCE + MARGIN).await;
    schedule("a");
    app.set("indexingEnabled", true);
    pass(COMMAND_TERMINAL_INDEX_DEBOUNCE + MARGIN).await;
    assert!(app.worker.methods().is_empty());
}

#[tokio::test(start_paused = true)]
async fn searches_command_terminals_only_while_indexing_is_on() {
    let app = App::new(&["project"]);
    let method = "search.commandTerminalConversations";
    let hits = json!([{ "agentSessionId": "a", "snippet": "the rail fix landed", "matchStart": 4, "matchEnd": 8 }]);
    app.worker.answers(method, Ok(hits.clone()));
    let found = app
        .service
        .search_command_terminal_text("project", "rail")
        .await;
    assert_eq!(
        serde_json::to_value(found).unwrap(),
        json!({ "indexingOff": false, "hits": hits })
    );
    assert_eq!(
        app.worker.asked(method),
        [json!({ "projectId": "project", "query": "rail" })]
    );
    app.set("indexingEnabled", false);
    let found = app
        .service
        .search_command_terminal_text("project", "rail")
        .await;
    assert_eq!(
        serde_json::to_value(found).unwrap(),
        json!({ "indexingOff": true, "hits": [] })
    );
    assert_eq!(app.worker.methods().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn reads_everything_of_a_project_that_is_opened() {
    let app = App::new(&["trunk", "other"]);
    app.opens("trunk");
    settle().await;
    assert_eq!(
        app.worker.methods(),
        [
            "index.sweep",
            "transcripts.convertLegacy",
            "archive.sweep",
            "vec.migrateLayout",
            "index.buildWhenQuiet"
        ]
    );
    // Its base branch is that of its settings, and no branch is read whole this soon.
    let sweep = json!({
        "projectId": "trunk", "jobId": "open-1", "reconcileVec": true, "purge": "chunks",
        "conversations": true, "commandTerminals": true, "tasks": true,
        "changes": { "projectPath": "/mock/trunk" },
        "commits": { "projectPath": "/mock/trunk", "baseBranch": "trunk", "allowFullRead": false },
        "code": { "plan": "index", "projectPath": "/mock/trunk", "baseBranch": "trunk", "allowFullRead": false },
        "remoteTargets": [],
    });
    assert_eq!(app.worker.asked("index.sweep"), [sweep]);
    let convert = &app.worker.asked("transcripts.convertLegacy")[0];
    assert_eq!(convert["otherProjectIds"], json!(["other"]));
    assert_eq!(app.engine.marked(), ["trunk"]);
    assert_eq!(app.scheduler.told(), ["request trunk"]);
}

#[tokio::test(start_paused = true)]
async fn copies_the_conversations_of_a_project_that_is_opened_with_indexing_off() {
    let app = App::new(&["one", "two"]);
    app.set("indexingEnabled", false);
    let archive = app.worker.hold("archive.sweep");
    app.opens("one");
    settle().await;
    assert!(app.worker.asked("index.sweep").is_empty());
    let sweeps = app.worker.asked("archive.sweep");
    let job = sweeps[0]["jobId"].as_str().unwrap();
    assert!(job.starts_with("archive-"), "{job}");
    assert_eq!(
        sweeps,
        [json!({ "projectId": "one", "jobId": job, "remoteTargets": [] })]
    );

    // Another project takes its place.
    app.opens("two");
    let cancel = ("job.cancel", json!({ "jobId": job }));
    assert!(app.worker.notes.lock().unwrap().contains(&cancel));
    archive
        .send(Ok(json!({ "archived": 3, "purged": 2 })))
        .unwrap();
    settle().await;
    assert_eq!(
        ids(&app.worker.asked("archive.sweep"), "projectId"),
        ["one", "two"]
    );
}

/// The jobs run on threads of their own here, as in the app, and one must not overtake what its caller sends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sends_in_the_order_of_the_original_on_many_threads() {
    let position = |app: &App, method| app.worker.methods().iter().position(|sent| *sent == method);
    for _ in 0..10 {
        let app = App::new(&["project"]);
        app.desk.is_slow.store(true, Ordering::Relaxed);
        app.set("indexingEnabled", false);
        app.opens("project");
        let archive = loop {
            if let Some(archive) = position(&app, "archive.sweep") {
                break archive;
            }
            tokio::task::yield_now().await;
        };
        assert!(position(&app, "transcripts.convertLegacy") < Some(archive));
        assert!(position(&app, "transcripts.convertLegacy").is_some());

        app.set("indexingEnabled", true);
        app.worker.forget();
        app.work.on_written("project", true);
        let sweep = loop {
            if let Some(sweep) = position(&app, "index.sweep") {
                break sweep;
            }
            tokio::task::yield_now().await;
        };
        assert!(position(&app, "graph.requestRegionNames") < Some(sweep));
        assert!(position(&app, "graph.requestRegionNames").is_some());
    }
}

/// The conversations wait until the project is opened or its own settings are saved, as in 0.74.0.
#[tokio::test(start_paused = true)]
async fn reads_the_records_of_the_open_project_when_indexing_is_turned_on() {
    let app = App::new(&["project", "other"]);
    app.set("indexingEnabled", false);
    app.service.reconcile_embed_worker();
    settle().await;
    assert!(app.worker.asked("index.sweep").is_empty());
    app.set("indexingEnabled", true);
    app.service.reconcile_embed_worker();
    settle().await;
    let sweeps = app.worker.asked("index.sweep");
    assert_eq!(ids(&sweeps, "projectId"), ["project"]);
    assert_eq!(sweeps[0]["tasks"], true);
    assert_eq!(sweeps[0]["purge"], "state");
    assert_ne!(sweeps[0]["conversations"], true);
}

#[tokio::test(start_paused = true)]
async fn skips_a_project_that_was_left_before_its_turn() {
    let app = App::new(&["one", "two"]);
    let records = app.worker.hold("index.sweep");
    app.service.refresh_records("one");
    settle().await;
    app.opens("one");
    settle().await;
    *app.desk.open.lock().unwrap() = Some("two");
    records.send(Ok(json!({}))).unwrap();
    settle().await;
    assert_eq!(app.worker.asked("index.sweep").len(), 1);
    assert!(app.worker.asked("archive.sweep").is_empty());
}

#[tokio::test(start_paused = true)]
async fn sweeps_a_project_again_that_is_opened_twice() {
    let app = App::new(&["one"]);
    let first = app.worker.hold("index.sweep");
    app.opens("one");
    settle().await;
    app.opens("one");
    settle().await;
    // The sweep that runs is of the same project, so it goes on.
    assert!(app.worker.cancelled().is_empty());
    first.send(Ok(json!({}))).unwrap();
    settle().await;
    assert_eq!(
        ids(&app.worker.asked("index.sweep"), "projectId"),
        ["one", "one"]
    );
}

#[tokio::test(start_paused = true)]
async fn sweeps_the_open_project_again_after_a_restart() {
    let app = attached(&["one"]);
    app.worker.tells(&RetrievalEvent::Ready);
    settle().await;
    assert!(app.worker.methods().is_empty());
    app.worker.tells(&RetrievalEvent::Respawned);
    settle().await;
    assert_eq!(ids(&app.worker.asked("index.sweep"), "projectId"), ["one"]);
}

#[tokio::test(start_paused = true)]
async fn reads_a_board_again_once_it_settled() {
    let app = attached(&["project"]);
    let changed = json!({ "tasks": { "indexed": 1, "removed": 0 } });
    app.worker.answers("index.sweep", Ok(changed));
    app.sessions
        .board_changes("project", BoardChange::TaskUpdated);
    pass(TASK_RECORD_DEBOUNCE - MARGIN).await;
    app.sessions
        .board_changes("project", BoardChange::TaskCreated);
    pass(TASK_RECORD_DEBOUNCE - MARGIN).await;
    assert!(app.worker.methods().is_empty());
    pass(MARGIN * 2).await;
    let sweep = json!({
        "projectId": "project", "purge": "state", "tasks": true, "changes": { "projectPath": "/mock/project" },
        "commits": { "projectPath": "/mock/project", "baseBranch": "main", "allowFullRead": false },
        "code": { "plan": "index", "projectPath": "/mock/project", "baseBranch": "main", "allowFullRead": false },
        "remoteTargets": [],
    });
    assert_eq!(app.worker.asked("index.sweep"), [sweep]);
    assert_eq!(app.engine.marked(), ["project"]);
    assert_eq!(app.changed(), ["project"]);
    assert_eq!(app.scheduler.told(), ["request project"]);

    // Neither changes the record of a task.
    app.worker.forget();
    app.sessions
        .board_changes("project", BoardChange::SwimlaneUpdated);
    app.sessions
        .board_changes("project", BoardChange::CommandTerminalsChanged);
    pass(TASK_RECORD_DEBOUNCE * 2).await;
    assert!(app.worker.methods().is_empty());
}

#[tokio::test(start_paused = true)]
async fn passes_on_only_what_a_sweep_changed() {
    let app = App::new(&["project"]);
    for (answer, has_new_text, has_changed) in [
        (json!({}), false, false),
        (
            json!({ "tasks": { "indexed": 0, "removed": 1 } }),
            true,
            true,
        ),
        (json!({ "changes": { "indexed": 1 } }), true, true),
        (json!({ "code": { "indexed": 1 } }), true, true),
        (json!({ "purged": 1 }), false, true),
        // Commits have no vector.
        (json!({ "commits": { "indexed": 1 } }), false, true),
        (json!({ "commits": { "removed": 1 } }), false, true),
        (json!({ "commits": { "relinked": 1 } }), false, true),
        (json!({ "code": { "removed": 1 } }), false, true),
    ] {
        app.worker.answers("index.sweep", Ok(answer.clone()));
        app.service.refresh_records("project");
        settle().await;
        assert_eq!(
            app.engine.marked().len(),
            usize::from(has_new_text),
            "{answer}"
        );
        assert_eq!(app.changed().len(), usize::from(has_changed), "{answer}");
    }

    // The map shows how much has a vector.
    app.service.attach();
    let on_embedded = app.engine.on_embedded.lock().unwrap().clone().unwrap();
    on_embedded("project");
    assert_eq!(app.changed(), ["project"]);
}

#[tokio::test(start_paused = true)]
async fn sweeps_no_project_that_is_gone() {
    let app = App::new(&["here"]);
    app.service.refresh_records("deleted");
    app.service.refresh_records("here");
    settle().await;
    assert_eq!(ids(&app.worker.asked("index.sweep"), "projectId"), ["here"]);

    // When nobody can say whether it is there, it is swept without its folder.
    app.worker.forget();
    app.desk.get_fails.store(true, Ordering::Relaxed);
    app.service.refresh_records("here");
    settle().await;
    let sweep = &app.worker.asked("index.sweep")[0];
    assert_eq!(sweep["changes"], json!({ "projectPath": null }));
    assert_eq!(sweep.get("commits"), None);
}

#[tokio::test(start_paused = true)]
async fn reads_a_whole_branch_only_a_minute_after_the_launch() {
    let allowed = |sweep: &Value| {
        [
            sweep["commits"]["allowFullRead"].clone(),
            sweep["code"]["allowFullRead"].clone(),
        ]
    };
    for deferred in [
        json!({ "commits": { "deferred": true } }),
        json!({ "code": { "deferred": true } }),
        json!({ "commits": { "deferred": true }, "code": { "deferred": true } }),
    ] {
        let app = App::new(&["project"]);
        app.worker.answers("index.sweep", Ok(deferred));
        app.service.refresh_records("project");
        app.service.refresh_records("project");
        pass(BRANCH_FULL_READ_DELAY - MARGIN).await;
        assert_eq!(app.worker.asked("index.sweep").len(), 2);
        app.worker.answers("index.sweep", Ok(json!({})));
        pass(MARGIN * 2).await;
        let sweeps = app.worker.asked("index.sweep");
        assert_eq!(sweeps.len(), 3);
        assert_eq!(allowed(&sweeps[1]), [false, false]);
        assert_eq!(allowed(&sweeps[2]), [true, true]);
    }
}

#[tokio::test(start_paused = true)]
async fn has_the_worker_index_source_code_only_where_it_can_be_embedded() {
    let app = App::new(&["project"]);
    let mut plans = Vec::new();
    for (supported, source_code) in [(true, true), (true, false), (false, true)] {
        app.models.supported.store(supported, Ordering::Relaxed);
        app.set("sourceCode", source_code);
        app.worker.forget();
        app.service.refresh_records("project");
        settle().await;
        plans.push(app.worker.asked("index.sweep")[0]["code"]["plan"].clone());
    }
    assert_eq!(plans, ["index", "clear", "keep"]);
}

#[tokio::test(start_paused = true)]
async fn upgrades_the_storage_until_it_is_stopped() {
    for (stopped, goes_on) in [
        (Some("project"), false),
        (Some("other"), true),
        (None, false),
    ] {
        let app = App::new(&["project", "other"]);
        app.set("indexingEnabled", false);
        let conversion = app.worker.hold("transcripts.convertLegacy");
        app.opens("project");
        settle().await;
        // It runs already, so a second open starts no other.
        app.opens("project");
        settle().await;
        let conversions = app.worker.asked("transcripts.convertLegacy");
        assert_eq!(conversions.len(), 1);
        app.service.stop(stopped);
        let cancel = ("job.cancel", json!({ "jobId": conversions[0]["jobId"] }));
        assert_eq!(app.worker.notes.lock().unwrap().contains(&cancel), !goes_on);
        conversion
            .send(Ok(
                json!({ "converted": 2, "bytes": 2_097_152, "moved": 1 }),
            ))
            .unwrap();
        settle().await;
        for method in ["vec.migrateLayout", "index.buildWhenQuiet"] {
            let asked = app.worker.asked(method);
            assert_eq!(asked.len(), usize::from(goes_on), "{method}");
            for step in asked {
                assert_eq!(step["projectId"], "project");
                assert_ne!(step["jobId"], conversions[0]["jobId"]);
            }
        }
    }
}

/// The worker forgets a cancel for a job it has not got yet.
#[tokio::test(start_paused = true)]
async fn cancels_again_what_was_stopped_on_its_way() {
    for (method, stopped) in [
        ("index.sweep", Some("project")),
        ("archive.sweep", Some("project")),
        ("transcripts.convertLegacy", None),
        ("vec.migrateLayout", None),
        ("index.buildWhenQuiet", None),
    ] {
        let app = App::new(&["project"]);
        app.set("indexingEnabled", method == "index.sweep");
        let service = Arc::clone(&app.service);
        app.worker.before(method, move || service.stop(stopped));
        app.opens("project");
        settle().await;
        let job = app.worker.asked(method)[0]["jobId"].clone();
        let cancels = app.worker.cancelled().into_iter().filter(|id| *id == job);
        assert_eq!(cancels.count(), 2, "{method}");
    }
}

#[tokio::test(start_paused = true)]
async fn sends_no_sweep_of_a_project_that_was_left_while_it_was_made() {
    let app = App::new(&["project"]);
    let service = Arc::clone(&app.service);
    *app.desk.on_branch.lock().unwrap() = Some(Box::new(move || service.stop(Some("project"))));
    app.opens("project");
    settle().await;
    assert!(app.worker.methods().is_empty());
    assert!(app.worker.cancelled().is_empty());
}

#[tokio::test(start_paused = true)]
async fn goes_on_after_a_job_that_panicked() {
    let app = App::new(&["project"]);
    app.worker
        .before("index.sweep", || unreachable!("a mistake in a job"));
    app.service.refresh_records("project");
    app.service.refresh_records("project");
    settle().await;
    assert_eq!(app.worker.asked("index.sweep").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn goes_on_with_the_next_job_after_one_that_failed() {
    let app = App::new(&["one"]);
    let failures = [
        CallError::Unavailable("The retrieval worker exited".to_owned()),
        CallError::Failed(WorkerFailure {
            message: "Project Fix Acme billing was closed for deletion".to_owned(),
            name: Some("Error".to_owned()),
            code: None,
        }),
    ];
    for failure in failures {
        app.worker.forget();
        let sweep = app.worker.hold("index.sweep");
        app.service.refresh_records("one");
        app.service.refresh_records("one");
        settle().await;
        sweep.send(Err(failure)).unwrap();
        settle().await;
        assert_eq!(app.worker.asked("index.sweep").len(), 2);
    }
    // What the worker answers is reported where its answer arrives.
    assert!(app.reports.0.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn empties_every_index_and_fills_the_open_one() {
    let app = App::new(&["b", "a", "c"]);
    let rebuilt = json!({ "summariesToRewrite": 7, "reset": ["b", "c"] });
    app.worker.answers("index.rebuild", Ok(rebuilt));
    let plan = app.service.rebuild_everything().await.unwrap();
    assert!(plan.summaries_to_rewrite == 7.0);
    let choice = json!({ "agent": "claude", "model": "model-1", "effort": "low" });
    assert_eq!(
        app.worker.asked("index.rebuild"),
        [json!({ "projectIds": ["b", "a", "c"], "choice": choice })]
    );
    // One that was not emptied is caught up still.
    assert_eq!(
        app.scheduler.told(),
        ["invalidate b", "invalidate c", "request b"]
    );
    settle().await;
    let sweeps = app.worker.asked("index.sweep");
    assert_eq!(ids(&sweeps, "projectId"), ["b"]);
    assert_eq!(sweeps[0]["code"]["plan"], "index");
    assert_eq!(app.scheduler.told(), ["request b"]);

    // With summaries off none is written again, and with no project open nothing is read.
    app.worker.forget();
    app.set("taskSummaries", false);
    *app.desk.open.lock().unwrap() = None;
    app.service.rebuild_everything().await.unwrap();
    settle().await;
    assert_eq!(app.worker.methods(), ["index.rebuild"]);
    assert_eq!(app.worker.asked("index.rebuild")[0]["choice"], Value::Null);

    app.desk.list_fails.store(true, Ordering::Relaxed);
    let failed = app.service.rebuild_everything().await.unwrap_err();
    assert_eq!(failed.to_string(), "the registry could not be read");
}
