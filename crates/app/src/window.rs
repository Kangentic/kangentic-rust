//! The window, and the commands its page has.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::{fs, io};
#[cfg(windows)]
use std::{thread, time::Duration};

use kangentic_artifact_viewer::bridge::messages::window::FlashFrame;
use kangentic_artifact_viewer::bridge::window_start::ERROR_REPORTING_ARGUMENT;
#[cfg(windows)]
use kangentic_browser_pane::AppBrowser;
use kangentic_core_link::{Failure, JoinFrom, Request, SnapshotOf, TerminalId};
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::ipc;
use kangentic_startup::program::resolve_graphics_mode;
use kangentic_startup::running::APP_ID;
use kangentic_startup::windows::{
    DEV_PROCESS_APP_ID, saved_window_bounds, window_background_color,
};
use serde::Deserialize;
use tauri::ipc::{
    CapabilityBuilder, Channel, Invoke, InvokeBody, InvokeError, InvokeResponseBody, Response,
};
use tauri::webview::PageLoadEvent;
use tauri::{
    App, Manager, State, Theme, Url, UserAttentionType, WebviewUrl, WebviewWindow, Window,
    WindowEvent,
};
use tokio::sync::watch;

use crate::bridge::{Bridge, Heard, TRIES};
use crate::command::Named;
use crate::core::{CoreProgram, build_of, find_core, is_test, stop_core};
#[cfg(target_os = "linux")]
use crate::displays::DrawnBy;
use crate::displays::{as_displays, desks, place, put_at};
#[cfg(windows)]
use crate::displays::{corner_for, restore_at, work_area_of};
use crate::error::AppError;
use crate::failures;
#[cfg(windows)]
use crate::first_look::prefers_dark;
use crate::last_word::{self, wait_for_last_word};
use crate::marks::mark;
use crate::messages::AskFirstBoard;
use crate::only_window::{self, Start};
use crate::opened_later::{OPEN_PAGE, WAITS_ARGUMENT};
use crate::page_recovery::{self, PageRecovery};
#[cfg(windows)]
use crate::pages::browser_arguments;
use crate::pages::{ALL_BESIDE, Behind, MAIN, Opening, Pages, color};
use crate::place::{Place, folder_in, named_data_dir, original_program};
use crate::preview::{self, PreviewWindow};
use crate::unpacked::unpack_early;
#[cfg(not(windows))]
use crate::webkit;
use crate::window_arguments::locale_argument;
use crate::window_calls::{KeptClipboard, answer_the_core, show_without_focus};
use crate::window_crashes;
#[cfg(target_os = "macos")]
use crate::window_crashes::page_ended;
use crate::window_files::{self, DroppedFiles, tell_paths};
use crate::window_menu;
use crate::window_messages::{Happened, KeepOneReady, OpenKind, OpenNamed, OpenWaiting};
use crate::window_panes::{self, BROWSER_FOLDER, WindowPanes};
#[cfg(windows)]
use crate::window_rest::rest_while_minimized;

#[cfg(windows)]
mod waiting;

/// `productName` in `tauri.conf.json` has no space, because it names the installed app's folder.
pub const TITLE: &str = "Kangentic Port";

/// How long the window waits for the folder that its start names, before it shows the project that was open last.
const OPENS_WITHIN: std::time::Duration = std::time::Duration::from_secs(15);

/// The board is there long before, and the core's own services start as late when no page says so.
#[cfg(windows)]
const AFTER_THE_BOARD: Duration = Duration::from_secs(5);

/// What the window shows.
pub enum Shows {
    /// The screens inside the program.
    Inside,
    /// A page with one line of text and no program. No core is started for it.
    Nothing,
    /// A server on this computer, which live updates come from.
    Server(SocketAddr),
    /// The same, with example pages. Their data is made up, so no core is started for them.
    Pages(SocketAddr),
}

type Asks<'a> = State<'a, Arc<Pages>>;

