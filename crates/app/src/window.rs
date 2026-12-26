//! The window, and the commands its page has.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::{fs, io};
#[cfg(windows)]
use std::{thread, time::Duration};

#[cfg(windows)]
use kangentic_app_core::program::resolve_graphics_mode;
use kangentic_app_core::running::APP_ID;
use kangentic_app_core::windows::{DEV_PROCESS_APP_ID, saved_window_bounds, window_background_color};
use kangentic_artifact_viewer::bridge::messages::window::FlashFrame;
#[cfg(windows)]
use kangentic_browser_pane::AppBrowser;
use kangentic_core_link::{Failure, JoinFrom, Request, SnapshotOf, TerminalId};
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::ipc;
use serde::Deserialize;
use tauri::ipc::{CapabilityBuilder, Channel, Invoke, InvokeBody, InvokeError, InvokeResponseBody};
use tauri::webview::PageLoadEvent;
use tauri::{
    App, Manager, State, Theme, Url, UserAttentionType, WebviewUrl, WebviewWindow, Window, WindowEvent,
};

use crate::bridge::{Bridge, Heard, TRIES};
use crate::core::{CoreProgram, find_core, is_test, stop_core};
use crate::displays::{as_displays, desks, place, put_at};
use crate::error::AppError;
use crate::last_word::{self, wait_for_last_word};
use crate::marks::mark;
use crate::messages::AskFirstBoard;
use crate::only_window::{self, Start};
#[cfg(windows)]
use crate::pages::browser_arguments;
use crate::pages::{ALL_BESIDE, Behind, MAIN, Opening, Pages, color};
use crate::place::{Place, folder_in, named_data_dir, original_program};
use crate::preview::{self, PreviewWindow};
use crate::unpacked::unpack_early;
use crate::window_arguments::locale_argument;
use crate::window_calls::{KeptClipboard, answer_the_core, show_without_focus};
#[cfg(target_os = "macos")]
use crate::window_crashes::page_ended;
use crate::window_crashes::watch;
use crate::window_files::tell_paths;
use crate::window_menu;
use crate::window_messages::Happened;
use crate::window_panes::{self, BROWSER_FOLDER, WindowPanes};
#[cfg(windows)]
use crate::window_rest::rest_while_minimized;

/// `productName` in `tauri.conf.json` has no space, because it names the installed app's folder.
const TITLE: &str = "Kangentic Port";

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
struct Asked {
    name: String,
    params: String,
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
        Ok(Asked { name, params }) => {
            if let Some(answer) =
                answer_for_window(&invoke.message.webview_ref().window_ref(), &name, &params)
            {
                match answer {
                    Ok(json) => invoke.resolver.resolve(json),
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
                    .map_err(|failure| InvokeError::from(refusal(&failure)))
            });
        }
        Err(why) => invoke.resolver.reject(refusal(&Failure::new("TypeError", why))),
    }
}

