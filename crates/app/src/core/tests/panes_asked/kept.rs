//! What a pane tells its page, which window may look into it, and what is kept of the places of the windows.

use kangentic_artifact_viewer::bridge::messages::browser::OnPaneCloseRequest;
use kangentic_artifact_viewer::bridge::messages::config::GetGlobal;
use kangentic_artifact_viewer::bridge::messages::local_artifacts::MarkLiveLinkGuest;

use super::*;

/// The next push that `pick` takes.
async fn next<T>(pushes: &mut Follower<AppPushes>, pick: impl Fn(&SentPush) -> Option<T>) -> T {
    let hears = async {
        loop {
            if let Update::Change { change, .. } = pushes.next().await.unwrap()
                && let Some(found) = pick(&change)
            {
                break found;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), hears)
        .await
        .unwrap()
}

/// `did-frame-navigate` of a `<webview>`. The drawing over a board follows the board's frame by it.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_pane_that_hears_frames_says_whether_it_was_the_page_or_a_frame_in_it() {
    let app = App::start().await;
    let mut pushes = app.window.follow::<AppPushes>().await.unwrap();
    let asked = OpenPane {
        hears_frames: true,
        ..of_task(1, PROJECT, "persist:kng-p1-task-1")
    };
    app.window.request(&asked).await.unwrap();
    let pane = app.browser.pane(0);
    // It loads once it hears.
    until("it loads its address", || {
        *pane.addresses.lock().unwrap() == [SITE]
    })
    .await;
    let of_frame = |push: &SentPush| match push.read::<OnPane>()?.event {
        PaneTells::DidFrameNavigate { is_main_frame } => Some(is_main_frame),
        _ => None,
    };
    let frames = [
        (json!({ "id": "f", "parentId": "m" }), Some(false)),
        (json!({ "id": "m" }), Some(true)),
    ];
    for (frame, expected) in frames {
        let told = json!({ "frame": frame }).to_string();
        for hears in pane.hears.lock().unwrap().iter() {
            hears.send("Page.frameNavigated".into(), None, told.clone());
        }
        assert_eq!(next(&mut pushes, of_frame).await, expected);
    }
    app.end().await;
}

/// `window.close()` in the page of a task's browser. The page of the app takes the pane out then.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_closes_itself_takes_the_browser_of_its_task_away() {
    let app = App::start().await;
    opens(&app.window, 1).await;
    let mut pushes = app.window.follow::<AppPushes>().await.unwrap();
    let page = app.browser.pane(0);
    page.client.event(PaneEvent::CloseRequested);
    let asked = next(&mut pushes, |push| push.read::<OnPaneCloseRequest>()).await;
    assert_eq!(asked.project_id, PROJECT);
    assert_eq!(asked.task_ids, [TASK]);
    app.end().await;
}

/// The sign-ins of a project can come without a pane after them. Its blank page would hold memory for as long as the app
/// runs.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_page_made_ahead_goes_when_nobody_asks_for_it_and_stays_where_one_is_expected() {
    let app = App::start().await;
    let expected = ExpectPane {
        partition: "persist:kng-p1-terminals".to_owned(),
        is_expected: true,
    };
    app.window.request(&expected).await.unwrap();
    until("one is made for the list", || app.browser.count() == 1).await;
    let ensure = EnsureJar {
        task_id: TASK.to_owned(),
        project_id: Some(PROJECT.to_owned()),
    };
    app.window.request(&ensure).await.unwrap();
    until("one is made for the task", || app.browser.count() == 2).await;
    assert_eq!(app.closed_panes(), [false, false]);
    // Its time is up after the one of the list.
    until("the one of the task goes", || app.closed_panes()[1]).await;
    assert_eq!(app.closed_panes(), [false, true]);
    app.end().await;
}

/// What the core says to a window that wants to look into a page. None when it may.
async fn refusal(window: &Window, guest: u32) -> Option<String> {
    let web_contents_id = Number::from(guest);
    let marks = MarkLiveLinkGuest { web_contents_id };
    let refused = window.request(&marks).await.err();
    refused.map(|error| format!("{error:?}"))
}

/// Otherwise the page of one window could have its way with what another one shows.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn only_the_window_that_shows_a_page_may_look_into_it() {
    let app = App::start().await;
    let first = opens(&app.window, 1).await;
    let (_, beside) = app.pop_out().await;
    let is_elsewhere = |refused: Option<String>| {
        let refused = refused.unwrap_or_default();
        refused.contains("That page is not in this window.")
    };
    assert_eq!(refusal(&app.window, first.guest).await, None);
    assert!(is_elsewhere(refusal(&beside, first.guest).await));

    takes_out(&app.window, 1, first).await;
    let there = opens(&beside, 1).await;
    assert_eq!(refusal(&beside, there.guest).await, None);
    assert!(is_elsewhere(refusal(&app.window, there.guest).await));
    app.end().await;
}

/// Tells that a window moved until the settings have its place at `pointer`.
async fn place_kept(app: &App, page: Option<u32>, pointer: &str) -> Value {
    let bounds = Place {
        x: 10.0,
        y: 20.0,
        width: 1000.0,
        height: 700.0,
    };
    let now = Standing {
        bounds,
        ..Standing::default()
    };
    let moves = async {
        loop {
            app.window
                .request(&WindowStands { page, now })
                .await
                .unwrap();
            let what = Happened::Moved;
            app.window
                .request(&WindowHappened { page, what })
                .await
                .unwrap();
            // A new move begins the wait of half a second again, so it comes only after a while. The moves right after a
            // window opened are not the person's.
            for _ in 0..100 {
                let settings = app.window.request(&GetGlobal {}).await.unwrap();
                let settings = serde_json::to_value(settings).unwrap();
                let kept = settings.pointer(pointer).filter(|place| !place.is_null());
                if let Some(place) = kept {
                    return place.clone();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), moves)
        .await
        .unwrap()
}

/// `saveWindowBounds()` and `savePopOutBounds(kind, window, configManager)`
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn a_window_that_was_moved_opens_there_the_next_time() {
    let app = App::start().await;
    let place = json!({ "x": 10, "y": 20, "width": 1000, "height": 700 });
    assert_eq!(place_kept(&app, None, "/windowBounds").await, place);

    let (page, _beside) = app.pop_out().await;
    let kept = place_kept(&app, Some(page), "/popOutBounds/browser").await;
    assert_eq!(kept["bounds"], place);
    assert_eq!(kept["maximized"], json!(false));
    app.end().await;
}