/// A refused command reaches the page as the text of a `Failure`.
fn refusal(failure: &Failure) -> String {
    serde_json::to_string(failure).unwrap_or_else(|_| failure.message.clone())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asked {
    name: String,
    params: String,
    /// The page's own link takes the answer as bytes, and everybody else as text.
    #[serde(default)]
    in_bytes: bool,
}

/// An answer as the page wants it.
fn answered(json: String, in_bytes: bool) -> InvokeResponseBody {
    if in_bytes {
        return InvokeResponseBody::Raw(json.into_bytes());
    }
    InvokeResponseBody::Json(serde_json::Value::from(json).to_string())
}

/// What the page asks of its own window. The core has no window, so this program answers, as the original's main
/// process does. None for everything else.
fn answer_for_window(window: &Window, name: &str, params: &str) -> Option<Result<String, String>> {
    let done = || "null".to_owned();
    let answer = match name {
        ipc::WINDOW_MINIMIZE => window.minimize().map(|()| done()),
        ipc::WINDOW_MAXIMIZE => window
            .is_maximized()
            .and_then(|maximized| {
                if maximized {
                    window.unmaximize()
                } else {
                    window.maximize()
                }
            })
            .map(|()| done()),
        ipc::WINDOW_CLOSE => window.close().map(|()| done()),
        ipc::WINDOW_IS_FOCUSED => window.is_focused().map(|focused| focused.to_string()),
        ipc::WINDOW_FLASH_FRAME => {
            let asked = serde_json::from_str::<FlashFrame>(params).ok()?;
            let kind = asked.flash.then_some(UserAttentionType::Critical);
            window.request_user_attention(kind).map(|()| done())
        }
        _ => return None,
    };
    Some(answer.map_err(|error| error.to_string()))
}

/// `core_request`. Tauri would start an ordinary command that waits on any of its threads, and two messages
/// could change places. This one queues its message before the next command is looked at.
fn request(pages: &Pages, invoke: Invoke) {
    let asked = match invoke.message.payload() {
        InvokeBody::Json(json) => Asked::deserialize(json).map_err(|error| error.to_string()),
        InvokeBody::Raw(_) => Err("core_request takes JSON".to_owned()),
    };
    let Some(behind) = pages.behind(invoke.message.webview_ref().label()) else {
        return invoke
            .resolver
            .reject(refusal(&Failure::new("LinkError", "the window is closing")));
    };
    match asked {
        Ok(Asked {
            name,
            params,
            in_bytes,
        }) => {
            if let Some(answer) =
                answer_for_window(&invoke.message.webview_ref().window_ref(), &name, &params)
            {
                match answer {
                    Ok(json) => invoke
                        .resolver
                        .resolve(Response::new(answered(json, in_bytes))),
                    Err(why) => invoke.resolver.reject(refusal(&Failure::new("Error", why))),
                }
                return;
            }
            let answer = if name == SnapshotOf::NAME {
                behind.terminals().request(name, params)
            } else {
                behind.core.request(name, params)
            };
            invoke.resolver.respond_async(async move {
                answer
                    .await
                    .map(|json| Response::new(answered(json, in_bytes)))
                    .map_err(|failure| InvokeError::from(refusal(&failure)))
            });
        }
        Err(why) => invoke
            .resolver
            .reject(refusal(&Failure::new("TypeError", why))),
    }
}

#[tauri::command]
fn core_follow(
    topic: String,
    updates: Channel<String>,
    page: WebviewWindow,
    pages: Asks<'_>,
) -> u32 {
    let hear = Box::new(move |update| {
        // Fails only when the page is gone, and then nobody has to hear it.
        let _ = updates.send(update);
    });
    let behind = pages.behind(page.label());
    behind.map_or(0, |behind| behind.core.follow(topic, hear))
}

#[tauri::command]
fn core_unfollow(number: u32, page: WebviewWindow, pages: Asks<'_>) {
    if let Some(behind) = pages.behind(page.label()) {
        behind.core.unfollow(number);
    }
}

/// Output comes as bytes, and everything else as a word. Without an offset it starts at the oldest byte held.
#[tauri::command]
fn terminal_join(
    terminal: TerminalId,
    offset: Option<u64>,
    updates: Channel<InvokeResponseBody>,
    page: WebviewWindow,
    pages: Asks<'_>,
) -> u32 {
    let hear = Box::new(move |heard| {
        let word = |word: &str| InvokeResponseBody::Json(format!("\"{word}\""));
        // It fails only when the page is gone, and then nobody has to hear it.
        let _ = updates.send(match heard {
            Heard::Output(bytes) => InvokeResponseBody::Raw(bytes),
            Heard::Gap => word("gap"),
            Heard::Ended => word("ended"),
            Heard::Lost => word("lost"),
        });
    });
    let from = offset.map_or(JoinFrom::Oldest, JoinFrom::Offset);
    let behind = pages.behind(page.label());
    behind.map_or(0, |behind| behind.terminals().join(terminal, from, hear))
}

/// Answers the output that came while the page drew. It is empty when there was none.
#[tauri::command]
fn terminal_drawn(number: u32, page: WebviewWindow, pages: Asks<'_>) -> Response {
    let behind = pages.behind(page.label());
    Response::new(behind.map_or_else(Vec::new, |behind| behind.terminals().drawn(number)))
}

#[tauri::command]
fn terminal_type(number: u32, text: String, page: WebviewWindow, pages: Asks<'_>) {
    if let Some(behind) = pages.behind(page.label()) {
        behind.terminals().type_text(number, text);
    }
}

#[tauri::command]
fn terminal_leave(number: u32, page: WebviewWindow, pages: Asks<'_>) {
    if let Some(behind) = pages.behind(page.label()) {
        behind.terminals().leave(number);
    }
}

/// The original's `window:close`.
#[tauri::command]
fn window_close(window: WebviewWindow) -> Result<(), String> {
    window.close().map_err(|error| error.to_string())
}

/// The page asks for it where its browser does not know `-webkit-app-region` (`screen/title_bar_drag.rs`).
#[tauri::command]
fn window_drag(window: WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let moves = webkit::drag_window(&window);
    #[cfg(not(target_os = "linux"))]
    let moves = window.start_dragging();
    moves.map_err(|error| error.to_string())
}

/// The page has these two in the place of WebKit's own (`screen/page_clipboard.rs`).
#[cfg(not(windows))]
#[tauri::command(async)]
fn clipboard_read(clipboard: State<'_, KeptClipboard>) -> String {
    // On Linux the program that copied it is asked, for up to four seconds.
    tokio::task::block_in_place(|| clipboard.read_text())
}

#[cfg(not(windows))]
#[tauri::command(async)]
fn clipboard_write(text: String, clipboard: State<'_, KeptClipboard>) -> Result<(), String> {
    tokio::task::block_in_place(|| clipboard.write_text(text)).map_err(|error| error.to_string())
}

/// The page has it in the place of `queryLocalFonts` (`screen/installed_fonts.rs`).
#[cfg(not(windows))]
#[tauri::command]
async fn font_families(window: WebviewWindow) -> Result<Vec<String>, String> {
    let families = webkit::font_families(&window).await;
    families.map_err(|error| error.to_string())
}

/// As Paste of the menu. The page asks for it after a paste that it held back and that no screen took.
#[cfg(target_os = "linux")]
#[tauri::command]
fn page_paste(window: WebviewWindow) -> Result<(), String> {
    webkit::paste(&window).map_err(|error| error.to_string())
}

/// The threads of this program. It only passes messages on, and left alone its library starts one for each processor.
fn start_threads() -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()?;
    tauri::async_runtime::set(runtime.handle().clone());
    // They stay until the program ends, as the library's own do.
    std::mem::forget(runtime);
    Ok(())
}

