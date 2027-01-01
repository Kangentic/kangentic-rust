//! What Settings shows of the index, and the download of the model.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use kangentic_retrieval_index::retrieval_service::{
    BranchReading, DownloadProgress, EmbedEngineState,
};
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_shared_types::{KnowledgeGraphSummaryCountsState as State, Number};
use serde_json::{Value, json};

use super::fakes::{App, CAUGHT_UP, Held, caught, project, settle};

async fn status(app: &App) -> Value {
    serde_json::to_value(app.service.status().await).unwrap()
}

fn source(count: u32, percent: Option<u32>, minutes_left: Option<f64>) -> Value {
    json!({ "count": count, "percent": percent, "minutesLeft": minutes_left })
}

/// `serde_json` tells 1 from 1.0, and JavaScript does not.
fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, value)| right.get(key).is_some_and(|other| same(value, other)))
        }
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        _ => left == right,
    }
}

#[tokio::test(start_paused = true)]
async fn says_why_the_worker_of_the_model_stopped() {
    let app = App::new(&["project"]);
    let reason = "exited with code 1: Error: Cannot find module 'onnxruntime-common'";
    for (reason, load_failed) in [(Some(reason), false), (Some(reason), true), (None, false)] {
        *app.engine.state.lock().unwrap() = EmbedEngineState {
            worker_crashed: true,
            worker_crash_reason: reason.map(str::to_owned),
            worker_load_failed: load_failed,
            ..EmbedEngineState::default()
        };
        let shown = status(&app).await;
        assert_eq!(shown["semantic"], "error");
        assert_eq!(shown.get("workerError").and_then(Value::as_str), reason);
        assert_eq!(
            shown.get("workerLoadFailed"),
            load_failed.then_some(&json!(true))
        );
        // It gets no more work.
        assert!(app.engine.marked().is_empty());
    }
    app.set("enabled", false);
    let shown = status(&app).await;
    assert_eq!(
        (&shown["semantic"], shown.get("workerError")),
        (&json!("disabled"), None)
    );
}

