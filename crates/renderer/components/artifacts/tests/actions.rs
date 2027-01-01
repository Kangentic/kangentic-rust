//! What the artifact screens do besides drawing. The cases are those of `artifacts-first-save.test.ts`,
//! `artifacts-focus.test.ts`, `artifact-publish-ui.test.ts`, `open-artifact-link.test.ts` and
//! `use-artifact-stills.test.ts` in `tests/unit/`, and what the originals do where those say nothing.

use crate::shared;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_shared_types::{LocalArtifact, Number, ViewerVersionRef};
use kangentic_ui_artifacts::artifacts::artifacts_first_save::{
    TypingField, handle_artifacts_changed, open_artifacts_for_agent,
};
use kangentic_ui_artifacts::artifacts::artifacts_focus::open_artifacts_view;
use kangentic_ui_artifacts::artifacts::design_guide_toast::{
    receive_design_guide_changed, show_design_guide_toast,
};
use kangentic_ui_artifacts::artifacts::publish_toasts::{
    PublishEndedToastOptions, publish_ended_toast, show_publish_button, toast_publish_ended,
};
use kangentic_ui_artifacts::artifacts::use_artifact_account_names::ArtifactAccountNames;
use kangentic_ui_artifacts::artifacts::view::agent::open_artifacts_agent_settings::open_artifacts_agent_settings;
use kangentic_ui_artifacts::artifacts::view::artifacts_view_model::ORIGINAL;
use kangentic_ui_artifacts::artifacts::view::links::open_artifact_link::{
    copy_artifact_link, open_artifact_link,
};
use kangentic_ui_artifacts::artifacts::view::links::open_in_default_browser::open_in_default_browser;
use kangentic_ui_artifacts::artifacts::view::overview::use_artifact_stills::{
    ArtifactStillRequest, StillQueue,
};
use kangentic_ui_artifacts::artifacts::view::use_artifact_picture_menu::{
    ArtifactPictureTarget, copy_artifact_picture,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::accounts::AccountsState;
use kangentic_ui_stores::local_artifacts::{TaskLocalArtifacts, local_artifacts_key};
use kangentic_ui_stores::toasts::{NewToast, ToastStay};
use kangentic_ui_stores_board::put;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared::{FakeApp, Queue, artifact, project};

/// A sample with the fields of `more` in place of its own. A `null` takes a field out.
fn with<T: DeserializeOwned>(mut sample: Value, more: Value) -> T {
    let fields = sample.as_object_mut().unwrap();
    for (name, value) in more.as_object().unwrap() {
        if value == "none" {
            fields.shift_remove(name);
        } else {
            fields.insert(name.clone(), value.clone());
        }
    }
    serde_json::from_value(sample).unwrap()
}

fn saved(more: Value) -> kangentic_shared_types::LocalArtifactsChangedEvent {
    let sample = json!({ "projectId": "p1", "taskId": "t1", "artifactId": "a1", "version": 1, "opens": true });
    with(sample, more)
}

fn closes(task_id: &str) -> kangentic_shared_types::LocalArtifactsChangedEvent {
    let more = json!({ "taskId": task_id, "artifactId": null, "version": null, "opens": "none", "closes": true });
    saved(more)
}

/// What a task's view shows.
fn view(fake: &FakeApp, task_id: &str) -> Value {
    let state = fake.app.sessions.get();
    json!([
        state.artifacts_open_tasks.contains(task_id),
        state.artifacts_selected.get(task_id),
        state.artifacts_link.get(task_id),
    ])
}

#[test]
fn a_first_save_opens_the_view_at_once_when_nobody_types_there() {
    let fake = Queue::default().app();
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    assert_eq!(view(&fake, "t1"), json!([true, "a1", null]));

    let fake = Queue::default().app();
    fake.typing.type_in("t-other", TypingField::Other);
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    assert_eq!(view(&fake, "t1"), json!([true, "a1", null]));
}

#[test]
fn a_first_save_waits_for_a_pause_in_typing_and_opens_once() {
    let fake = Queue::default().app();
    fake.typing.type_in("t1", TypingField::Other);
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    fake.typing.pass(2000.0);
    assert_eq!(view(&fake, "t1"), json!([false, null, null]));
    fake.typing.press_key();
    fake.typing.pass(2000.0);
    assert_eq!(view(&fake, "t1"), json!([false, null, null]));
    fake.typing.pass(2000.0);
    assert_eq!(view(&fake, "t1"), json!([true, "a1", null]));

    fake.app.sessions.close_artifacts("t1", "p1");
    fake.typing.pass(10_000.0);
    assert_eq!(view(&fake, "t1")[0], false, "it opens once");
    assert_eq!(fake.typing.key_listeners(), 0);
}

#[test]
fn a_newer_ask_takes_the_place_of_the_one_that_waits() {
    let fake = Queue::default().app();
    fake.typing.type_in("t1", TypingField::Other);
    open_artifacts_for_agent(&fake.app, &saved(json!({ "artifactId": "old" })));
    fake.typing.pass(1000.0);
    open_artifacts_for_agent(&fake.app, &saved(json!({ "artifactId": "new" })));
    assert_eq!(fake.typing.key_listeners(), 1);
    fake.typing.pass(10_000.0);
    assert_eq!(view(&fake, "t1"), json!([true, "new", null]));
}

#[test]
fn an_event_that_opens_nothing_does_nothing() {
    let fake = Queue::default().app();
    for more in [
        json!({ "opens": "none" }),
        json!({ "artifactId": null }),
        json!({ "opens": false }),
    ] {
        open_artifacts_for_agent(&fake.app, &saved(more));
    }
    fake.typing.pass(10_000.0);
    assert_eq!(view(&fake, "t1"), json!([false, null, null]));
    assert!(fake.app.sessions.get().artifacts_show_version.is_empty());

    // Its own window shows it.
    fake.window.popped_out.replace(vec!["t1".to_owned()]);
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    assert_eq!(view(&fake, "t1"), json!([false, null, null]));
}

#[test]
fn a_show_asks_for_its_version_and_moves_an_open_view() {
    let shows = || saved(json!({ "opens": "none", "shows": { "version": 2 } }));
    let fake = Queue::default().app();
    open_artifacts_for_agent(&fake.app, &shows());
    let state = fake.app.sessions.get();
    let asked = state.artifacts_show_version.get("t1").unwrap();
    assert_eq!(asked.artifact_id, "a1");
    assert_eq!(
        asked.version,
        Some(ViewerVersionRef::Number(Number::from(2)))
    );
    assert_eq!(view(&fake, "t1"), json!([true, "a1", null]));

    fake.app
        .sessions
        .set_artifacts_selected("t1", Some("other"));
    open_artifacts_for_agent(&fake.app, &shows());
    assert_eq!(view(&fake, "t1"), json!([true, "a1", null]));
}

#[test]
fn a_terminal_that_has_the_keyboard_keeps_it_in_the_views_bar() {
    let fake = Queue::default().app();
    let session = json!({
        "id": "s1", "taskId": "t1", "projectId": "p1", "pid": null, "status": "running", "shell": "",
        "cwd": "", "startedAt": "", "exitCode": null, "resuming": false, "agentSessionId": null,
        "accountId": null,
    });
    let session = serde_json::from_value::<kangentic_shared_types::Session>(session).unwrap();
    kangentic_ui_stores_board::sessions::SessionWindow::upsert_session(
        &*fake.window,
        &Shared::new(session),
    );
    let mut config = kangentic_shared_types::AppConfig::clone(&fake.app.configs.get().config);
    config.artifacts = None;
    fake.app
        .configs
        .set(|state| state.config = Shared::new(config));

    // No key was ever pressed there, so there is no pause to wait for.
    fake.typing.type_in("t1", TypingField::Terminal);
    fake.app.last_terminal.note_terminal_focus(Some("another"));
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    assert_eq!(fake.asked(), Vec::<Value>::new());

    fake.app.sessions.close_artifacts("t1", "p1");
    fake.asked();
    fake.app.last_terminal.note_terminal_focus(Some("s1"));
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    assert_eq!(fake.asked(), [json!(["claimArrivalFocus", ["s1"]])]);
}

#[test]
fn a_first_save_moves_only_a_view_on_its_overview_and_after_the_list() {
    let queue = Queue::default();
    let open = |fake: &FakeApp| fake.app.sessions.toggle_artifacts_open("t1");
    let fake = queue.app();
    open(&fake);
    fake.window.answer("localArtifacts.list", json!([]));
    fake.window.answer("localArtifacts.publishing", json!([]));
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    assert_eq!(view(&fake, "t1"), json!([true, null, null]));
    assert!(
        fake.asked()
            .contains(&json!(["localArtifacts.list", ["t1", "p1"]]))
    );
    queue.run();
    assert_eq!(view(&fake, "t1"), json!([true, "a1", null]));

    let fake = queue.app();
    open(&fake);
    fake.app
        .sessions
        .set_artifacts_selected("t1", Some("other"));
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    queue.run();
    assert_eq!(view(&fake, "t1"), json!([true, "other", null]));

    // The person opens a link while the list is read.
    let link = "https://example.test/pricing";
    let fake = queue.app();
    open(&fake);
    fake.window.answer("localArtifacts.list", json!([]));
    fake.window.answer("localArtifacts.publishing", json!([]));
    open_artifacts_for_agent(&fake.app, &saved(json!({})));
    fake.app
        .sessions
        .set(|state| state.set_artifacts_link("t1", Some(link)));
    queue.run();
    assert_eq!(view(&fake, "t1"), json!([true, null, link]));
}

#[test]
fn a_move_between_agent_columns_closes_the_view_for_good() {
    let fake = Queue::default().app();
    fake.typing.type_in("t1", TypingField::Other);
    handle_artifacts_changed(&fake.app, &saved(json!({})));
    handle_artifacts_changed(&fake.app, &closes("t1"));
    fake.typing.pass(10_000.0);
    assert_eq!(view(&fake, "t1"), json!([false, null, null]));
    assert_eq!(fake.typing.key_listeners(), 0);

    // Another task's close leaves this wait alone.
    handle_artifacts_changed(&fake.app, &saved(json!({})));
    handle_artifacts_changed(&fake.app, &closes("t2"));
    assert_eq!(view(&fake, "t1")[0], false);
    fake.typing.typing_in.take();
    fake.typing.pass(10_000.0);
    assert_eq!(view(&fake, "t1"), json!([true, "a1", null]));

    // An open view closes at once, and a close lists nothing again.
    fake.app.local_artifacts.set(|state| {
        put(
            &mut state.by_key,
            &local_artifacts_key("p1", "t1"),
            listed(None),
        )
    });
    fake.asked();
    handle_artifacts_changed(&fake.app, &closes("t1"));
    assert_eq!(view(&fake, "t1")[0], false);
    assert_eq!(fake.asked(), Vec::<Value>::new());
    handle_artifacts_changed(&fake.app, &saved(json!({ "opens": "none" })));
    assert_eq!(
        fake.asked().len(),
        2,
        "the list and what is being published"
    );
}

fn listed(artifacts: Option<Vec<LocalArtifact>>) -> Shared<TaskLocalArtifacts> {
    Shared::new(TaskLocalArtifacts {
        project_id: "p1".to_owned(),
        task_id: "t1".to_owned(),
        artifacts,
        failed: false,
    })
}

#[test]
fn a_cards_chip_opens_the_view_and_never_closes_it() {
    let fake = Queue::default().app();
    open_artifacts_view(&fake.app, "t1", Some("page-1"));
    assert_eq!(view(&fake, "t1"), json!([true, "page-1", null]));
    let state = fake.app.sessions.get();
    assert_eq!(state.detail_task_id.as_deref(), Some("t1"));
    assert_eq!(state.artifacts_view_request.as_ref().unwrap().task_id, "t1");

    open_artifacts_view(&fake.app, "t1", None);
    assert_eq!(view(&fake, "t1"), json!([true, "page-1", null]));
}

const PAGE: &str = "https://claude.ai/artifact/AbCdEf123456";

fn ended(more: Value) -> kangentic_shared_types::ArtifactPublishEndedEvent {
    let sample = json!({
        "projectId": "p1", "taskId": "t1", "artifactId": "a1", "version": 4,
        "artifactName": "Checkout canvas", "taskTitle": "Redesign the checkout", "buttonShown": false,
        "outcome": "published", "url": PAGE,
    });
    with(sample, more)
}

type Did = Rc<RefCell<Vec<String>>>;

fn toast(
    more: Value,
    button_on_screen: bool,
    project_name: Option<&str>,
) -> (Option<NewToast>, Did) {
    let did = Did::default();
    let (opens, retries) = (did.clone(), did.clone());
    let options = PublishEndedToastOptions {
        project_name: project_name.map(str::to_owned),
        open_page: move |url: &str| opens.borrow_mut().push(url.to_owned()),
        retry: move || retries.borrow_mut().push("retry".to_owned()),
    };
    (
        publish_ended_toast(&ended(more), button_on_screen, options),
        did,
    )
}

#[test]
fn a_page_that_landed_out_of_sight_has_a_toast_that_opens_it() {
    let (shown, did) = toast(json!({}), false, None);
    let shown = shown.unwrap();
    assert_eq!(shown.title, "Published Checkout canvas");
    assert_eq!(shown.title_tag.as_deref(), Some("v4"));
    assert_eq!(shown.message, "\"Redesign the checkout\"");
    assert_eq!(json!(shown.variant), "success");
    assert!(matches!(shown.stay, ToastStay::Timed { .. }));
    shown.on_open.unwrap().run();
    assert_eq!(*did.borrow(), [PAGE]);

    let (shown, _) = toast(json!({}), false, Some("Storefront"));
    assert_eq!(
        shown.unwrap().message,
        "\"Redesign the checkout\" in Storefront"
    );
    let without_task = |project_name| {
        let (shown, _) = toast(json!({ "taskTitle": null }), false, project_name);
        shown.unwrap().message
    };
    assert_eq!(without_task(None), "Its task was deleted.");
    assert_eq!(
        without_task(Some("Storefront")),
        "In Storefront. Its task was deleted."
    );
    assert!(toast(json!({}), true, None).0.is_none());
    assert!(toast(json!({ "url": "none" }), false, None).0.is_none());
}

#[test]
fn a_publish_that_failed_always_has_a_toast_with_the_reason_and_retry() {
    let failed = json!({ "outcome": "failed", "url": "none", "failure": "agent-exited" });
    let (shown, did) = toast(failed, true, Some("Storefront"));
    let shown = shown.unwrap();
    assert_eq!(shown.title, "Couldn't publish Checkout canvas");
    assert_eq!(shown.title_tag.as_deref(), Some("v4"));
    assert_eq!(
        shown.message,
        "\"Redesign the checkout\" in Storefront. The Designer stopped before it published."
    );
    assert_eq!(json!(shown.variant), "error");
    let ToastStay::Persistent {
        action: Some(action),
        ..
    } = shown.stay
    else {
        panic!("it stays, and has a button");
    };
    action.on_click.run();
    assert_eq!(*did.borrow(), ["retry"]);

    let reason_of = |failure: Value| {
        let failed =
            json!({ "outcome": "failed", "url": "none", "taskTitle": null, "failure": failure });
        toast(failed, false, None).0.unwrap().message
    };
    assert_eq!(
        ["no-link", "agent-exited", "timed-out", "not-saved", "none"]
            .map(|failure| reason_of(json!(failure))),
        [
            "The Designer finished without a link.",
            "The Designer stopped before it published.",
            "No link came back within 10 minutes.",
            "The page was published, but its link could not be saved.",
            "The Designer finished without a link.",
        ]
    );
}

#[test]
fn a_page_of_the_open_project_names_no_project_and_opens_outside() {
    let queue = Queue::default();
    let fake = queue.app();
    let open = project("p1", "Storefront", "/p1");
    fake.app.projects.set(|state| {
        state.current_project = Some(open.clone());
        state.projects = vec![open].into();
    });
    toast_publish_ended(&fake.app, &ended(json!({})));
    let toasts = fake.app.toasts.get();
    assert_eq!(toasts.toasts[0].message, "\"Redesign the checkout\"");
    toasts.toasts[0].on_open.as_ref().unwrap().run();
    queue.run();
    assert_eq!(fake.asked(), [json!(["shell.openExternal", [PAGE]])]);
}

#[test]
fn a_publish_that_cannot_be_asked_again_says_why() {
    let queue = Queue::default();
    let fake = queue.app();
    let projects = [
        project("p1", "Storefront", "/p1"),
        project("p2", "Docs", "/p2"),
    ];
    fake.app.projects.set(|state| {
        state.current_project = Some(projects[1].clone());
        state.projects = projects.to_vec().into();
    });
    toast_publish_ended(
        &fake.app,
        &ended(json!({ "outcome": "failed", "url": "none" })),
    );
    let toasts = fake.app.toasts.get();
    assert_eq!(
        toasts.toasts[0].message,
        "\"Redesign the checkout\" in Storefront. The Designer finished without a link."
    );
    fake.window
        .fail("localArtifacts.publish", "no Design agent is chosen");
    toasts.toasts[0].action.as_ref().unwrap().on_click.run();
    queue.run();
    assert_eq!(
        fake.asked(),
        [json!(["localArtifacts.publish", ["t1", "a1", 4, "p1"]])]
    );
    assert_eq!(
        fake.shown_toasts()[1],
        json!([
            "error",
            "Couldn't publish Checkout canvas",
            null,
            "No Design agent is chosen."
        ])
    );
}

#[test]
fn the_core_hears_of_the_first_button_of_a_version_and_of_the_last_one_gone() {
    let queue = Queue::default();
    let fake = queue.app();
    fake.window
        .answer("localArtifacts.showPublishButtons", Value::Null);
    let show = || {
        show_publish_button(
            &fake.app,
            "project-1",
            "task-1",
            "artifact-1",
            Number::from(4),
        )
    };
    let reported = || {
        queue.run();
        fake.asked()
    };
    let first = show();
    assert_eq!(
        reported(),
        [json!([
            "localArtifacts.showPublishButtons",
            [["project-1:task-1:artifact-1:4"]]
        ])]
    );
    let second = show();
    assert_eq!(reported(), Vec::<Value>::new());
    drop(first);
    assert_eq!(reported(), Vec::<Value>::new());
    drop(second);
    assert_eq!(
        reported(),
        [json!(["localArtifacts.showPublishButtons", [[]]])]
    );

    // One report for all that changes in a moment.
    drop(show());
    let _again = show();
    assert_eq!(reported().len(), 1);
}

const NO_ADDRESS: [&str; 2] = ["Couldn't bring it in", "That is not a web address."];

#[test]
fn a_link_that_cannot_be_copied_is_said_in_a_toast_once_its_view_is_gone() {
    let queue = Queue::default();
    let link = "https://example.test/pricing";
    let toast = json!(["error", NO_ADDRESS[0], null, NO_ADDRESS[1]]);
    let fake = queue.app();
    fake.window
        .fail("localArtifacts.snapshotOriginal", NO_ADDRESS[1]);
    fake.app
        .sessions
        .set(|state| state.set_artifacts_link("t1", Some(link)));
    drop(copy_artifact_link(&fake.app, "p1", "t1", link, true));
    queue.run();
    assert_eq!(fake.shown_toasts(), std::slice::from_ref(&toast));

    // The view is up, and says it itself.
    let show_view = |fake: &FakeApp| {
        let task = listed(Some(Vec::new()));
        let key = local_artifacts_key("p1", "t1");
        fake.app
            .local_artifacts
            .set(|state| put(&mut state.by_key, &key, task));
    };
    let fake = queue.app();
    fake.window
        .fail("localArtifacts.snapshotOriginal", NO_ADDRESS[1]);
    show_view(&fake);
    open_artifact_link(&fake.app, "p1", "t1", link);
    assert_eq!(view(&fake, "t1")[2], link);
    queue.run();
    assert_eq!(fake.shown_toasts(), Vec::<Value>::new());

    // Text that is no address opens no view.
    open_artifact_link(&fake.app, "p1", "t2", "not a link");
    show_view(&fake);
    assert_eq!(view(&fake, "t2")[2], Value::Null);
    queue.run();
    assert_eq!(fake.shown_toasts(), [toast]);
}

#[test]
fn eight_pictures_are_drawn_at_once() {
    let queue = Queue::default();
    let fake = queue.app();
    // Each picture is drawn when its number is reached.
    let (asked, drawn) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let finishes = drawn.clone();
    let wait: shared::Wait = Rc::new(move || {
        asked.set(asked.get() + 1);
        let (number, drawn) = (asked.get(), finishes.clone());
        Box::pin(std::future::poll_fn(move |_| {
            if drawn.get() >= number {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        }))
    });
    fake.window
        .waits
        .borrow_mut()
        .insert("localArtifacts.still".to_owned(), wait);
    fake.window
        .answer("localArtifacts.still", json!("data:image/png;base64,"));
    let requests = |names: std::ops::Range<u32>, name: &str| -> Vec<ArtifactStillRequest> {
        let artifact = |number| artifact(&format!("{name}{number}"), &json!({}));
        let request = |number| ArtifactStillRequest {
            artifact: artifact(number),
            version: None,
        };
        names.map(request).collect()
    };
    let started = || -> Vec<String> {
        queue.run();
        let asked = fake.asked().into_iter();
        asked
            .map(|ask| ask[1][1].as_str().unwrap().to_owned())
            .collect()
    };
    let stills = StillQueue::default();
    stills.ask(&fake.app, "p1", &requests(0..10, "old"));
    let first: Vec<String> = (0..8).map(|number| format!("old{number}")).collect();
    assert_eq!(started(), first);

    // The new ones take the place of the two that wait.
    stills.ask(&fake.app, "p1", &requests(0..2, "new"));
    assert_eq!(started(), Vec::<String>::new());
    drawn.set(1);
    assert_eq!(started(), ["new0"]);
    drawn.set(2);
    assert_eq!(started(), ["new1"]);

    // One that is being drawn is not drawn a second time.
    stills.ask(&fake.app, "p1", &requests(7..8, "old"));
    drawn.set(3);
    assert_eq!(started(), Vec::<String>::new());

    // And one that waits when nobody wants it any more is not drawn at all.
    stills.ask(&fake.app, "p1", &requests(0..9, "late"));
    assert_eq!(started().len(), 1);
    stills.clear();
    drawn.set(100);
    assert_eq!(started(), Vec::<String>::new());

    // One that waited is asked of its own project, by whichever of the eight is free.
    drawn.set(0);
    stills.ask(&fake.app, "p1", &requests(20..28, "one"));
    assert_eq!(started().len(), 8);
    stills.ask(&fake.app, "p2", &requests(0..1, "other"));
    assert_eq!(started(), Vec::<String>::new());
    drawn.set(1000);
    queue.run();
    let asked = fake.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0][1][2], "p2");
}

