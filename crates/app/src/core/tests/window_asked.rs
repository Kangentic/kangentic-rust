//! What the core has the window's program do for a page: open a file, open the browser for a sign-in, ask for a folder,
//! show a notice.
//! The window here is a connection that writes each question down and answers it, so nothing of this computer is opened.

use kangentic_artifact_viewer::bridge::messages::{
    backlog, backlog_attachments, backlog_bitbucket, backlog_gitlab, backlog_jira, backlog_linear,
    backlog_trello, dialog, notifications, shell,
};

use super::*;
use crate::core::log::Records;
use crate::window_messages::{Standing, WindowAnswer, WindowAsks, WindowCall, WindowStands};

struct Shown {
    window: Window,
    asks: tokio::sync::mpsc::UnboundedReceiver<WindowCall>,
    /// A folder of the test projects. The core refuses any other.
    chosen: String,
    _folder: TempDir,
}

/// A core that is served, with the program of a window that answers.
async fn shown() -> Shown {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    tokio::spawn(async move { serve(claim, &desk, "this build".to_owned()).await });

    let chosen = folder.path().join("test-projects").join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    let chosen = chosen.to_string_lossy().into_owned();
    let picked = chosen.clone();
    let program = Window::connect(&guard, Role::Core).await.unwrap();
    let mut follower = program.follow::<WindowAsks>().await.unwrap();
    let stands = WindowStands {
        page: None,
        // A click on a notice waits for the focus.
        now: Standing {
            focused: true,
            ..Standing::default()
        },
    };
    program.request(&stands).await.unwrap();
    let (tell, asks) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok(update) = follower.next().await {
            let waiting = match update {
                Update::Whole { state, .. } => state.waiting,
                Update::Change { change, .. } => vec![change],
            };
            for asked in waiting {
                let answer = match &asked.call {
                    WindowCall::PickPath(_) => json!([picked]),
                    WindowCall::OpenPath(_) => json!(""),
                    WindowCall::ShowNotice(_) => json!({ "end": "clicked" }),
                    _ => Value::Null,
                };
                // The test can be over before the core has asked for all it wants.
                let _ = tell.send(asked.call);
                let answer = WindowAnswer {
                    id: asked.id,
                    answer: Ok(answer),
                };
                let _ = program.request(&answer).await;
            }
        }
    });
    Shown {
        window: Window::connect(&guard, Role::Core).await.unwrap(),
        asks,
        chosen,
        _folder: folder,
    }
}

impl Shown {
    async fn send<R: Request>(&self, fields: Value) -> R::Answer {
        self.window.request(&message::<R>(fields)).await.unwrap()
    }