#[tauri::command]
fn core_follow(topic: String, updates: Channel<String>, page: WebviewWindow, pages: Asks<'_>) -> u32 {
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

#[tauri::command]
fn terminal_drawn(number: u32, page: WebviewWindow, pages: Asks<'_>) {
    if let Some(behind) = pages.behind(page.label()) {
        behind.terminals().drawn(number);
    }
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

/// Opens the window and stays until it is closed. The core goes on after that. One that is `minimized` never shows.
pub fn open(guard: &RunGuard, shows: &Shows, unfocused: bool, minimized: bool) -> Result<ExitCode, AppError> {
    start_threads().map_err(AppError::io("the window cannot start its threads"))?;
    // A script that names the data folder shares the screen with a person at the keyboard.
    let unfocused = unfocused || minimized || named_data_dir().is_some();
    // The original takes no lock in its tests and its previews. Here a script starts more than one window.
    let is_alone = matches!(shows, Shows::Inside | Shows::Server(_)) && !unfocused && !is_test();
    let _only = if is_alone {
        match tauri::async_runtime::block_on(only_window::start(guard)) {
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
    open_and_stay(guard, shows, (unfocused, minimized), None)
}

/// The same for a preview. Its core ends with the window, because nothing would ask it again.
pub fn open_preview(guard: &RunGuard, preview: &PreviewWindow) -> Result<ExitCode, AppError> {
    start_threads().map_err(AppError::io("the window cannot start its threads"))?;
    let shows = Shows::Server(preview.server);
    // Behind everything else is the taskbar.
    let in_background = preview.opens_in_background();
    let closed = open_and_stay(guard, &shows, (in_background, in_background), Some(preview));
    // How the window ended is what counts. The supervisor asks a core that still runs once more.
    if let Err(error) = tauri::async_runtime::block_on(stop_core(guard)) {
        eprintln!("kangentic-app: the core may still run: {error}");
    }
    closed
}

fn open_and_stay(
    guard: &RunGuard,
    shows: &Shows,
    (unfocused, minimized): (bool, bool),
    preview: Option<&PreviewWindow>,
) -> Result<ExitCode, AppError> {
    let mut context = tauri::generate_context!();
    if matches!(shows, Shows::Inside) {
        unpack_early(&mut context);
    }
    let core = match shows {
        Shows::Pages(_) | Shows::Nothing => None,
        Shows::Inside | Shows::Server(_) => {
            let this = || original_program().map_err(AppError::io("cannot tell where this program is"));
            let (program, launch) = match preview {
                Some(preview) => (preview.program.clone(), preview.launch.clone()),
                None => (this()?, Vec::new()),
            };
            Some(NewestCore::of(program, guard, launch)?)
        }
    };
    let core = Arc::new(core);
    let runtime = tauri::async_runtime::handle();
    let look_in = guard.clone();
    // The window opens while the core starts.
    let find = move |replace| {
        let (guard, core) = (look_in.clone(), Arc::clone(&core));
        async move {
            let (of_guard, of_core) = (guard.clone(), Arc::clone(&core));
            // A newer program is copied first, which is 200 MB.
            let program = tauri::async_runtime::spawn_blocking(move || {
                let core = (*of_core).as_ref();
                let core = core.ok_or_else(|| AppError::Core("this page has no core".to_owned()))?;
                core.program(&of_guard, replace)
            });
            let found = find_core(&guard, &program.await??, replace).await?;
            if let Some(core) = &*core {
                core.has_run.store(true, Ordering::Relaxed);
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
    let pages = Arc::new(Pages::new(Arc::new(Behind::new(core, runtime, guard.clone()))));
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
        window_panes::pane_place,
        window_menu::system_menu,
        last_word::window_left
    ];
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(move |webview| page_ended(webview, &of_crashes));
    let app = builder
        .manage(Arc::clone(&pages))
        .manage(KeptClipboard::default())
        .invoke_handler(move |invoke| {
            if invoke.message.command() == "core_request" {
                request(&asks, invoke);
                return true;
            }
            others(invoke)
        })
        .build(context)?;
    mark("tauri-ready");
    show(
        &app,
        &pages,
        guard,
        shows,
        (unfocused, minimized),
        preview.is_some(),
    )?;
    mark("browser-ready");
    let code = app.run_return(|_, _| {});
    if preview.is_some() {
        // The core is asked to end next, and this would start another in its place.
        pages.main.core.end();
    }
    Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from))
}

fn show(
    app: &App,
    pages: &Arc<Pages>,
    guard: &RunGuard,
    shows: &Shows,
    (unfocused, minimized): (bool, bool),
    is_preview: bool,
) -> Result<(), AppError> {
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
        .permission("allow-pane-place")
        .permission("allow-system-menu")
        .permission("allow-window-left");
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
    let browser =
        folder_in(guard, BROWSER_FOLDER).map_err(AppError::io("cannot use the browser's folder"))?;
    let app_id = if Place::find()?.checkout.is_some() {
        DEV_PROCESS_APP_ID
    } else {
        APP_ID
    };
    #[cfg(windows)]
    if let Err(error) = crate::taskbar::name_process(app_id) {
        eprintln!("kangentic-app: the taskbar does not know the program by its name: {error}");
    }
    let has_core = matches!(shows, Shows::Inside | Shows::Server(_));
    // Read here, because the window opens before there is a core.
    let settings = fs::read_to_string(guard.data_dir().join("config.json")).ok();
    let settings = settings.as_deref();
    #[cfg(windows)]
    let app_browser = {
        let arguments = browser_arguments(draws_without_graphics_card(settings));
        AppBrowser::start(&browser, &arguments).map_err(|error| {
            AppError::io("cannot start the browser that draws the app")(io::Error::other(error))
        })?
    };
    let opening = pages.open_like(Opening {
        address,
        browser,
        #[cfg(windows)]
        app_browser,
        unfocused,
        until_restored: is_preview,
    });
    let displays = as_displays(&desks(app.handle())?);
    let saved = saved_window_bounds(settings, &displays);
    let (dark, light) = (
        window_background_color(settings, true),
        window_background_color(settings, false),
    );
    let mut arguments = vec![locale_argument(guard)];
    if is_preview {
        arguments.push(preview::EPHEMERAL_ARGUMENT.to_owned());
    }
    let answers = Once::new();
    let of_loads = Arc::clone(pages);
    let window = opening
        .window(app, MAIN, &arguments)
        .map_err(|error| AppError::io("cannot open the window")(io::Error::other(error)))?
        .title(TITLE)
        .background_color(color(dark))
        .on_page_load(move |window, page| match page.event() {
            PageLoadEvent::Started => {
                of_loads.main.forget_page();
                // The first page is no news.
                if answers.is_completed() {
                    of_loads.say_happened(None, Happened::StartedLoading);
                }
            }
            // The core can ask before that too, and is answered now. So the page starts with nothing beside it.
            PageLoadEvent::Finished if has_core => {
                answers.call_once(|| answer_the_core(&window, &of_loads, app_id));
            }
            PageLoadEvent::Finished => {}
        })
        .inner_size(1400.0, 900.0)
        .min_inner_size(964.0, 600.0)
        .focused(!unfocused)
        // A script's window stays small, as the original's is in its tests. Never saved, it opens maximized.
        .maximized(!unfocused && !is_test() && saved.is_none())
        .visible(saved.is_none() && !minimized)
        .build()?;
    if light != dark && window.theme()? == Theme::Light {
        window.set_background_color(Some(color(light)))?;
    }
    if let Some(saved) = saved {
        put_at(&window, place(saved.bounds))?;
        let maximize = saved.maximized && !unfocused && !is_test();
        if minimized {
            // Shown below.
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
    if is_preview {
        let of_core = Arc::clone(pages);
        preview::hear_the_supervisor(&window, move || of_core.main.core.renew());
    }
    let (others, handle) = (Arc::clone(pages), app.handle().clone());
    window.on_window_event(move |event| {
        // Once more when it is gone, because one can have opened while the page said its last word.
        if matches!(event, WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed) {
            others.destroy_beside(&handle);
        }
    });
    wait_for_last_word(&window);
    if has_core {
        pages.handles.keep(None, &window);
        // There is one main window, so this is the first time.
        let _ = pages.panes.set(WindowPanes::new(app.handle(), pages, opening));
        #[cfg(windows)]
        remove_deleted_profiles(&opening.app_browser);
        watch(&window, None, pages)?;
        #[cfg(windows)]
        rest_while_minimized(&window);
        tell_paths(&window)?;
    }
    Ok(())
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
        CoreProgram::of(newest, guard, launch.to_owned()).map_err(AppError::io("cannot prepare the core"))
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

/// `resolveGraphicsMode()`, as far as the settings say it. A graphics process that crashes ends the window at most, and
/// never the core. So there is no last run that it ended.
#[cfg(windows)]
fn draws_without_graphics_card(settings: Option<&str>) -> bool {
    let settings = settings.and_then(|settings| serde_json::from_str(settings).ok());
    resolve_graphics_mode(is_test(), &settings.unwrap_or_default(), || None, None).software
}