/// The window that waits opens with the project that was open last.
fn fits_the_waiting_one(named: &Named) -> bool {
    named.project.is_none()
}

/// Opens the window and stays until it is closed. The core goes on after that. One that is `minimized` never shows.
pub fn open(
    guard: &RunGuard,
    shows: &Shows,
    (unfocused, minimized): (bool, bool),
    like_a_person: bool,
    named: Named,
) -> Result<ExitCode, AppError> {
    start_threads().map_err(AppError::io("the window cannot start its threads"))?;
    // A script that names the data folder shares the screen with a person at the keyboard.
    let unfocused = unfocused || minimized || named_data_dir().is_some();
    // The original takes no lock in its tests and its previews. Here a script starts more than one window.
    let is_alone = matches!(shows, Shows::Inside | Shows::Server(_))
        && (like_a_person || !unfocused)
        && !is_test();
    // Live updates change the page and the program while one would wait. One that waited is never minimized.
    let keeps_one_ready = cfg!(windows) && is_alone && !minimized && matches!(shows, Shows::Inside);
    let names_folder = names_data_dir(&named);
    let waiting = (keeps_one_ready && fits_the_waiting_one(&named)).then(|| {
        original_program()
            .and_then(|program| build_of(&program))
            .map(|build| OpenWaiting {
                build,
                kind: OpenKind {
                    unfocused,
                    names_folder,
                },
            })
    });
    // Without its build it opens a window of its own.
    let waiting = waiting.and_then(Result::ok);
    let _only = if is_alone {
        match tauri::async_runtime::block_on(only_window::start(guard, waiting.as_ref())) {
            Ok(Start::Opens(only)) => Some(only),
            Ok(Start::IsOpen) => return Ok(ExitCode::SUCCESS),
            Err(error) => {
                eprintln!("kangentic-app: cannot tell whether a window is open: {error}");
                None
            }
        }
    } else {
        None
    };
    let how = How {
        unfocused,
        minimized,
        is_preview: false,
        has_supervisor: false,
        keeps_one_ready,
        names_folder,
        waits: false,
    };
    open_and_stay(guard, shows, how, None, named.project)
}

/// Makes the window and its page, and shows nothing until the core says so. It ends when the core does.
#[cfg(windows)]
pub fn wait_to_open(guard: &RunGuard, unfocused: bool) -> Result<ExitCode, AppError> {
    start_threads().map_err(AppError::io("the window cannot start its threads"))?;
    let how = How {
        unfocused,
        minimized: false,
        is_preview: false,
        has_supervisor: false,
        keeps_one_ready: true,
        names_folder: names_data_dir(&Named::default()),
        waits: true,
    };
    open_and_stay(guard, &Shows::Inside, how, None, None)
}

/// The core never starts one there.
#[cfg(not(windows))]
pub fn wait_to_open(_: &RunGuard, _: bool) -> Result<ExitCode, AppError> {
    Err(AppError::UnknownArgument {
        argument: crate::command::WAITING_WINDOW.to_owned(),
    })
}