#[test]
fn a_version_opens_in_the_default_browser_at_its_own_address() {
    let queue = Queue::default();
    let fake = queue.app();
    fake.window.answer(
        "localArtifacts.urls",
        json!({ "viewerUrl": "http://127.0.0.1:4100/view/?a=to%2Fken&v=9" }),
    );
    fake.window.answer("shell.openExternal", Value::Null);
    let saved_at = "2026-12-01T10:20:30.456Z";
    let version = json!({ "number": 2, "savedAt": saved_at, "files": 1, "bytes": 10, "prompt": [], "title": null });
    let page = artifact("a1", &json!({ "versions": [version], "nextVersion": 3 }));
    let opened = |version| {
        fake.asked();
        let title = "Couldn't open it".to_owned();
        drop(open_in_default_browser(
            &fake.app, "p1", "t1", &page, title, version,
        ));
        queue.run();
        fake.asked()
    };
    let revision =
        kangentic_shared_content::artifacts::local_artifacts::version_revision(saved_at).unwrap();
    assert_eq!(
        opened(None),
        [
            json!(["localArtifacts.urls", ["t1", "a1", "p1"]]),
            json!([
                "shell.openExternal",
                [format!(
                    "http://127.0.0.1:4100/view/?a=to%2Fken&v=2&r={revision}"
                )]
            ]),
        ]
    );
    assert_eq!(
        opened(Some(ORIGINAL))[1],
        json!([
            "shell.openExternal",
            ["http://127.0.0.1:4100/view/?a=to%2Fken&v=original"]
        ])
    );
    let file = json!({ "kind": "pdf", "file": "my notes.pdf", "bytes": 10, "savedAt": saved_at });
    let page = artifact("a1", &json!({ "versions": [], "original": file }));
    fake.asked();
    drop(open_in_default_browser(
        &fake.app,
        "p1",
        "t1",
        &page,
        String::new(),
        None,
    ));
    queue.run();
    assert_eq!(
        fake.asked()[1],
        json!([
            "shell.openExternal",
            ["http://127.0.0.1:4100/view/?a=to%2Fken&v=original&pdf=my+notes.pdf"]
        ])
    );
    fake.window
        .answer("localArtifacts.urls", json!({ "viewerUrl": "no address" }));
    opened(None);
    assert_eq!(
        fake.shown_toasts(),
        [json!([
            "error",
            "Couldn't open it",
            null,
            "Failed to construct 'URL': Invalid URL."
        ])]
    );
}

