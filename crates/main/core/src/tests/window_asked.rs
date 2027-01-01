//! What the core has the window's program do for a page: open a file, open the browser for a sign-in, ask for a folder,
//! show a notice, say what it can draw, start the app again.
//! The window here is a connection that writes each question down and answers it, so nothing of this computer is opened.

use std::io::Cursor;
use std::rc::Rc;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{DynamicImage, ImageFormat};
use jiff::Timestamp;
use kangentic_ipc_handlers::register_all::ipc_context::AppWindow as _;
use kangentic_ipc_handlers::tasks::task_detail_ownership::DetailPages as _;
use kangentic_ipc_session_handlers::system::notifications::{
    DesktopNotice, DesktopNotices as _, NoticeEvent,
};
use kangentic_ipc_session_handlers::system::settings::GlobalShortcuts as _;
use kangentic_ipc_task_handlers::pop_out::Desk as _;
use kangentic_ipc_task_lifecycle::files::clipboard_image::{
    Clipboard as _, read_clipboard_image, write_clipboard_image,
};
use kangentic_pop_out::{OpenOptions, WindowSystem as _};
use kangentic_program::displays::rect;
use kangentic_shared_domain::i18n::{
    LanguageSuggestionInput, SHIPPED_LOCALES, app_locale, compute_language_suggestion,
};
use kangentic_shared_types::{PopOutDescriptor, ipc};
use kangentic_startup::relaunch::RelaunchContext;
use kangentic_startup::system_languages::system_languages;
use kangentic_startup::windows::{MessageBox, MessageKind};
use kangentic_updates::install::After;
use kangentic_window_api::messages::{
    backlog, backlog_attachments, backlog_bitbucket, backlog_gitlab, backlog_jira, backlog_linear,
    backlog_trello, clipboard, crash_notice, dialog, gpu_health, keybindings, language,
    notifications, pop_out, shell, window as page_window,
};

use super::program_asked::served;
use super::shared_asked::page_of;
use super::*;
use crate::diagnostics::DetailWindows;
use crate::messages::MAIN_PAGE;
use crate::startup::app_program::{GPU_HEALTH_FILE, app_here, end_here_for_the_update};
use crate::testing::hears;
use crate::window::desktop_side::badge_display;
use crate::window::pop_outs::{self, WindowsOfProgram};
use kangentic_window::desktop::{Desktop as DesktopOfCore, PageNumbers};
use kangentic_window_link::{
    BrowserProcess, ClaimPage, DisplayPlace, Happened, Overlay, Place, ProcessGone, ShownMessage,
    Standing, WindowAct, WindowAnswer, WindowAsks, WindowCall, WindowHappened, WindowStands,
};

/// The next question of a form, and what the test takes from it.
macro_rules! asked {
    ($shown:expr, $form:pat => $part:expr) => {
        $shown
            .asked(|call| match call {
                $form => Some($part),
                _ => None,
            })
            .await
    };
}

const fn place(x: f64, y: f64, width: f64, height: f64) -> Place {
    Place {
        x,
        y,
        width,
        height,
    }
}

struct Shown {
    window: Window,
    /// The connection of the window's program, which says how its windows stand.
    program: Arc<Window>,
    desk: DeskThread,
    core: tokio::task::JoinHandle<()>,
    asks: tokio::sync::mpsc::UnboundedReceiver<WindowCall>,
    /// A folder of the test projects. The core refuses any other.
    chosen: String,
    _folder: TempDir,
}

/// A core that is served, with the program of a window that answers.
async fn shown() -> Shown {
    shown_with(|_| None).await
}

/// The window answers first what `answers` has for a question.
async fn shown_with(answers: impl Fn(&WindowCall) -> Option<Value> + Send + 'static) -> Shown {
    let (folder, guard) = data_of_a_test();
    shown_in(folder, guard, answers).await
}