/// How the main window opens.
#[derive(Debug, Clone, Copy)]
struct How {
    unfocused: bool,
    minimized: bool,
    is_preview: bool,
    /// One of `preview` started it, and says when it closes or starts again.
    has_supervisor: bool,
    /// The core has the next one ready, once this one is closed.
    keeps_one_ready: bool,
    /// The start named its data folder, and the next one has to get the same.
    names_folder: bool,
    /// It opens when the core says so.
    waits: bool,
}

/// Lets a window do what the core asks, and say how it stands. The second time it changes nothing.
type AnswersTheCore = Arc<dyn Fn(&WebviewWindow) + Send + Sync>;

fn names_data_dir(named: &Named) -> bool {
    named.data_dir.is_some() || named_data_dir().is_some()
}

/// `openProjectByPath` for the folder that the start names. It is done before the page asks for its first board, so that
/// the page shows this project at once. The core may have run for long, so this is no argument of its start.
pub async fn open_project(core: &kangentic_core_link::Window, path: String) {
    let asked = OpenNamed { path };
    let opened = core.request(&asked);
    let why = match tokio::time::timeout(OPENS_WITHIN, opened).await {
        Ok(Ok(_)) => return,
        Ok(Err(error)) => error.to_string(),
        Err(_) => "it takes too long".to_owned(),
    };
    // The project that was open last is shown.
    eprintln!("kangentic-app: the folder was not opened: {why}");
}

/// The same for a preview, and for the app that somebody works in while it is updated. Its core ends with the window, because
/// nothing would ask it again, and the next start can have a newer one.
pub fn open_preview(guard: &RunGuard, preview: &PreviewWindow) -> Result<ExitCode, AppError> {
    let is_live = preview.is_live();
    if !is_live {
        preview::wait_until_inside(guard)?;
    }
    start_threads().map_err(AppError::io("the window cannot start its threads"))?;
    let _only = if is_live {
        match tauri::async_runtime::block_on(only_window::start(guard, None)) {
            Ok(Start::Opens(only)) => Some(only),
            Ok(Start::IsOpen) => return Ok(ExitCode::from(preview::OPEN_ELSEWHERE)),
            Err(error) => {
                eprintln!("kangentic-app: cannot tell whether a window is open: {error}");
                None
            }
        }
    } else {
        None
    };
    let shows = Shows::Server(preview.server);
    // Behind everything else is the taskbar.
    let in_background = preview.opens_in_background();
    let how = How {
        // Else it takes the keyboard from the program in front, small as it is.
        unfocused: in_background,
        minimized: in_background,
        is_preview: !is_live,
        has_supervisor: true,
        keeps_one_ready: false,
        names_folder: true,
        waits: false,
    };
    let closed = open_and_stay(guard, &shows, how, Some(preview), None);
    // How the window ended is what counts. The supervisor asks a core that still runs once more.
    if let Err(error) = tauri::async_runtime::block_on(stop_core(guard)) {
        eprintln!("kangentic-app: the core may still run: {error}");
    }
    closed
}