#[test]
fn a_toast_says_how_the_copy_of_a_picture_ended() {
    let queue = Queue::default();
    let fake = queue.app();
    let copy = |crop| {
        let target = ArtifactPictureTarget {
            artifact_id: "a1".to_owned(),
            version: ViewerVersionRef::Number(Number::from(2)),
            board: Number::from(0),
            crop,
            label: "Checkout v2".to_owned(),
        };
        drop(copy_artifact_picture(&fake.app, "p1", "t1", target));
        queue.run();
    };
    fake.window
        .answer("localArtifacts.copyPicture", json!(true));
    copy(None);
    fake.window
        .answer("localArtifacts.copyPicture", json!(false));
    copy(serde_json::from_value(json!({ "x": 1, "y": 2, "width": 3, "height": 4 })).unwrap());
    fake.window
        .fail("localArtifacts.copyPicture", "the clipboard is busy");
    copy(None);
    let crop = json!({ "x": 1, "y": 2, "width": 3, "height": 4 });
    let asked = fake.asked();
    assert_eq!(
        asked[0],
        json!(["localArtifacts.copyPicture", ["t1", "a1", "p1", 2, 0]])
    );
    assert_eq!(
        asked[1],
        json!(["localArtifacts.copyPicture", ["t1", "a1", "p1", 2, 0, crop]])
    );
    let failed = "Couldn't copy image";
    assert_eq!(
        fake.shown_toasts(),
        [
            json!(["info", "Image copied", null, "Checkout v2"]),
            json!(["warning", failed, null, "The page did not finish drawing."]),
            json!(["warning", failed, null, "The clipboard is busy."]),
        ]
    );
}