#[tokio::test(start_paused = true)]
async fn says_whether_it_searches_by_meaning() {
    let app = App::new(&["project"]);
    for (device, name) in [
        ("dml", "DirectML (GPU)"),
        ("webgpu", "WebGPU (GPU)"),
        ("cpu", "CPU"),
        ("coreml", "coreml"),
    ] {
        app.engine.state.lock().unwrap().active_device = Some(device.to_owned());
        let shown = status(&app).await;
        assert_eq!(
            (&shown["semantic"], &shown["activeBackend"]),
            (&json!("hybrid"), &json!(name))
        );
        assert_eq!(shown["model"]["state"], "ready");
        assert_eq!(
            (shown.get("workerError"), shown.get("vecError")),
            (None, None)
        );
        assert_eq!(app.engine.marked(), ["project"]);
    }

    let error = "vec0.dll: the specified module could not be found";
    let without = json!({ "hasVec": false, "vecError": error, "projects": [] });
    app.worker.answers("status.indexAll", Ok(without));
    let shown = status(&app).await;
    assert_eq!(
        (&shown["semantic"], &shown["vecError"]),
        (&json!("lexical"), &json!(error))
    );

    let reason = "The retrieval worker stopped (exited with code 1)";
    *app.worker.unavailable.lock().unwrap() = Some(reason.to_owned());
    let down = CallError::Unavailable(reason.to_owned());
    app.worker.answers("status.indexAll", Err(down));
    app.code.inputs.lock().unwrap().clear();
    let shown = status(&app).await;
    assert_eq!(
        (&shown["semantic"], &shown["vecError"]),
        (&json!("lexical"), &json!(reason))
    );
    for line in ["sources", "summaries", "code"] {
        assert_eq!(shown.get(line), None);
    }
    assert!(app.code.inputs.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn drains_a_project_nobody_opened() {
    type Prevent = fn(&App);
    let nothing: Prevent = |_| {};
    let cases: [(Prevent, bool); 6] = [
        (nothing, true),
        (
            |app| app.models.present.store(false, Ordering::Relaxed),
            false,
        ),
        (
            |app| app.engine.state.lock().unwrap().worker_crashed = true,
            false,
        ),
        (|app| app.set("enabled", false), false),
        (|app| app.set("indexingEnabled", false), false),
        (
            |app| app.models.supported.store(false, Ordering::Relaxed),
            false,
        ),
    ];
    for (index, (prevent, drains)) in cases.into_iter().enumerate() {
        let app = App::new(&["open", "waiting"]);
        app.worker.indexes("open", &CAUGHT_UP);
        let waiting = Held {
            waiting: 12,
            ..CAUGHT_UP
        };
        app.worker.indexes("waiting", &waiting);
        // The download that a missing model starts would mark the open project.
        let _download = app.models.hold_download();
        prevent(&app);
        status(&app).await;
        let marked = app.engine.marked().contains(&"waiting".to_owned());
        assert_eq!(marked, drains, "{index}");
    }

    // Code counts only while it is indexed.
    for source_code in [false, true] {
        let app = App::new(&["open", "code"]);
        app.set("sourceCode", source_code);
        let code = Held {
            code: Some((4, 40, 40)),
            ..CAUGHT_UP
        };
        app.worker.indexes("code", &code);
        status(&app).await;
        assert_eq!(
            app.engine.marked().contains(&"code".to_owned()),
            source_code
        );
    }
}

#[tokio::test(start_paused = true)]
async fn drains_what_the_map_finds_waiting() {
    let app = App::new(&["project"]);
    app.service.attach();
    let show = async |corpora: &[&str]| {
        let none = json!({ "documents": 0, "chunks": 0, "tone": "neutral" });
        let corpora: Vec<Value> = corpora
            .iter()
            .map(|corpus| {
                json!({ "corpus": corpus, "documents": 1, "chunks": 2, "embeddedChunks": 1, "embeds": true })
            })
            .collect();
        let wire = json!({
            "projectId": "project",
            "coverage": {
                "indexed": none, "sourceMissingButSearchable": none, "empty": none, "failed": none,
                "notYetIndexed": none, "totalDocumentsWithChunks": 0, "totalChunks": 0,
                "totalEmbeddedChunks": 0, "embeddedFraction": 0, "knownDocumentIdsMatched": 0,
            },
            "index": {
                "corpora": corpora,
                "summaries": { "written": 0, "finishedTasks": 0, "awaitingRewrite": 0, "writtenWith": [],
                               "skipped": 0, "state": "idle", "retryInMs": null, "choice": null },
                "storageBytes": 0,
            },
            "building": false, "buildProgress": null, "stale": false, "semanticAvailable": true,
        });
        app.worker.answers("graph.snapshot", Ok(wire));
        app.graph
            .snapshot_wire("project", "model", None)
            .await
            .unwrap();
        app.engine.marked()
    };
    app.set("sourceCode", false);
    assert_eq!(show(&["conversation"]).await, ["project"]);
    assert!(show(&["code"]).await.is_empty());
    assert_eq!(show(&["code", "conversation"]).await, ["project"]);
    app.set("sourceCode", true);
    assert_eq!(show(&["code"]).await, ["project"]);
    app.models.supported.store(false, Ordering::Relaxed);
    assert!(show(&["code"]).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn shows_the_share_that_has_a_vector() {
    let app = App::new(&["open", "other", "empty"]);
    app.worker.indexes(
        "open",
        &Held {
            conversations: 2,
            chunks: 10,
            ..CAUGHT_UP
        },
    );
    let other = Held {
        conversations: 3,
        chunks: 30,
        waiting: 20,
        ..CAUGHT_UP
    };
    app.worker.indexes("other", &other);
    let conversations = async || status(&app).await["sources"]["conversations"].clone();
    assert!(same(&conversations().await, &source(5, Some(50), None)));
    app.engine.state.lock().unwrap().chunks_per_minute = Some(Number::from(10_u32));
    assert!(same(
        &conversations().await,
        &source(5, Some(50), Some(2.0))
    ));

    // The card needs no open project.
    *app.desk.open.lock().unwrap() = None;
    assert!(same(
        &conversations().await,
        &source(5, Some(50), Some(2.0))
    ));
    app.set("enabled", false);
    assert!(same(&conversations().await, &source(5, None, None)));

    app.set("enabled", true);
    let read = json!({ "projectId": "open", "corpora": [{ "corpus": "conversation", "documents": 2, "chunks": 10,
        "embeddedChunks": 6, "embeds": true }], "summaries": { "written": 0, "finishedTasks": 0,
        "awaitingRewrite": 0, "writtenWith": [], "skipped": 0, "state": "idle", "retryInMs": null,
        "choice": null } });
    let without = json!({ "hasVec": false, "vecError": null, "projects": [read] });
    app.worker.answers("status.indexAll", Ok(without));
    assert!(same(&conversations().await, &source(2, None, None)));
}

#[tokio::test(start_paused = true)]
async fn shows_zeros_before_anything_is_indexed_and_nothing_without_a_project() {
    let app = App::new(&["empty"]);
    let shown = status(&app).await;
    for name in ["conversations", "tasks", "commits"] {
        assert!(
            same(&shown["sources"][name], &source(0, None, None)),
            "{name}"
        );
    }
    assert!(same(&shown["summaries"]["finishedTasks"], &json!(0)));
    assert_eq!(shown["summaries"]["state"], "idle");

    let no_projects = App::new(&[]);
    *no_projects.desk.open.lock().unwrap() = Some("gone");
    let unreadable = App::new(&["project"]);
    unreadable.desk.list_fails.store(true, Ordering::Relaxed);
    let off = App::new(&["project"]);
    off.set("indexingEnabled", false);
    for (app, indexing) in [(no_projects, true), (unreadable, true), (off, false)] {
        let shown = status(&app).await;
        assert_eq!(shown["indexingEnabled"], indexing);
        for line in ["sources", "summaries", "code"] {
            assert_eq!(shown.get(line), None, "{line}");
        }
        assert!(app.worker.asked("status.indexAll").is_empty());
        assert!(app.code.sized.lock().unwrap().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn sums_the_summaries_of_every_project() {
    let app = App::new(&["open", "behind"]);
    let open = Held {
        written: 10,
        finished: 10,
        ..CAUGHT_UP
    };
    app.worker.indexes("open", &open);
    let behind = Held {
        finished: 6,
        ..CAUGHT_UP
    };
    app.worker.indexes("behind", &behind);
    // The first look finds out who writes them.
    let first = status(&app).await["summaries"].clone();
    assert_eq!(
        (&first["choice"], &first["state"], &first["minutesLeft"]),
        (&Value::Null, &json!("idle"), &Value::Null)
    );
    settle().await;

    app.scheduler.is("behind", State::Writing, None);
    app.scheduler
        .skips
        .lock()
        .unwrap()
        .insert("behind".to_owned(), 1);
    *app.scheduler.per_minute.lock().unwrap() = Some(Number::from(5_u32));
    let shown = status(&app).await["summaries"].clone();
    let choice = json!({ "agent": "claude", "model": "model-1", "effort": "low" });
    assert!(same(&shown["written"], &json!(10)));
    assert!(same(&shown["finishedTasks"], &json!(16)));
    assert!(same(&shown["skipped"], &json!(1)));
    assert!(same(&shown["minutesLeft"], &json!(1)));
    assert_eq!(
        (&shown["state"], &shown["choice"]),
        (&json!("writing"), &choice)
    );
    // It was found once, and is known since.
    assert_eq!(app.cli.resolves(), 1);

    app.set("enabled", false);
    assert_eq!(status(&app).await.get("summaries"), None);
}

#[tokio::test(start_paused = true)]
async fn counts_down_to_the_next_try() {
    let app = App::new(&["project"]);
    app.worker.indexes("project", &CAUGHT_UP);
    for (state, retry_in, shown_wait) in [
        (State::Retrying, Some(90_000), json!(90_000)),
        (State::Retrying, Some(0), json!(0)),
        (State::Retrying, Some(-5_000), json!(0)),
        (State::Idle, None, Value::Null),
        (State::Writing, None, Value::Null),
    ] {
        let retry_at = retry_in.map(|wait| app.clock.now_ms() + wait);
        app.scheduler.is("project", state, retry_at);
        let shown = status(&app).await["summaries"].clone();
        assert!(same(&shown["retryInMs"], &shown_wait), "{shown}");
        assert_eq!(shown["state"], serde_json::to_value(state).unwrap());
    }
}

#[tokio::test(start_paused = true)]
async fn sizes_a_branch_only_while_no_code_is_indexed() {
    let app = App::new(&["open", "other"]);
    app.worker.indexes("open", &CAUGHT_UP);
    app.worker.indexes("other", &CAUGHT_UP);
    let look = async || {
        let is_shown = status(&app).await.get("code").is_some();
        let sized = std::mem::take(&mut *app.code.sized.lock().unwrap());
        (is_shown, sized, app.code.inputs.lock().unwrap().pop())
    };
    let (is_shown, sized, input) = look().await;
    assert!(is_shown);
    assert_eq!(sized, ["open /mock/open main"]);
    let input = input.unwrap();
    assert!(input.on && input.documents == 0.0 && input.branch_size == BranchReading::NoCommit);

    // With no project open, or one nobody knows, there is none to size.
    for open in [None, Some("gone")] {
        *app.desk.open.lock().unwrap() = open;
        assert_eq!(look().await, (false, Vec::new(), None));
    }

    // The index knows its own size.
    let code = Held {
        code: Some((40, 400, 0)),
        ..CAUGHT_UP
    };
    app.worker.indexes("other", &code);
    let (is_shown, sized, input) = look().await;
    let input = input.unwrap();
    assert!(is_shown && sized.is_empty());
    assert!(input.documents == 40.0 && input.chunks == 400.0 && input.embedded == 400.0);
    assert_eq!(input.branch_size, BranchReading::Unread);

    // While code is off, what another project holds says nothing of what this one would.
    *app.desk.open.lock().unwrap() = Some("open");
    app.set("sourceCode", false);
    let (_, sized, input) = look().await;
    let input = input.unwrap();
    assert_eq!(sized, ["open /mock/open main"]);
    assert!(!input.on && input.documents == 0.0);
    app.set("enabled", false);
    assert_eq!(look().await, (false, Vec::new(), None));
}

#[tokio::test(start_paused = true)]
async fn downloads_the_model_that_is_missing() {
    let app = App::new(&["project"]);
    app.models.present.store(false, Ordering::Relaxed);
    let end = app.models.hold_download();
    let shown = status(&app).await;
    assert_eq!(
        (&shown["semantic"], &shown["model"]["state"]),
        (&json!("downloading"), &json!("downloading"))
    );
    assert!(same(&shown["modelProgress"], &json!(0)));
    let (model, on_progress) = app.models.downloads.lock().unwrap()[0].clone();
    assert_eq!(shown["model"]["id"], model);
    on_progress(DownloadProgress {
        downloaded_bytes: 25,
        total_bytes: 100,
    });
    assert!(same(&status(&app).await["modelProgress"], &json!(0.25)));
    on_progress(DownloadProgress {
        downloaded_bytes: 25,
        total_bytes: 0,
    });
    assert!(same(&status(&app).await["model"]["progress"], &json!(0)));
    // It is on its way, so it is asked for once.
    assert_eq!(app.models.downloads.lock().unwrap().len(), 1);

    app.engine.marked();
    app.models.present.store(true, Ordering::Relaxed);
    end.send(Ok(())).unwrap();
    settle().await;
    assert_eq!(app.engine.marked(), ["project"]);
    let shown = status(&app).await;
    assert_eq!(
        (&shown["semantic"], shown.get("modelProgress")),
        (&json!("hybrid"), None)
    );
    assert!(app.reports.0.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn downloads_the_model_that_was_chosen_meanwhile() {
    let app = App::new(&["project"]);
    app.models.present.store(false, Ordering::Relaxed);
    let (first, _second) = (app.models.hold_download(), app.models.hold_download());
    status(&app).await;
    app.set("localModel", "bge-small");
    status(&app).await;
    status(&app).await;
    let downloads = app.models.downloads.lock().unwrap().clone();
    let models: Vec<&str> = downloads.iter().map(|(model, _)| *model).collect();
    assert_eq!(models, ["granite-r2", "bge-small"]);

    // As in the original, the end of the first counts for the second, which is then started again.
    first.send(Ok(())).unwrap();
    settle().await;
    status(&app).await;
    assert_eq!(app.models.downloads.lock().unwrap().len(), 3);
}

/// The download ends between the look for the model and the start of another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downloads_a_model_once_when_the_download_just_ended() {
    for fails in [false, true] {
        let app = App::new(&["project"]);
        app.models.present.store(false, Ordering::Relaxed);
        let end = app.models.hold_download();
        status(&app).await;
        let (models, engine, reports) = (
            Arc::clone(&app.models),
            Arc::clone(&app.engine),
            Arc::clone(&app.reports),
        );
        let ends = move || {
            models.present.store(!fails, Ordering::Relaxed);
            let result = if fails {
                Err(caught("no disk"))
            } else {
                Ok(())
            };
            assert!(end.send(result).is_ok());
            while engine.marked().is_empty() && reports.0.lock().unwrap().is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        // The first look is that of the status itself.
        *app.models.on_look.lock().unwrap() = Some((1, Box::new(ends)));
        status(&app).await;
        assert!(app.models.on_look.lock().unwrap().is_none());
        assert_eq!(
            app.models.downloads.lock().unwrap().len(),
            1,
            "fails: {fails}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn downloads_no_model_where_none_runs() {
    let app = App::new(&["project"]);
    app.models.present.store(false, Ordering::Relaxed);
    app.models.supported.store(false, Ordering::Relaxed);
    let shown = status(&app).await;
    assert_eq!(
        (&shown["semantic"], &shown["model"]["state"]),
        (&json!("disabled"), &json!("absent"))
    );
    assert!(shown.get("summaries").is_none() && shown.get("code").is_none());
    assert!(app.models.downloads.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn reports_a_download_that_failed_without_its_address() {
    let refused =
        "Download failed (404) for https://models.example.test/fix-acme-billing/model.onnx";
    let mut not_served = caught("Timed out downloading https://models.example.test/model.onnx");
    not_served.name = Some("ModelDownloadUnavailableError".to_owned());
    for (error, reports) in [(caught(refused), 1), (not_served, 0)] {
        let app = App::new(&["project"]);
        app.models.present.store(false, Ordering::Relaxed);
        let end = app.models.hold_download();
        end.send(Err(error)).unwrap();
        app.service.start_for_project(&project("project"));
        settle().await;
        let reported = app.reports.0.lock().unwrap().clone();
        assert_eq!(reported.len(), reports);
        for report in reported {
            assert_eq!(
                (&report["source"], &report["stage"], &report["error_name"]),
                (
                    &json!("retrieval_service"),
                    &json!("model_download"),
                    &json!("Error")
                )
            );
            assert!(!report.to_string().contains("acme"), "{report}");
        }
        // The next look does not try again, but an open does.
        let shown = status(&app).await;
        assert_eq!(
            (&shown["semantic"], &shown["model"]["state"]),
            (&json!("error"), &json!("error"))
        );
        assert_eq!(app.models.downloads.lock().unwrap().len(), 1);
        app.service.start_for_project(&project("project"));
        settle().await;
        assert_eq!(app.models.downloads.lock().unwrap().len(), 2);
    }
}