fn open_and_stay(
    guard: &RunGuard,
    shows: &Shows,
    how: How,
    preview: Option<&PreviewWindow>,
    project: Option<String>,
) -> Result<ExitCode, AppError> {
    // First, so that nothing after it can keep a window behind whose core has gone.
    #[cfg(windows)]
    let made = how.waits.then(waiting::hear_the_core);
    let mut context = tauri::generate_context!();
    if matches!(shows, Shows::Inside) {
        unpack_early(&mut context);
    }
    #[cfg_attr(not(windows), expect(unused_mut, reason = "no window waits there"))]
    let mut early = Early::begin(guard, settings_of(guard))?;
    #[cfg(windows)]
    {
        early.made = made;
    }
    let core = match shows {
        Shows::Pages(_) | Shows::Nothing => None,
        Shows::Inside | Shows::Server(_) => {
            let this =
                || original_program().map_err(AppError::io("cannot tell where this program is"));
            let (program, launch) = match preview {
                Some(preview) => (preview.program.clone(), preview.launch.clone()),
                None => (this()?, Vec::new()),
            };
            Some(NewestCore::of(program, guard, launch)?)
        }
    };
    let core = Arc::new(core);
    // The core has another folder to start from. Only the first core is asked, and never again after a live update.
    let project = project.and_then(|named| std::path::absolute(named).ok());
    let project = Arc::new(Mutex::new(
        project.map(|path| path.to_string_lossy().into_owned()),
    ));
    let runtime = tauri::async_runtime::handle();
    let look_in = guard.clone();
    // A window that waits has no way to the core, so for the core none is open.
    let (opens, is_open) = watch::channel(!how.waits);
    // The window opens while the core starts.
    let find = move |replace| {
        let (guard, core, mut is_open) = (look_in.clone(), Arc::clone(&core), is_open.clone());
        let project = Arc::clone(&project);
        async move {
            if is_open.wait_for(|is_open| *is_open).await.is_err() {
                // The program ends, and must not start a core once more.
                std::future::pending::<()>().await;
            }
            let (of_guard, of_core) = (guard.clone(), Arc::clone(&core));
            // A newer program is copied first, which is 200 MB.
            let program = tauri::async_runtime::spawn_blocking(move || {
                let core = (*of_core).as_ref();
                let core =
                    core.ok_or_else(|| AppError::Core("this page has no core".to_owned()))?;
                core.program(&of_guard, replace)
            });
            let found = find_core(&guard, &program.await??, replace).await?;
            if let Some(core) = &*core {
                core.has_run.store(true, Ordering::Relaxed);
            }
            let named = project
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(path) = named {
                open_project(&found, path).await;
            }
            Ok(found)
        }
    };
    let core = if preview.is_some() {
        Bridge::start_with_live_updates(runtime.inner().clone(), Some(TRIES), find)
    } else {
        Bridge::start(runtime.inner().clone(), Some(TRIES), find)
    };
    if matches!(shows, Shows::Inside | Shows::Server(_)) {
        // The core has this ready while the browser still starts.
        core.ask_ahead(AskFirstBoard::NAME.to_owned(), "{}".to_owned());
    }
    let pages = Arc::new(Pages::new(Arc::new(Behind::new(
        core,
        runtime,
        guard.clone(),
    ))));
    let asks = Arc::clone(&pages);
    #[cfg(target_os = "macos")]
    let of_crashes = Arc::clone(&pages);
    let others: fn(Invoke) -> bool = tauri::generate_handler![
        core_follow,
        core_unfollow,
        terminal_join,
        terminal_drawn,
        terminal_type,
        terminal_leave,
        window_close,
        window_drag,
        #[cfg(not(windows))]
        clipboard_read,
        #[cfg(not(windows))]
        clipboard_write,
        #[cfg(not(windows))]
        font_families,
        #[cfg(target_os = "linux")]
        page_paste,
        #[cfg(target_os = "linux")]
        window_files::given_files,
        #[cfg(target_os = "linux")]
        window_files::given_file,
        window_files::file_path,
        window_panes::pane_place,
        window_menu::system_menu,
        last_word::window_left,
        page_recovery::page_panicked
    ];
    #[cfg(target_os = "linux")]
    webkit::before_windows();
    mark("tauri-asked");
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder
        .on_web_content_process_terminate(move |webview| page_ended(webview, &of_crashes))
        .menu(crate::mac_app::menu);
    let app = builder
        .manage(Arc::clone(&pages))
        .manage(KeptClipboard::default())
        .manage(DroppedFiles::default())
        .manage(PageRecovery::default())
        .invoke_handler(move |invoke| {
            if invoke.message.command() == "core_request" {
                request(&asks, invoke);
                return true;
            }
            others(invoke)
        })
        .build(context)?;
    #[cfg(target_os = "linux")]
    {
        app.manage(DrawnBy {
            is_wayland: webkit::is_wayland(),
        });
        webkit::keep_moving();
    }
    mark("tauri-ready");
    show(&app, &pages, guard, shows, early, how, opens)?;
    mark("browser-ready");
    #[cfg(target_os = "macos")]
    crate::mac_app::hear_the_system(&pages);
    #[cfg(target_os = "macos")]
    let code = {
        // The window a person opened, as `is_alone` of `open` says. A preview ends with its window.
        let has_core = matches!(shows, Shows::Inside | Shows::Server(_));
        let stays = has_core && preview.is_none() && !how.unfocused && !is_test();
        app.run_return(move |app, event| crate::mac_app::live_in_dock(app, &event, stays))
    };
    #[cfg(not(target_os = "macos"))]
    let code = app.run_return(|_, _| {});
    if preview.is_some() {
        // The core is asked to end next, and this would start another in its place.
        pages.main.core.end();
    }
    Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from))
}

/// What is known before Tauri runs.
struct Early {
    settings: Option<String>,
    /// The browser's folder.
    folder: PathBuf,
    /// Where a window that waits is handed over.
    #[cfg(windows)]
    made: Option<std::sync::mpsc::Sender<waiting::Ready>>,
}

impl Early {
    fn begin(guard: &RunGuard, settings: Option<String>) -> Result<Self, AppError> {
        let folder = folder_in(guard, BROWSER_FOLDER)
            .map_err(AppError::io("cannot use the browser's folder"))?;
        Ok(Self {
            settings,
            folder,
            #[cfg(windows)]
            made: None,
        })
    }
}

/// Where the window library puts a window whose place is known, so that it shows before its browser is there.
struct AtOnce {
    corner: (f64, f64),
    size: (f64, f64),
}

/// None where the window has to wait until it can be put in its place.
#[cfg(windows)]
fn at_once(
    app: &App,
    saved: crate::window_messages::Place,
    maximize: bool,
) -> tauri::Result<Option<AtOnce>> {
    // A window that grows from its old place would be seen doing it. So it begins as large as it will be.
    let first = if maximize {
        work_area_of(app.handle(), saved)?.unwrap_or(saved)
    } else {
        saved
    };
    Ok(corner_for(app.handle(), first)?.map(|corner| AtOnce {
        corner,
        size: (first.width, first.height),
    }))
}