    /// The next question of a kind.
    async fn asked<T>(&mut self, of_kind: impl Fn(WindowCall) -> Option<T>) -> T {
        let looking = async {
            loop {
                if let Some(found) = of_kind(self.asks.recv().await.unwrap()) {
                    break found;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), looking)
            .await
            .unwrap()
    }

    async fn opened_path(&mut self) -> String {
        self.asked(|call| match call {
            WindowCall::OpenPath(path) => Some(path),
            _ => None,
        })
        .await
    }

    async fn opened_link(&mut self) -> String {
        self.asked(|call| match call {
            WindowCall::OpenLink(url) => Some(url),
            _ => None,
        })
        .await
    }

    /// Starts a sign-in, sees where the browser goes, and calls it off. The answer to that.
    async fn signs_in<SignIn: Request, Cancel: Request>(
        &mut self,
        fields: Value,
        page: &str,
    ) -> Value {
        let fields = serde_json::value::to_raw_value(&fields).unwrap();
        let waiting = self.window.ask_by_name(SignIn::NAME, fields).await.unwrap();
        let url = self.opened_link().await;
        assert!(url.starts_with(page), "{url}");
        self.send::<Cancel>(json!({})).await;
        let ended = tokio::time::timeout(Duration::from_secs(10), waiting)
            .await
            .unwrap();
        serde_json::from_str(ended.unwrap().get()).unwrap()
    }
}

// runs-here: the core is a task of this test, and the window only writes down what it is asked
#[tokio::test(flavor = "multi_thread")]
async fn a_file_a_link_and_a_folder_go_through_the_windows_program() {
    let mut shown = shown().await;
    let columns = shown
        .send::<swimlanes::List>(json!({ "projectId": null }))
        .await;
    let input = json!({ "title": "one", "description": "", "swimlane_id": columns[0].id });
    let task = shown
        .send::<task_messages::Create>(json!({ "input": input, "projectId": null }))
        .await;
    let file = json!({ "task_id": task.id, "filename": "a.txt", "data": "YWJj", "media_type": "text/plain" });
    let added = shown
        .send::<attachments::Add>(json!({ "input": file }))
        .await;
    let refused = shown
        .send::<attachments::Open>(json!({ "id": added.id }))
        .await;
    assert_eq!(refused, "", "an empty answer means that it opened");
    let opened = shown.opened_path().await;
    assert_eq!(std::fs::read_to_string(&opened).unwrap(), "abc", "{opened}");

    let pending = json!([{ "filename": "b.txt", "data": "ZGVm", "media_type": "text/plain" }]);
    let input = json!({ "title": "two", "pendingAttachments": pending });
    let item = shown
        .send::<backlog::Create>(json!({ "input": input }))
        .await;
    let of_item = shown
        .send::<backlog_attachments::List>(json!({ "backlogTaskId": item.id }))
        .await;
    let refused = shown
        .send::<backlog_attachments::Open>(json!({ "id": of_item[0].id }))
        .await;
    assert_eq!(refused, "");
    let opened = shown.opened_path().await;
    assert_eq!(std::fs::read_to_string(&opened).unwrap(), "def", "{opened}");

    let link = "https://example.com/a?b=c";
    shown
        .send::<shell::OpenExternal>(json!({ "url": link }))
        .await;
    assert_eq!(shown.opened_link().await, link);

    let options = json!({ "title": "Pick one", "defaultPath": shown.chosen });
    let chosen = shown
        .send::<dialog::SelectFolder>(json!({ "options": options }))
        .await;
    assert_eq!(chosen.as_ref(), Some(&shown.chosen));
    let picked = shown
        .asked(|call| match call {
            WindowCall::PickPath(pick) => Some(pick),
            _ => None,
        })
        .await;
    assert!(picked.folder);
    assert_eq!(picked.title.as_deref(), Some("Pick one"));
}

// runs-here: the window only writes the notice down
#[tokio::test(flavor = "multi_thread")]
async fn a_notice_is_shown_by_the_window_and_a_click_on_it_is_told_to_the_pages() {
    let mut shown = shown().await;
    let mut follower = shown.window.follow::<AppPushes>().await.unwrap();
    let input = json!({ "title": "Fix the door", "body": "It waits for you", "projectId": "p", "taskId": "t" });
    shown
        .send::<notifications::Show>(json!({ "input": input }))
        .await;
    let notice = shown
        .asked(|call| match call {
            WindowCall::ShowNotice(notice) => Some(notice),
            _ => None,
        })
        .await;
    assert_eq!(
        (notice.title.as_str(), notice.body.as_str()),
        ("Fix the door", "It waits for you")
    );
    let clicked = async {
        loop {
            if let Update::Change { change, .. } = follower.next().await.unwrap()
                && let Some(clicked) = SentPush::read::<notifications::OnClicked>(&change)
            {
                break clicked;
            }
        }
    };
    let clicked = tokio::time::timeout(Duration::from_secs(10), clicked)
        .await
        .unwrap();
    assert_eq!(
        (clicked.project_id.as_str(), clicked.task_id.as_str()),
        ("p", "t")
    );
}

// runs-here: each sign-in listens on 127.0.0.1 alone, and no browser opens
#[tokio::test(flavor = "multi_thread")]
async fn each_sign_in_opens_the_page_of_its_service_in_the_browser() {
    let mut shown = shown().await;
    let approval = json!({ "input": { "kind": "kangentic-key" } });
    shown.send::<backlog_trello::OpenApproval>(approval).await;
    let trello = "https://trello.com/1/authorize?";
    let url = shown.opened_link().await;
    assert!(url.starts_with(trello), "{url}");

    let none = || json!({});
    let cancelled = json!({ "ok": false, "cancelled": true });
    let cancelled_code = json!({ "ok": false, "code": "cancelled" });
    let ended = shown
        .signs_in::<backlog_trello::SignIn, backlog_trello::CancelSignIn>(none(), trello)
        .await;
    assert_eq!(ended, cancelled);
    let ended = shown
        .signs_in::<backlog_linear::SignIn, backlog_linear::CancelSignIn>(
            none(),
            "https://linear.app/oauth/authorize?",
        )
        .await;
    assert_eq!(ended, cancelled);
    let site = json!({ "input": { "site": "example.atlassian.net" } });
    let ended = shown
        .signs_in::<backlog_jira::SignIn, backlog_jira::CancelSignIn>(
            site,
            "https://auth.atlassian.com/authorize?",
        )
        .await;
    assert_eq!(ended, cancelled);
    let site = json!({ "site": "gitlab.com" });
    let ended = shown
        .signs_in::<backlog_gitlab::SignIn, backlog_gitlab::CancelSignIn>(
            site,
            "https://gitlab.com/oauth/authorize?",
        )
        .await;
    assert_eq!(ended, cancelled_code);
    let ended = shown
        .signs_in::<backlog_bitbucket::SignIn, backlog_bitbucket::CancelSignIn>(
            none(),
            "https://bitbucket.org/site/oauth2/authorize?",
        )
        .await;
    assert_eq!(ended, cancelled_code);
}

// runs-here: the core is a task of this test, and the window only says how it stands
#[tokio::test(flavor = "multi_thread")]
async fn a_report_knows_since_when_the_app_is_in_the_background() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Core).unwrap();
    let records = Records::new(&guard, Handle::current());
    let desk = DeskThread::start_with(&guard, Handle::current(), &records).unwrap();
    tokio::spawn(async move { serve(claim, &desk, "this build".to_owned()).await });
    let program = Window::connect(&guard, Role::Core).await.unwrap();
    let focus = &records.reports.run_state.focus;
    for focused in [true, false] {
        assert_eq!(focus.last_blur_at(), None);
        let now = Standing {
            focused,
            ..Standing::default()
        };
        let stands = WindowStands { page: None, now };
        program.request(&stands).await.unwrap();
    }
    let blurred = async {
        while focus.last_blur_at().is_none() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), blurred)
        .await
        .unwrap();
}