#[test]
fn only_the_main_window_opens_the_settings_itself() {
    let fake = Queue::default().app();
    let is_open = || {
        let state = fake.app.configs.get();
        (state.settings_open, state.last_settings_tab.clone())
    };
    fake.pop_out.0.set(true);
    open_artifacts_agent_settings(&fake.app);
    assert_eq!(fake.asked(), [json!(["localArtifacts.openSettings", []])]);
    assert!(!is_open().0);
    fake.pop_out.0.set(false);
    open_artifacts_agent_settings(&fake.app);
    assert_eq!(is_open(), (true, Some("artifacts".to_owned())));
}

#[test]
fn a_changed_design_guide_is_read_again_and_said() {
    let queue = Queue::default();
    let fake = queue.app();
    fake.window.fail("config.get", "no file");
    fake.window.fail("config.getGlobal", "no file");
    let event = json!({ "summary": "Buttons are 32 px high." });
    receive_design_guide_changed(&fake.app, serde_json::from_value(event).unwrap());
    queue.run();
    assert!(
        fake.asked()
            .contains(&json!(["report", ["settings", "load"]]))
    );
    assert_eq!(
        fake.shown_toasts(),
        [json!([
            "info",
            "Design guide updated",
            null,
            "Buttons are 32 px high."
        ])]
    );
    let toasts = fake.app.toasts.get();
    toasts.toasts[0].on_open.as_ref().unwrap().run();
    assert!(fake.app.configs.get().settings_open);
}