#[cfg(not(windows))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the one of Windows asks the system"
)]
fn at_once(_: &App, _: crate::window_messages::Place, _: bool) -> tauri::Result<Option<AtOnce>> {
    Ok(None)
}

fn show(
    app: &App,
    pages: &Arc<Pages>,
    guard: &RunGuard,
    shows: &Shows,
    early: Early,
    how: How,
    opens: watch::Sender<bool>,
) -> Result<(), AppError> {
    let How {
        unfocused,
        minimized,
        is_preview,
        ..
    } = how;
    let may_ask = CapabilityBuilder::new("screens")
        .window(MAIN)
        .window(ALL_BESIDE)
        .permission("allow-core-request")
        .permission("allow-core-follow")
        .permission("allow-core-unfollow")
        .permission("allow-terminal-join")
        .permission("allow-terminal-drawn")
        .permission("allow-terminal-type")
        .permission("allow-terminal-leave")
        .permission("allow-window-close")
        .permission("allow-window-drag")
        .permission("allow-file-path")
        .permission("allow-pane-place")
        .permission("allow-system-menu")
        .permission("allow-window-left")
        .permission("allow-page-panicked");
    #[cfg(not(windows))]
    let may_ask = may_ask
        .permission("allow-clipboard-read")
        .permission("allow-clipboard-write")
        .permission("allow-font-families");
    #[cfg(target_os = "linux")]
    let may_ask = may_ask
        .permission("allow-given-files")
        .permission("allow-given-file")
        .permission("allow-page-paste");
    let (address, may_ask) = match shows {
        Shows::Inside => (WebviewUrl::default(), may_ask),
        Shows::Nothing => (WebviewUrl::App("empty.html".into()), may_ask),
        // Only this address, and only in a program that was started for live updates.
        Shows::Server(address) | Shows::Pages(address) => {
            let url = Url::parse(&format!("http://{address}/"))
                .map_err(|error| AppError::io("the server's address")(io::Error::other(error)))?;
            let may_ask = may_ask.remote(format!("{url}*"));
            (WebviewUrl::External(url), may_ask)
        }
    };
    app.add_capability(may_ask)?;
    let app_id = if Place::of_checkout()?.checkout.is_some() {
        DEV_PROCESS_APP_ID
    } else {
        APP_ID
    };
    #[cfg(windows)]
    if let Err(error) = crate::taskbar::name_process(app_id) {
        eprintln!("kangentic-app: the taskbar does not know the program by its name: {error}");
    }
    let has_core = matches!(shows, Shows::Inside | Shows::Server(_));
    let settings = early.settings.as_deref();
    #[cfg(windows)]
    let app_browser = {
        mark("browser-asked");
        let arguments = browser_arguments(draws_without_graphics_card(settings));
        AppBrowser::start(&early.folder, &arguments).map_err(|error| {
            AppError::io("cannot start the browser that draws the app")(io::Error::other(error))
        })?
    };
    mark("browser-runs");
    let opening = pages.open_like(Opening {
        address,
        browser: early.folder,
        #[cfg(windows)]
        app_browser,
        #[cfg(not(windows))]
        without_graphics_card: draws_without_graphics_card(settings),
        unfocused,
        until_restored: how.has_supervisor,
    });
    let displays = as_displays(&desks(app.handle())?);
    let saved = saved_window_bounds(settings, &displays);
    let (dark, light) = (
        window_background_color(settings, true),
        window_background_color(settings, false),
    );
    #[cfg(windows)]
    let is_dark = prefers_dark();
    // Only a window can tell there.
    #[cfg(not(windows))]
    let is_dark = true;
    let first_color = if is_dark { dark } else { light };
    // A script's window stays small, as the original's is in its tests. Never saved, it opens maximized.
    let maximize = saved.as_ref().is_none_or(|saved| saved.maximized) && !unfocused && !is_test();
    let at_once = match &saved {
        Some(saved) if !minimized && !how.waits => at_once(app, place(saved.bounds), maximize)?,
        _ => None,
    };
    let is_in_place = (saved.is_none() || at_once.is_some()) && !how.waits;
    let mut arguments = vec![locale_argument(guard)];
    if is_preview {
        arguments.push(preview::EPHEMERAL_ARGUMENT.to_owned());
    }
    if failures::are_heard() {
        arguments.push(ERROR_REPORTING_ARGUMENT.to_owned());
    }
    if how.waits {
        arguments.push(WAITS_ARGUMENT.to_owned());
    }
    let is_open = opens.subscribe();
    let answers = Arc::new(Once::new());
    let (once, of_core) = (Arc::clone(&answers), Arc::clone(pages));
    let next = how.keeps_one_ready.then_some(KeepOneReady {
        kind: OpenKind {
            unfocused,
            names_folder: how.names_folder,
        },
    });
    let answer: AnswersTheCore = Arc::new(move |window| {
        once.call_once(|| answer_the_core(window, &of_core, app_id, next.clone()));
    });
    #[cfg(windows)]
    let answer_later = Arc::clone(&answer);
    let make = || -> Result<WebviewWindow, AppError> {
        let of_loads = Arc::clone(pages);
        let (answers, answer) = (Arc::clone(&answers), Arc::clone(&answer));
        let is_open = is_open.clone();
        let window = opening
            .window(app, MAIN, &arguments)
            .map_err(|error| AppError::io("cannot open the window")(io::Error::other(error)))?
            .title(TITLE)
            .background_color(color(first_color))
            .on_page_load(move |window, page| match page.event() {
                PageLoadEvent::Started => {
                    of_loads.main.forget_page();
                    // The first page is no news.
                    if answers.is_completed() {
                        of_loads.say_happened(None, Happened::StartedLoading);
                    }
                }
                // The core can ask before that too, and is answered now. So the page starts with nothing beside it.
                PageLoadEvent::Finished if has_core && *is_open.borrow() => {
                    if how.waits {
                        // It opened while the page was loading, or the page is loaded again. It fails only for a window that
                        // is closing.
                        let _ = window.eval(OPEN_PAGE);
                    }
                    answer(&window);
                }
                PageLoadEvent::Finished => {}
            })
            .min_inner_size(964.0, 600.0)
            .focused(!unfocused && !how.waits)
            .maximized(maximize && is_in_place)
            .visible(is_in_place && !minimized);
        let window = match &at_once {
            Some(AtOnce { corner, size }) => window
                .position(corner.0, corner.1)
                .inner_size(size.0, size.1),
            None => window.inner_size(1400.0, 900.0),
        };
        Ok(window.build()?)
    };
    let window = make();
    #[cfg(windows)]
    let window = window.or_else(|error| {
        // Held until the window has its page, so that the browser does not end in between.
        let Ok(_runs) = opening.app_browser.wait_for_the_last_one() else {
            return Err(error);
        };
        eprintln!("kangentic-app: the window is made again, because it failed at first: {error}");
        make()
    });
    let window = window?;
    let its_color = if window.theme()? == Theme::Light {
        light
    } else {
        dark
    };
    if its_color != first_color {
        window.set_background_color(Some(color(its_color)))?;
    }
    #[cfg(windows)]
    if maximize
        && at_once.is_some()
        && let Some(saved) = &saved
    {
        restore_at(&window, place(saved.bounds))?;
    }
    if let Some(saved) = saved.filter(|_| !(how.waits || maximize && at_once.is_some())) {
        put_at(&window, place(saved.bounds))?;
        if minimized || at_once.is_some() {
            // Shown below, or already.
        } else if unfocused {
            show_without_focus(&window, maximize, false)?;
        } else {
            if maximize {
                window.maximize()?;
            }
            window.show()?;
        }
    }
    if minimized {
        preview::show_minimized(&window);
    }
    if how.has_supervisor {
        let (of_core, of_restart) = (Arc::clone(pages), Arc::clone(pages));
        let core = preview::OfTheCore {
            renew: Box::new(move || of_core.main.core.renew()),
            restart: Box::new(move || {
                let asked = of_restart
                    .main
                    .core
                    .request(ipc::APP_RESTART.to_owned(), "{}".to_owned());
                of_restart.main.runtime.spawn(async move {
                    if let Err(error) = asked.await {
                        eprintln!("kangentic-app: the app does not restart: {}", error.message);
                    }
                });
            }),
        };
        preview::hear_the_supervisor(&window, core);
    }
    let (others, handle) = (Arc::clone(pages), app.handle().clone());
    window.on_window_event(move |event| {
        // Once more when it is gone, because one can have opened while the page said its last word.
        if matches!(
            event,
            WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
        ) {
            others.destroy_beside(&handle);
        }
    });
    wait_for_last_word(&window);
    #[cfg(windows)]
    {
        let own = window.clone();
        let passed_on = crate::window_closes::pass_on(move || {
            // It fails only when the program ends.
            let _ = own.close();
        });
        if let Err(error) = passed_on {
            eprintln!("kangentic-app: another program may not be able to close it: {error}");
        }
    }
    if has_core {
        pages.handles.keep(None, &window);
        // There is one main window, so this is the first time.
        let _ = pages
            .panes
            .set(WindowPanes::new(app.handle(), pages, opening));
        #[cfg(windows)]
        remove_deleted_profiles(&opening.app_browser);
        window_crashes::watch(&window, None, pages)?;
        #[cfg(windows)]
        rest_while_minimized(&window);
        tell_paths(&window)?;
        #[cfg(target_os = "linux")]
        {
            webkit::remember_presses(&window)?;
            webkit::turn_on_microphone(&window)?;
        }
    }
    #[cfg(windows)]
    if let Some(made) = early.made {
        waiting::rest(&window, opens.subscribe())?;
        // Last, because the window can open from here on. It fails only when the program ends.
        let _ = made.send(waiting::Ready {
            window,
            guard: guard.clone(),
            opens,
            answer: answer_later,
            unfocused,
        });
    }
    Ok(())
}