async fn shown_in(
    folder: TempDir,
    guard: RunGuard,
    answers: impl Fn(&WindowCall) -> Option<Value> + Send + 'static,
) -> Shown {
    let claim = claim(&guard, Role::Core).unwrap();
    let desk = DeskThread::start(&guard, Handle::current()).unwrap();
    let served = desk.clone();
    let core = tokio::spawn(async move {
        let build = "this build".to_owned();
        serve(claim, &served, build).await.unwrap();
    });

    let chosen = folder.path().join("test-projects").join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    let chosen = chosen.to_string_lossy().into_owned();
    let picked = chosen.clone();
    let program = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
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
    let answering = Arc::clone(&program);
    tokio::spawn(async move {
        while let Ok(update) = follower.next().await {
            let waiting = match update {
                Update::Whole { state, .. } => state.waiting,
                Update::Change { change, .. } => vec![change],
            };
            for asked in waiting {
                let answer = answers(&asked.call);
                let answer = answer.unwrap_or_else(|| match &asked.call {
                    WindowCall::PickPath(_) => json!([picked]),
                    WindowCall::OpenPath(_) => json!(""),
                    WindowCall::ShowNotice(_) => json!({ "end": "clicked" }),
                    _ => Value::Null,
                });
                // The test can be over before the core has asked for all it wants.
                let _ = tell.send(asked.call);
                let answer = WindowAnswer {
                    id: asked.id,
                    answer: Ok(answer),
                };
                let _ = answering.request(&answer).await;
            }
        }
    });
    Shown {
        window: Window::connect(&guard, Role::Core).await.unwrap(),
        program,
        desk,
        core,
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
        soon(looking).await
    }

    /// Returns once the program has started, which it does after the board.
    async fn starts(&self) {
        self.window.request(&BoardCanBeUsed {}).await.unwrap();
        self.send::<crash_notice::Take>(json!({})).await;
    }

    /// What the main window is to do next.
    async fn told_to(&mut self) -> WindowAct {
        asked!(self, WindowCall::OnWindow { page: None, act } => act)
    }

    async fn opened_path(&mut self) -> String {
        asked!(self, WindowCall::OpenPath(path) => path)
    }

    async fn opened_link(&mut self) -> String {
        asked!(self, WindowCall::OpenLink(url) => url)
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
        let ended = soon(waiting).await;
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
    let picked = asked!(shown, WindowCall::PickPath(pick) => pick);
    assert!(picked.folder);
    assert_eq!(picked.title.as_deref(), Some("Pick one"));
}

// runs-here: the window only writes the notice down
#[tokio::test(flavor = "multi_thread")]
async fn a_notice_is_shown_by_the_window_and_a_click_on_it_is_told_to_the_pages() {
    let mut shown = shown().await;
    let mut follower = shown.window.follow::<AppPushes>().await.unwrap();
    follower.next().await.unwrap();
    let input = json!({ "title": "Fix the door", "body": "It waits for you", "projectId": "p", "taskId": "t" });
    shown
        .send::<notifications::Show>(json!({ "input": input }))
        .await;
    let notice = asked!(shown, WindowCall::ShowNotice(notice) => notice);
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
    let clicked = soon(clicked).await;
    assert_eq!(
        (clicked.project_id.as_str(), clicked.task_id.as_str()),
        ("p", "t")
    );
}

/// A held key that is let go over another program is never seen, so the page ends its dictation at this word.
// runs-here: the test only says what happened to a window
#[tokio::test(flavor = "multi_thread")]
async fn only_the_main_window_that_loses_the_keyboard_is_told_so() {
    let shown = shown().await;
    let mut follower = shown.window.follow::<AppPushes>().await.unwrap();
    // The core has taken the follower once the state is there. A push from before that is not sent again.
    follower.next().await.unwrap();
    for (page, what) in [
        (Some(2), Happened::Blurred),
        (None, Happened::Moved),
        (None, Happened::Blurred),
    ] {
        let happened = WindowHappened { page, what };
        shown.program.request(&happened).await.unwrap();
    }
    let last = |desk: &Desk| {
        desk.pushes.write_failed("the last push");
        Ok(())
    };
    let heard = async {
        let mut blurs = Vec::new();
        loop {
            if let Update::Change { change, .. } = follower.next().await.unwrap() {
                if change.channel == ipc::TRANSCRIBE_WINDOW_BLUR {
                    blurs.push(change.to);
                    // What the window says and what the desk is asked come on two ways, so the last push is asked for
                    // only once the last word of the window is through.
                    if change.to == Some(MAIN_PAGE) {
                        shown.desk.ask(last).await.unwrap();
                    }
                } else if SentPush::read::<config::OnWriteFailed>(&change).is_some() {
                    break blurs;
                }
            }
        }
    };
    let heard = soon(heard).await;
    assert_eq!(heard, [Some(MAIN_PAGE)]);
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
    let (_folder, _guard, records, _core, program) = served().await;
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
    soon(blurred).await;
}

// runs-here: no window is there, and the test only writes down what one would do
#[tokio::test(flavor = "multi_thread")]
async fn the_buttons_of_a_page_reach_its_window() {
    let mut shown = shown_with(|call| match call {
        // A place at the left edge has no picture.
        WindowCall::Capture { place, .. } if place.x > 0.0 => Some(json!("YWJj")),
        _ => None,
    })
    .await;
    shown.send::<page_window::Minimize>(json!({})).await;
    assert_eq!(shown.told_to().await, WindowAct::Minimize);
    shown.send::<page_window::Maximize>(json!({})).await;
    assert_eq!(shown.told_to().await, WindowAct::Maximize);
    let now = Standing {
        maximized: true,
        ..Standing::default()
    };
    let stands = WindowStands { page: None, now };
    shown.program.request(&stands).await.unwrap();
    shown.send::<page_window::Maximize>(json!({})).await;
    assert_eq!(shown.told_to().await, WindowAct::Unmaximize);
    for (flash, expected) in [(true, WindowAct::Flash), (false, WindowAct::StopFlashing)] {
        let asked = json!({ "flash": flash });
        shown.send::<page_window::FlashFrame>(asked).await;
        assert_eq!(shown.told_to().await, expected);
    }
    shown.send::<page_window::Close>(json!({})).await;
    assert_eq!(shown.told_to().await, WindowAct::Close);

    let region = |x: u8| json!({ "rect": { "x": x, "y": 2, "width": 30, "height": 40 } });
    let picture = shown.send::<page_window::CaptureRegion>(region(1)).await;
    assert_eq!(picture.as_deref(), Some("data:image/jpeg;base64,YWJj"));
    let taken = asked!(shown, WindowCall::Capture { page: None, place } => place);
    assert_eq!(taken, place(1.0, 2.0, 30.0, 40.0));
    let nothing = shown.send::<page_window::CaptureRegion>(region(0)).await;
    assert_eq!(nothing, None);
}

// runs-here: no window is there, and the test only writes down what one would do
#[tokio::test(flavor = "multi_thread")]
async fn the_button_of_a_page_without_a_window_is_for_the_main_one() {
    let mut shown = shown().await;
    let page = SenderPage {
        id: 99,
        is_destroyed: false,
    };
    let asked: page_window::Minimize = message(json!({}));
    shown.desk.answer(page, asked).await.unwrap();
    assert_eq!(shown.told_to().await, WindowAct::Minimize);
}

/// A notice of the core lets the window flash only while the user looks elsewhere.
// runs-here: the window only says how it stands, and writes down what it is to do
#[tokio::test(flavor = "multi_thread")]
async fn a_part_of_the_core_sees_whether_the_window_has_the_focus_and_lets_it_flash() {
    let mut shown = shown().await;
    let is_focused = |desk: &Desk| Ok(page_of(desk).is_focused());
    assert!(shown.desk.ask(is_focused).await.unwrap());
    let now = Standing::default();
    let stands = WindowStands { page: None, now };
    shown.program.request(&stands).await.unwrap();
    assert!(!shown.desk.ask(is_focused).await.unwrap());
    let flashes = |desk: &Desk| {
        page_of(desk).flash_frame();
        Ok(())
    };
    shown.desk.ask(flashes).await.unwrap();
    assert_eq!(shown.told_to().await, WindowAct::Flash);
}

/// A picture as the clipboard has it.
fn png(width: u32, height: u32) -> String {
    let mut png = Cursor::new(Vec::new());
    DynamicImage::new_rgba8(width, height)
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(png.into_inner())
}

// runs-here: the clipboard is the one of the test, and no folder opens
#[tokio::test(flavor = "multi_thread")]
async fn what_is_copied_goes_through_the_windows_program() {
    let copied = std::sync::Mutex::new(Some(png(3, 2)));
    let mut shown = shown_with(move |call| match call {
        // The second time there is no picture.
        WindowCall::ReadPicture => Some(json!(copied.lock().unwrap().take())),
        _ => None,
    })
    .await;
    shown
        .send::<clipboard::WriteText>(json!({ "text": "a line" }))
        .await;
    let text = asked!(shown, WindowCall::WriteText(text) => text);
    assert_eq!(text, "a line");
    let file = shown.chosen.clone();
    shown
        .send::<shell::ShowItemInFolder>(json!({ "fullPath": file }))
        .await;
    let revealed = asked!(shown, WindowCall::RevealPath(path) => path);
    assert_eq!(revealed, shown.chosen);

    let (tell, told) = tokio::sync::oneshot::channel();
    let copies_again = move |desk: &Desk| {
        let desktop = desktop_of(desk);
        tokio::task::spawn_local(async move {
            let picture = read_clipboard_image(&desktop).await.unwrap();
            write_clipboard_image(&desktop, &*picture).await;
            let left = desktop.read().await.unwrap().len();
            tell.send((picture.size(), left)).unwrap();
        });
        Ok(())
    };
    shown.desk.ask(copies_again).await.unwrap();
    assert_eq!(told.await.unwrap(), ((3.0, 2.0), 0));
    let written = asked!(shown, WindowCall::WritePicture(png) => png);
    let written = STANDARD.decode(written).unwrap();
    let written = image::load_from_memory(&written).unwrap();
    assert_eq!((written.width(), written.height()), (3, 2));
}

/// The way of the core's parts to the window of this test.
pub fn desktop_of(desk: &Desk) -> DesktopOfCore {
    let (link, pushes) = (desk.window.clone(), desk.pushes.clone());
    DesktopOfCore::new(link, pushes, PageNumbers::default())
}

/// Windows shows a picture with the number on the button of the taskbar, and the other systems have a number of their own.
// runs-here: the test only writes down what the window would show
#[tokio::test(flavor = "multi_thread")]
async fn the_apps_icon_says_how_many_agents_wait() {
    let mut shown = shown_with(|call| match call {
        WindowCall::RunScript { .. } => Some(json!(["data:small", "data:large"])),
        _ => None,
    })
    .await;
    for count in [2_u8, 0] {
        let shows = move |desk: &Desk| {
            badge_display(&desktop_of(desk))(usize::from(count));
            Ok(())
        };
        shown.desk.ask(shows).await.unwrap();
        if cfg!(windows) {
            let overlay = asked!(shown, WindowCall::SetOverlay(overlay) => overlay);
            let (picture, description) = if count == 0 {
                (None, String::new())
            } else {
                let description = "2 agents need you".to_owned();
                (Some("data:large".to_owned()), description)
            };
            let expected = Overlay {
                picture,
                description,
            };
            assert_eq!(overlay, expected);
        } else {
            let number = asked!(shown, WindowCall::SetBadge(number) => number);
            assert_eq!(number, u32::from(count));
        }
    }
}

// runs-here: no key is taken, because the test answers for the system
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_another_app_has_is_told() {
    let shown = shown_with(|call| match call {
        WindowCall::TryKeys(_) => Some(json!([true, false, null])),
        _ => None,
    })
    .await;
    let asked = json!({ "combos": ["Ctrl+Shift+K", "Ctrl+Shift+L", "Ctrl+Shift+M"] });
    let keys = shown.send::<keybindings::ProbeGlobal>(asked).await;
    let expected = json!({
        "Ctrl+Shift+K": "available", "Ctrl+Shift+L": "taken", "Ctrl+Shift+M": "unsupported",
    });
    assert_eq!(json!(keys), expected);
}

// runs-here: no notice is shown and no key is taken, because the test answers for the system
#[tokio::test(flavor = "multi_thread")]
async fn a_part_of_the_core_hears_how_its_notice_ended_and_that_a_key_is_taken() {
    // Each question holds its own answer.
    let shown = shown_with(|call| match call {
        WindowCall::ShowNotice(notice) => serde_json::from_str(&notice.body).ok(),
        WindowCall::TryKeys(keys) => serde_json::from_str(&keys[0]).ok(),
        _ => None,
    })
    .await;
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let asks = move |desk: &Desk| {
        let desktop = desktop_of(desk);
        assert!(!desktop.register("[false]").unwrap());
        let unreadable = desktop.register("[]").unwrap_err();
        assert_eq!(unreadable.to_string(), "the system cannot read these keys");
        let failed = r#"{"end":"failed","why":"no room"}"#;
        let (closed, clicked) = (r#"{"end":"closed"}"#, r#"{"end":"clicked"}"#);
        for body in [closed, clicked, failed, "7"] {
            let tell = tell.clone();
            let notice = DesktopNotice {
                title: String::new(),
                body: body.to_owned(),
                silent: None,
                id: None,
                group_id: String::new(),
            };
            desktop.show(notice, Rc::new(move |event| tell.send(event).unwrap()));
        }
        Ok(())
    };
    shown.desk.ask(asks).await.unwrap();
    assert_eq!(told.recv().await, Some(NoticeEvent::Clicked));
    let failed = NoticeEvent::Failed("no room".to_owned());
    assert_eq!(told.recv().await, Some(failed));
    assert!(matches!(told.recv().await, Some(NoticeEvent::Failed(_))));
}

/// A window that an earlier core opened means nothing to this one.
// runs-here: the core is a task of this test, and the window is only written down
#[tokio::test(flavor = "multi_thread")]
async fn only_a_window_that_this_core_has_opened_gets_its_number() {
    let shown = shown().await;
    let opens = |desk: &Desk| {
        let window = json!({ "page": 7, "title": "", "position": null, "size": [9, 9],
            "minSize": [1, 1], "background": "", "arguments": [] });
        let window = serde_json::from_value(window).unwrap();
        desk.window.open_window(window, Place::default());
        Ok(desk.window.run())
    };
    let this = shown.desk.ask(opens).await.unwrap();
    for (run, page, expected) in [
        ("another", 7, false),
        (this.as_str(), 8, false),
        (this.as_str(), 7, true),
    ] {
        let run = run.to_owned();
        let claimed = shown.window.request(&ClaimPage { run, page }).await;
        assert_eq!(claimed.is_ok(), expected, "{claimed:?}");
    }
}

/// A list of the board is written down whole, and of any other message only its name and why it failed.
// runs-here: the core is a task of this test, and the log is in its folder
#[tokio::test(flavor = "multi_thread")]
async fn the_messages_are_written_down_when_a_developer_asks_for_it() {
    let shown = shown().await;
    let on = json!({ "config": { "developer": { "recordIpcTraffic": true } } });
    shown.send::<config::Set>(on).await;
    let all = json!({ "projectId": null });
    let columns = shown.send::<swimlanes::List>(all).await;
    let outside = json!({ "input": { "name": "Outside", "path": "/elsewhere" } });
    let outside = message::<project_messages::Create>(outside);
    let refused = shown.window.request(&outside).await.unwrap_err();
    let pushes = |desk: &Desk| {
        desk.pushes.send_on(ipc::PROJECT_LIST_CHANGED, &[]);
        desk.pushes
            .send_on(ipc::TASK_PR_LINK_CHANGED, &[json!("p")]);
        Ok(desk.open_now.path().unwrap())
    };
    let project = shown.desk.ask(pushes).await.unwrap();
    let logs = Path::new(&project).join(".kangentic").join("logs");
    let written = async {
        loop {
            let mut files = std::fs::read_dir(&logs).into_iter().flatten().flatten();
            let log = files.find(|file| file.file_name().to_string_lossy().starts_with("ipc-"));
            let text = log.and_then(|log| std::fs::read_to_string(log.path()).ok());
            let text = text.unwrap_or_default();
            if text.contains(ipc::TASK_PR_LINK_CHANGED) && text.ends_with('\n') {
                break text;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let text = soon(written).await;
    let line = |channel: &str| -> Value {
        let mut lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
        lines
            .find(|line: &Value| line["channel"] == channel)
            .unwrap()
    };
    let list = line(ipc::SWIMLANE_LIST);
    assert_eq!(
        (&list["args"], &list["result"]),
        (&json!([null]), &json!(columns))
    );
    let failed = line(ipc::PROJECT_CREATE);
    assert_eq!(failed["args"]["redacted"], true);
    assert_eq!(failed["error"]["message"], refused.to_string());
    let push = line(ipc::TASK_PR_LINK_CHANGED);
    assert_eq!(push["args"], json!(["p"]));
    assert_eq!(push["error"]["name"], "PushDropped", "no page hears it");
    assert!(!text.contains(ipc::PROJECT_LIST_CHANGED));
}

fn asks_for_webgl(call: &WindowCall) -> bool {
    matches!(call, WindowCall::RunScript { page: None, script } if script.contains("webgl2"))
}

/// An agent opens the second one while the user types in another window.
// runs-here: the windows are only written down
#[tokio::test(flavor = "multi_thread")]
async fn a_window_that_leaves_the_keyboard_opens_a_step_beside_the_one_of_its_kind() {
    let mut shown = shown_with(move |call| {
        let display = DisplayPlace {
            bounds: place(0.0, 0.0, 1920.0, 1080.0),
            work_area: place(0.0, 0.0, 1920.0, 1040.0),
            scale: 1.0,
        };
        let desks = json!({ "displays": [display], "platform": "" });
        (*call == WindowCall::Displays).then_some(desks)
    })
    .await;
    let mut follower = shown.window.follow::<AppPushes>().await.unwrap();
    follower.next().await.unwrap();
    let put = place(5.0, 6.0, 700.0, 500.0);
    let opens = move |desk: &Desk| {
        let desktop = desktop_of(desk);
        let windows = pop_outs::manager(desk, &desktop);
        let kinds = ["browser", "browser", "changes"];
        for (page, kind) in (1_u32..).zip(kinds) {
            let task = json!({ "taskId": page.to_string(), "projectId": "p" });
            let of = json!({ "kind": kind, "params": task });
            let of: PopOutDescriptor = serde_json::from_value(of).unwrap();
            let options = OpenOptions {
                focus: page != 2,
                ..OpenOptions::default()
            };
            let window = windows.open(of, options).unwrap().unwrap();
            assert!(window.web_contents_id() == page && window.is_loading_main_frame());
            desktop.happened(Some(page), Happened::Hears);
            assert!(!window.is_loading_main_frame());
            desktop.happened(Some(page), Happened::StartedLoading);
            assert!(window.is_loading_main_frame(), "its page loads again");
            desktop.happened(Some(page), Happened::Hears);
            window.set_title("Notes").unwrap();
            window.restore();
            window.set_background_color("#102030").unwrap();
            window.set_bounds(rect(put)).unwrap();
        }
        desktop.happened(Some(1), Happened::Resized);
        desktop.happened(Some(3), Happened::Moved);
        desktop.happened(Some(2), Happened::Blurred);
        desktop.happened(Some(2), Happened::Closed);
        // The core keeps them for as long as it runs.
        tokio::task::spawn_local(async move {
            std::future::pending::<()>().await;
            drop(windows);
        });
        Ok(())
    };
    shown.desk.ask(opens).await.unwrap();
    let act = |act| WindowCall::OnWindow { page: Some(2), act };
    let set_place = |place| WindowCall::SetPlace { page: 2, place };
    // The first one is in the middle, at 360 and 120.
    let to = place(388.0, 148.0, 1200.0, 800.0);
    let (title, color) = ("Notes".to_owned(), "#102030".to_owned());
    for expected in [
        set_place(to),
        act(WindowAct::ShowInactive),
        WindowCall::SetTitle { page: 2, title },
        act(WindowAct::Restore),
        WindowCall::SetBackground { page: 2, color },
        set_place(put),
    ] {
        let of_second = |call: &WindowCall| match call {
            WindowCall::SetPlace { page, .. }
            | WindowCall::SetBackground { page, .. }
            | WindowCall::SetTitle { page, .. } => *page == 2,
            WindowCall::OnWindow { page, .. } => *page == Some(2),
            _ => false,
        };
        let asked = shown.asked(|call| of_second(&call).then_some(call)).await;
        assert_eq!(asked, expected);
    }

    // The main window hears how many are open, and only the one that lost the keyboard hears of that.
    let mut told = Vec::new();
    while told.len() < 5 {
        if let Update::Change { change, .. } = follower.next().await.unwrap() {
            let open = change.params["openInstanceKeys"].as_array().map(Vec::len);
            if open.is_some() || change.channel == ipc::TRANSCRIBE_WINDOW_BLUR {
                told.push((change.to, open));
            }
        }
    }
    let main = |open| (Some(MAIN_PAGE), Some(open));
    assert_eq!(told, [main(1), main(2), main(3), (Some(2), None), main(2)]);
    let place = json!({ "x": 5, "y": 6, "width": 700, "height": 500 });
    let kept = json!({ "bounds": place, "displayId": 0, "maximized": false });
    let expected = json!({ "browser": kept, "changes": kept });
    let is_kept = move |desk: &Desk| Ok(desk.configs.load().get("popOutBounds") == Some(&expected));
    let keeps = async {
        while !shown.desk.ask(is_kept.clone()).await.unwrap() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    soon(keeps).await;
}

// runs-here: the core is a task of this test, and the script is only written down
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_cannot_draw_with_webgl_is_asked_once_and_says_so() {
    let answers = |call: &WindowCall| asks_for_webgl(call).then(|| json!("disabled_off"));
    let mut shown = shown_with(answers).await;
    shown.starts().await;
    for _ in 0..2 {
        let status = shown.send::<gpu_health::ReadStatus>(json!({})).await;
        assert!(!status.webgl_available);
        assert_eq!(status.webgl_feature_status, "disabled_off");
        assert!(!status.software_rendering && !status.notice_pending);
    }
    let mut asked = 0;
    while let Ok(call) = shown.asks.try_recv() {
        asked += usize::from(asks_for_webgl(&call));
    }
    assert_eq!(asked, 1);
}

/// The page cannot say them: its browser has only English texts, and names English on every computer.
// runs-here: the core is a task of this test, and it only reads the list of languages of this user
#[tokio::test(flavor = "multi_thread")]
async fn the_language_that_is_offered_comes_from_the_system_and_not_from_the_page() {
    let answers = |call: &WindowCall| {
        matches!(call, WindowCall::RunScript { .. }).then(|| json!(["tr", "pl"]))
    };
    let mut shown = shown_with(answers).await;
    shown.starts().await;
    let expected = compute_language_suggestion(LanguageSuggestionInput {
        system_languages: &system_languages(),
        has_display_language: false,
        has_answered_language_suggestion: false,
        shipped_locales: &SHIPPED_LOCALES,
    });
    let info = shown.send::<language::GetInfo>(json!({})).await;
    assert_eq!(json!(info.suggestion), json!(expected.map(app_locale)));
    while let Ok(call) = shown.asks.try_recv() {
        let asks_the_page =
            matches!(&call, WindowCall::RunScript { script, .. } if script.contains("languages"));
        assert!(!asks_the_page, "{call:?}");
    }
}

/// The file is what `noteGpuCrash` leaves behind, and the run before it ended with no word.
// runs-here: the core is a task of this test, and no graphics card is asked
#[tokio::test(flavor = "multi_thread")]
async fn a_start_after_a_crash_of_the_graphics_card_says_so_once() {
    let (folder, guard) = data_of_a_test();
    std::fs::create_dir_all(guard.data_dir()).unwrap();
    let run = json!({ "uptimeSeconds": 60, "exit": null, "at": "2026-01-02T03:05:00.000Z" });
    let of_run = guard.data_dir().join("analytics-run.json");
    std::fs::write(of_run, run.to_string()).unwrap();
    let record = json!({
        "reason": "crashed", "exitCode": 5, "count": 3,
        "firstAt": "2026-01-02T03:04:50.000Z", "lastAt": "2026-01-02T03:05:01.000Z",
        "appVersion": "0.74.0", "featureStatus": {}, "deaths": [], "modeChanges": [],
    });
    let file = guard.data_dir().join(GPU_HEALTH_FILE);
    std::fs::write(&file, record.to_string()).unwrap();

    let answers = |call: &WindowCall| asks_for_webgl(call).then(|| json!("enabled"));
    let shown = shown_in(folder, guard, answers).await;
    shown.starts().await;
    let line = |_: &Desk| Ok(app_here().unwrap().previous_run_log_line());
    let line = shown.desk.ask(line).await.unwrap();
    let ended = "exit=abrupt uptime=1m0s lastAliveAt=2026-01-02T03:05:00.000Z";
    assert_eq!(line, format!("[startup] previous run: {ended}"));
    let mut told = Vec::new();
    for _ in 0..2 {
        let status = shown.send::<gpu_health::ReadStatus>(json!({})).await;
        assert!(status.webgl_available);
        told.push(status.notice_pending);
    }
    assert_eq!(told, [true, false]);
    assert!(!file.exists(), "the next start says it again");
}

// runs-here: the box is only written down
#[tokio::test(flavor = "multi_thread")]
async fn a_box_of_the_program_stands_over_the_main_window_and_its_button_is_told() {
    let mut shown = shown_with(|call| match call {
        WindowCall::ShowMessage(_) => Some(json!(1)),
        _ => None,
    })
    .await;
    let (tell, told) = tokio::sync::oneshot::channel();
    let shows = move |_: &Desk| {
        let message = MessageBox {
            kind: MessageKind::Error,
            title: "Kangentic".to_owned(),
            message: "It stopped".to_owned(),
            detail: "Three times".to_owned(),
            buttons: vec!["OK".to_owned(), "Later".to_owned()],
            default_button: Some(0),
            cancel_button: Some(1),
        };
        let pressed = app_here().unwrap().show_message(None, message);
        tokio::task::spawn_local(async move {
            tell.send(pressed.await.unwrap()).unwrap();
        });
        Ok(())
    };
    shown.desk.ask(shows).await.unwrap();
    assert_eq!(told.await.unwrap(), 1);
    let asked = asked!(shown, WindowCall::ShowMessage(message) => message);
    let expected = ShownMessage {
        page: None,
        is_error: true,
        title: "Kangentic".to_owned(),
        message: "It stopped".to_owned(),
        detail: "Three times".to_owned(),
        buttons: vec!["OK".to_owned(), "Later".to_owned()],
        plain_buttons: false,
        default_button: Some(0),
        cancel_button: Some(1),
    };
    assert_eq!(asked, expected);
}

/// A project that the command of a preview names is opened, and one outside of the test projects is refused before that.
// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test(flavor = "multi_thread")]
async fn the_program_opens_a_folder_of_the_test_projects_and_no_other() {
    let shown = shown().await;
    let outside = tempfile::tempdir().unwrap();
    for (path, opens) in [
        (outside.path().to_string_lossy().into_owned(), false),
        (shown.chosen.clone(), true),
    ] {
        let (tell, told) = tokio::sync::oneshot::channel();
        let asked = path.clone();
        let open = move |_: &Desk| {
            let opened = app_here().unwrap().open_project(&asked);
            tokio::task::spawn_local(async move {
                let opened = opened.await.map(|project| project.unwrap().path);
                tell.send(opened.map_err(|error| error.to_string()))
                    .unwrap();
            });
            Ok(())
        };
        shown.desk.ask(open).await.unwrap();
        let opened = told.await.unwrap();
        assert_eq!(opened.is_ok(), opens, "{opened:?}");
        if let Ok(opened) = opened {
            assert_eq!(Path::new(&opened), Path::new(&path));
        }
        assert_eq!(outside.path().read_dir().unwrap().count(), 0);
    }
}

/// A message of a page asks for it too, and there a test skips it, as in the original.
// runs-here: nothing starts again, because the window of this test only writes it down
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_is_asked_of_the_window_and_then_the_core_ends() {
    let mut shown = shown().await;
    shown.starts().await;
    let restarts = |_: &Desk| {
        let context = RelaunchContext {
            is_test: false,
            dev_restart_file: None,
            dev_restart_in_background: false,
            now: Timestamp::now(),
        };
        app_here().unwrap().relaunch(context).unwrap();
        Ok(())
    };
    shown.desk.ask(restarts).await.unwrap();
    shown
        .asked(|call| (call == WindowCall::StartAgain).then_some(()))
        .await;
    // Before the failsafe, which ends the whole program of the tests after 6 s.
    let ended = tokio::time::timeout(Duration::from_secs(5), shown.core).await;
    ended.expect("the core ends by itself").unwrap();
}

/// A task that is open in a minimized window would else open where nobody sees it.
// runs-here: the window is only written down
#[tokio::test(flavor = "multi_thread")]
async fn the_window_with_the_details_of_a_task_is_restored_and_gets_the_keyboard() {
    let mut shown = shown().await;
    let now = Standing {
        minimized: true,
        ..Standing::default()
    };
    let stands = WindowStands { page: None, now };
    shown.program.request(&stands).await.unwrap();
    let raises = |desk: &Desk| {
        let windows = DetailWindows(desktop_of(desk));
        // The second number is no page's, and the third is that of a window that is not there.
        let [main, no_page, closed] = [0.0, 0.5, 9.0].map(Number::new);
        let minimized = [main, no_page, closed].map(|page| windows.is_minimized(page));
        windows.focus(no_page);
        windows.restore(main);
        windows.focus(main);
        Ok((minimized, windows.stays_in_background()))
    };
    let told = shown.desk.ask(raises).await.unwrap();
    assert_eq!(told, ([true, false, false], false));
    for expected in [WindowAct::Restore, WindowAct::Focus] {
        let act = asked!(shown, WindowCall::OnWindow {
            page: None,
            act: act @ (WindowAct::Restore | WindowAct::Focus),
        } => act);
        assert_eq!(act, expected);
    }
}

/// The first display is the primary one. A window that cannot say leaves a place without a size.
// runs-here: the test answers for the displays
#[tokio::test(flavor = "multi_thread")]
async fn a_window_of_its_own_opens_by_the_displays_that_the_window_names() {
    let first = place(0.0, 0.0, 1920.0, 1080.0);
    let displays = [first, place(1920.0, 0.0, 800.0, 600.0)].map(|bounds| DisplayPlace {
        bounds,
        work_area: place(1.0, 2.0, 3.0, 4.0),
        scale: 1.0,
    });
    let known = json!({ "displays": displays, "platform": "wayland" });
    for (answer, platform, bounds) in [
        (known, "wayland", first),
        (Value::Null, "", Place::default()),
    ] {
        let shown = shown_with(move |call| {
            let is_asked = *call == WindowCall::Displays;
            is_asked.then(|| answer.clone())
        })
        .await;
        let asks = |desk: &Desk| {
            let windows = WindowsOfProgram::new(desktop_of(desk));
            Ok((windows.display_platform(), windows.primary_display()))
        };
        let told = shown.desk.ask(asks).await.unwrap();
        assert_eq!(told, (platform.to_owned(), rect(bounds)));
    }
}

// runs-here: the window is only written down, and names no display
#[tokio::test(flavor = "multi_thread")]
async fn a_place_that_cannot_be_kept_is_logged() {
    let shown = shown().await;
    let (heard, lines) = hears();
    let moves = |desk: &Desk| {
        // For as long as the thread of this core lives.
        std::mem::forget(tracing::subscriber::set_default(heard));
        let desktop = desktop_of(desk);
        let windows = pop_outs::manager(desk, &desktop);
        let of = json!({ "kind": "browser", "params": { "taskId": "t", "projectId": "p" } });
        let of: PopOutDescriptor = serde_json::from_value(of).unwrap();
        let window = windows.open(of, OpenOptions::default()).unwrap().unwrap();
        desktop.happened(Some(window.web_contents_id()), Happened::Moved);
        // The core keeps them for as long as it runs.
        tokio::task::spawn_local(async move {
            std::future::pending::<()>().await;
            drop(windows);
        });
        Ok(())
    };
    shown.desk.ask(moves).await.unwrap();
    let why = "[pop-out] The place of browser was not saved: ";
    let is_logged = async {
        while !lines.lock().unwrap().contains(why) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    soon(is_logged).await;
}

/// It is hidden, so nobody would see that it is empty before it is opened.
// runs-here: the window is only written down
#[tokio::test(flavor = "multi_thread")]
async fn a_window_made_ahead_goes_when_its_page_has_crashed() {
    let mut shown = shown().await;
    let wanted = json!({ "kind": "changes-file", "wanted": true });
    shown.send::<pop_out::SetPrewarmDemand>(wanted).await;
    let is_ahead = |argument: &String| argument.ends_with("changes-file");
    let page = shown
        .asked(|call| match call {
            WindowCall::OpenWindow(window) if window.arguments.iter().any(is_ahead) => {
                Some(window.page)
            }
            _ => None,
        })
        .await;
    let gone = ProcessGone {
        page: Some(page),
        what: BrowserProcess::Page,
        reason: "crashed".to_owned(),
        exit_code: None,
        url: String::new(),
    };
    shown.program.request(&gone).await.unwrap();
    let (page, act) = (Some(page), WindowAct::Destroy);
    let destroyed = WindowCall::OnWindow { page, act };
    shown.asked(|call| (call == destroyed).then_some(())).await;
}

/// A window that finds its core gone starts another, and the installer would wait for that one.
// runs-here: nothing is installed or starts again, because the window of this test only writes it down
#[tokio::test(flavor = "multi_thread")]
async fn the_window_goes_before_the_core_when_an_installer_waits() {
    for (after, first) in [
        (
            After::Ends,
            WindowCall::OnWindow {
                page: None,
                act: WindowAct::Destroy,
            },
        ),
        (After::StartsAgain, WindowCall::StartAgain),
    ] {
        let mut shown = shown().await;
        shown.starts().await;
        let ends = move |_: &Desk| {
            end_here_for_the_update(after);
            Ok(())
        };
        shown.desk.ask(ends).await.unwrap();
        shown.asked(|call| (call == first).then_some(())).await;
        let ended = tokio::time::timeout(Duration::from_secs(10), shown.core).await;
        ended.expect("the core ends by itself").unwrap();
    }
}