/// A task in a window of its own. It has no settings, and it reads what they say by itself.
#[test]
fn a_changed_design_guide_is_said_in_a_window_of_its_own() {
    let queue = Queue::default();
    let fake = queue.app();
    fake.pop_out.0.set(true);
    let event = json!({ "summary": "Boards run top to bottom", "taskId": "t1" });
    show_design_guide_toast(&fake.app, serde_json::from_value(event).unwrap());
    assert_eq!(fake.asked(), Vec::<serde_json::Value>::new());
    let toasts = fake.app.toasts.get();
    assert_eq!(toasts.toasts[0].message, "Boards run top to bottom");
    toasts.toasts[0].on_open.as_ref().unwrap().run();
    queue.run();
    assert_eq!(fake.asked(), [json!(["localArtifacts.openSettings", []])]);
    assert!(!fake.app.configs.get().settings_open);
}

#[test]
fn accounts_are_named_only_for_links_of_two_of_them() {
    let link = |id: &str| {
        let row = json!({
            "url": format!("https://claude.ai/artifact/{id}"), "name": null, "source": "publish",
            "added_at": "2026-12-01T00:00:00.000Z", "account_id": id,
        });
        serde_json::from_value(row).unwrap()
    };
    let accounts = AccountsState {
        removed_names: Shared::new(
            [("one".to_owned(), "Work".to_owned())]
                .into_iter()
                .collect(),
        ),
        ..AccountsState::default()
    };
    assert_eq!(
        ArtifactAccountNames::of(&[link("one"), link("one")], &accounts),
        None
    );
    let names = ArtifactAccountNames::of(&[link("one"), link("two")], &accounts).unwrap();
    assert_eq!(names.get("one").as_deref(), Some("Work"));
    assert_eq!(names.get("two"), None);
}