/// Call it before anything else of the window.
///
/// # Safety
///
/// Only this thread may run yet.
#[cfg(target_os = "linux")]
pub unsafe fn choose_how_to_draw(guard: &RunGuard) {
    let settings = fs::read_to_string(guard.data_dir().join("config.json")).ok();
    if draws_without_graphics_card(settings.as_deref())
        || !webkit::has_graphics_card(Path::new("/dev"))
    {
        // SAFETY: the caller promises the same.
        unsafe { webkit::draw_without_graphics_card() };
    }
}

/// The program that a window starts its core with. Live updates put a newer one in its place while the window is open.
struct NewestCore {
    /// Where a newer one is put.
    newest: PathBuf,
    launch: Vec<String>,
    program: Mutex<CoreProgram>,
    is_first: AtomicBool,
    /// Whether a core was there for this window. Before that there is nothing to carry on with.
    has_run: AtomicBool,
}

impl NewestCore {
    fn of(newest: PathBuf, guard: &RunGuard, launch: Vec<String>) -> Result<Self, AppError> {
        Ok(Self {
            program: Mutex::new(Self::find(&newest, guard, &launch)?),
            newest,
            launch,
            is_first: AtomicBool::new(true),
            has_run: AtomicBool::new(false),
        })
    }

    fn find(newest: &Path, guard: &RunGuard, launch: &[String]) -> Result<CoreProgram, AppError> {
        CoreProgram::of(newest, guard, launch.to_owned())
            .map_err(AppError::io("cannot prepare the core"))
    }

    /// A newer one only when it has to `replace` a core. After a core that crashed, the same one starts again.
    fn program(&self, guard: &RunGuard, replace: bool) -> Result<CoreProgram, AppError> {
        let is_first = self.is_first.swap(false, Ordering::Relaxed);
        let newer = (replace && !is_first).then(|| Self::find(&self.newest, guard, &self.launch));
        let newer = newer.transpose()?;
        let mut program = self.program.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(newer) = newer {
            *program = newer;
        }
        let program = program.clone();
        Ok(if self.has_run.load(Ordering::Relaxed) {
            program.that_carries_on()
        } else {
            program
        })
    }
}

/// The folders of cookie jars that were deleted in an earlier run. The start has moved them out of the browser's way
/// already, and there are none after most runs.
#[cfg(windows)]
fn remove_deleted_profiles(browser: &AppBrowser) {
    if !browser.has_deleted_profiles() {
        return;
    }
    let browser = browser.clone();
    thread::spawn(move || {
        thread::sleep(AFTER_THE_BOARD);
        if let Err(error) = browser.remove_deleted_profiles() {
            eprintln!(
                "kangentic-app: some folders of deleted cookie jars stay until the next start: {error}"
            );
        }
    });
}

/// What the browser would be started with now.
#[cfg(windows)]
pub fn browser_arguments_now(guard: &RunGuard) -> String {
    browser_arguments(draws_without_graphics_card(settings_of(guard).as_deref()))
}

/// Read here, because the window opens before there is a core.
fn settings_of(guard: &RunGuard) -> Option<String> {
    fs::read_to_string(guard.data_dir().join("config.json")).ok()
}

/// `resolveGraphicsMode()`, as far as the settings say it. A graphics process that crashes ends the window at most, and
/// never the core. So there is no last run that it ended.
fn draws_without_graphics_card(settings: Option<&str>) -> bool {
    let settings = settings.and_then(|settings| serde_json::from_str(settings).ok());
    resolve_graphics_mode(is_test(), &settings.unwrap_or_default(), || None, None).software
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_that_names_a_project_leaves_the_waiting_window_alone() {
        let project = Some("C:/a project".to_owned());
        let data_dir = Some("C:/data".to_owned());
        assert!(fits_the_waiting_one(&Named::default()));
        assert!(fits_the_waiting_one(&Named {
            data_dir,
            project: None
        }));
        assert!(!fits_the_waiting_one(&Named {
            data_dir: None,
            project
        }));
    }

    /// The page says `inBytes` (`crates/app/src/screen`), and whoever does not gets text.
    #[test]
    fn an_answer_goes_as_bytes_only_to_who_asks_for_them() {
        let asked = |more: &str| {
            let asked = format!(r#"{{ "name": "tasks:list", "params": "{{}}"{more} }}"#);
            let asked: Asked = serde_json::from_str(&asked).unwrap();
            answered(r#"["\u00e9"]"#.to_owned(), asked.in_bytes)
        };
        let bytes = asked(r#", "inBytes": true"#);
        assert!(matches!(bytes, InvokeResponseBody::Raw(bytes) if bytes == br#"["\u00e9"]"#));
        let text = asked("");
        assert!(matches!(text, InvokeResponseBody::Json(text) if text == r#""[\"\\u00e9\"]""#));
    }
}
