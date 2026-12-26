//! The window, and the commands its page has.

use std::io;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::{Arc, Once, OnceLock};
use std::time::Duration;

use kangentic_app_core::running::APP_ID;
use kangentic_app_core::windows::DEV_PROCESS_APP_ID;
use kangentic_artifact_viewer::bridge::messages::window::FlashFrame;
use kangentic_core_link::{Failure, JoinFrom, Request, Role, SnapshotOf, TerminalId};
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::ipc;
use serde::Deserialize;
use tauri::async_runtime::RuntimeHandle;
use tauri::ipc::{CapabilityBuilder, Channel, Invoke, InvokeBody, InvokeError, InvokeResponseBody};
use tauri::webview::{PageLoadEvent, PermissionKind, PermissionResponse};
use tauri::window::Color;
use tauri::{
    App, Manager, State, Url, UserAttentionType, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window,
};

use crate::bridge::{Bridge, Heard, TRIES};
use crate::core::{CoreProgram, find_core};
use crate::error::AppError;
use crate::last_word::{go_when_read, wait_for_last_word};
use crate::marks::mark;
use crate::messages::AskFirstBoard;
use crate::place::{Place, folder_in, named_data_dir};
use crate::unpacked::unpack_early;
use crate::window_arguments::{locale_argument, script_with};
use crate::window_calls::answer_the_core;

pub const MAIN: &str = "main";

/// `productName` in `tauri.conf.json` has no space, because it names the installed app's folder.
const TITLE: &str = "Kangentic Port";

/// Zinc 900, which the original's window has until its page is drawn.
const BACKGROUND: Color = Color(0x18, 0x18, 0x1b, 0xff);

/// What WebView2 is started with. The first line is what `wry` gives it when it is told nothing.
///
/// - With Skia's newer way to draw, the first board waits some 150 ms until its shaders are compiled. The older way
///   draws on the graphics card too.
/// - The browser looks for parts of itself to update, and for news from its maker, while the page is waiting for it.
///
/// A second web view with the same data folder has to have the same ones, or WebView2 refuses it.
const BROWSER_ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --autoplay-policy=no-user-gesture-required \
    --disable-skia-graphite \
    --disable-component-update --disable-background-networking";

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

/// How often the window looks for the process that holds the terminals, once a terminal is shown.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// What the page speaks to. A keystroke and its echo go to the terminals and never through the core.
struct Behind {
    core: Bridge,
    /// Made for the first terminal that is shown.
    terminals: OnceLock<Bridge>,
    pub runtime: RuntimeHandle,
    guard: RunGuard,
}

impl Behind {
    /// The core starts that process, and starts it again. So the window only waits for it.
    fn terminals(&self) -> &Bridge {
        self.terminals.get_or_init(|| {
            let guard = self.guard.clone();
            Bridge::start(self.runtime.inner().clone(), None, move |_| {
                let guard = guard.clone();
                async move {
                    loop {
                        if let Ok(window) =
                            kangentic_core_link::Window::connect(&guard, Role::Terminals).await
                        {
                            return Ok(window);
                        }
                        tokio::time::sleep(LOOK_AGAIN).await;
                    }
                }
            })
        })
    }

    fn forget_page(&self) {
        self.core.forget_page();
        if let Some(terminals) = self.terminals.get() {
            terminals.forget_page();
        }
    }
}

type Asks<'a> = State<'a, Arc<Behind>>;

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
fn request(behind: &Behind, invoke: Invoke) {
    let asked = match invoke.message.payload() {
        InvokeBody::Json(json) => Asked::deserialize(json).map_err(|error| error.to_string()),
        InvokeBody::Raw(_) => Err("core_request takes JSON".to_owned()),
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
fn core_follow(topic: String, updates: Channel<String>, behind: Asks<'_>) -> u32 {
    let hear = Box::new(move |update| {
        // Fails only when the page is gone, and then nobody has to hear it.
        let _ = updates.send(update);
    });
    behind.core.follow(topic, hear)
}

#[tauri::command]
fn core_unfollow(number: u32, behind: Asks<'_>) {
    behind.core.unfollow(number);
}

/// Output comes as bytes, and everything else as a word. Without an offset it starts at the oldest byte held.
#[tauri::command]
fn terminal_join(
    terminal: TerminalId,
    offset: Option<u64>,
    updates: Channel<InvokeResponseBody>,
    behind: Asks<'_>,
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
    behind.terminals().join(terminal, from, hear)
}

#[tauri::command]
fn terminal_drawn(number: u32, behind: Asks<'_>) {
    behind.terminals().drawn(number);
}

#[tauri::command]
fn terminal_type(number: u32, text: String, behind: Asks<'_>) {
    behind.terminals().type_text(number, text);
}

#[tauri::command]
fn terminal_leave(number: u32, behind: Asks<'_>) {
    behind.terminals().leave(number);
}

/// The original's `window:close`.
#[tauri::command]
fn window_close(window: WebviewWindow) -> Result<(), String> {
    window.close().map_err(|error| error.to_string())
}

/// The page has sent its last messages. `last_word.rs` has the page ask this.
#[tauri::command]
fn window_left(window: WebviewWindow, behind: Asks<'_>) {
    go_when_read(window, &behind.core);
}

/// Opens the window and stays until it is closed. The core goes on after that.
pub fn open(guard: &RunGuard, shows: &Shows, unfocused: bool) -> Result<ExitCode, AppError> {
    let mut context = tauri::generate_context!();
    if matches!(shows, Shows::Inside) {
        unpack_early(&mut context);
    }
    let core = match shows {
        Shows::Pages(_) | Shows::Nothing => None,
        Shows::Inside | Shows::Server(_) => {
            let core = CoreProgram::of_this_program(guard);
            Some(core.map_err(AppError::io("cannot prepare the core"))?)
        }
    };
    let runtime = tauri::async_runtime::handle();
    let look_in = guard.clone();
    // The window opens while the core starts.
    let core = Bridge::start(runtime.inner().clone(), Some(TRIES), move |replace| {
        let (guard, core) = (look_in.clone(), core.clone());
        async move {
            match core {
                Some(core) => find_core(&guard, &core, replace).await,
                None => Err(AppError::Core("this page has no core".to_owned())),
            }
        }
    });
    if matches!(shows, Shows::Inside | Shows::Server(_)) {
        // The core has this ready while the browser still starts.
        core.ask_ahead(AskFirstBoard::NAME.to_owned(), "{}".to_owned());
    }
    let behind = Arc::new(Behind {
        core,
        terminals: OnceLock::new(),
        runtime,
        guard: guard.clone(),
    });
    let asks = Arc::clone(&behind);
    let others: fn(Invoke) -> bool = tauri::generate_handler![
        core_follow,
        core_unfollow,
        terminal_join,
        terminal_drawn,
        terminal_type,
        terminal_leave,
        window_close,
        window_left
    ];
    let app = tauri::Builder::default()
        .manage(Arc::clone(&behind))
        .invoke_handler(move |invoke| {
            if invoke.message.command() == "core_request" {
                request(&asks, invoke);
                return true;
            }
            others(invoke)
        })
        .build(context)?;
    mark("tauri-ready");
    // A script that names the data folder shares the screen with a person at the keyboard.
    let unfocused = unfocused || named_data_dir().is_some();
    show(&app, behind, guard, shows, unfocused)?;
    mark("browser-ready");
    let code = app.run_return(|_, _| {});
    Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from))
}

fn show(
    app: &App,
    behind: Arc<Behind>,
    guard: &RunGuard,
    shows: &Shows,
    unfocused: bool,
) -> Result<(), AppError> {
    let may_ask = CapabilityBuilder::new("screens")
        .window(MAIN)
        .permission("allow-core-request")
        .permission("allow-core-follow")
        .permission("allow-core-unfollow")
        .permission("allow-terminal-join")
        .permission("allow-terminal-drawn")
        .permission("allow-terminal-type")
        .permission("allow-terminal-leave")
        .permission("allow-window-close")
        .permission("allow-window-left");
    let (address, may_ask, browser) = match shows {
        Shows::Inside => (WebviewUrl::default(), may_ask, "browser"),
        Shows::Nothing => (WebviewUrl::App("empty.html".into()), may_ask, "browser"),
        // Only this address, and only in a program that was started for live updates.
        Shows::Server(address) | Shows::Pages(address) => {
            let url = Url::parse(&format!("http://{address}/"))
                .map_err(|error| AppError::io("the server's address")(io::Error::other(error)))?;
            let may_ask = may_ask.remote(format!("{url}*"));
            (WebviewUrl::External(url), may_ask, "browser-live")
        }
    };
    app.add_capability(may_ask)?;
    // The size and the smallest size of the original's window. The page draws the title bar.
    let browser = folder_in(guard, browser).map_err(AppError::io("cannot use the browser's folder"))?;
    let app_id = if Place::find()?.checkout.is_some() {
        DEV_PROCESS_APP_ID
    } else {
        APP_ID
    };
    let answers = Once::new();
    let has_core = matches!(shows, Shows::Inside | Shows::Server(_));
    let window = WebviewWindowBuilder::new(app, MAIN, address)
        .title(TITLE)
        .background_color(BACKGROUND)
        .initialization_script(script_with(&[locale_argument(guard)]))
        .on_page_load(move |window, page| match page.event() {
            PageLoadEvent::Started => behind.forget_page(),
            // The core can ask before that too, and is answered now. So the page starts with nothing beside it.
            PageLoadEvent::Finished if has_core => {
                answers.call_once(|| answer_the_core(&window, &behind, app_id));
            }
            PageLoadEvent::Finished => {}
        })
        // With Tauri's own handler, a file dropped on Windows never reaches the page.
        .disable_drag_drop_handler()
        // A file dropped where nothing takes it would open in place of the app. Electron never opens one.
        .on_navigation(|url| url.scheme() != "file")
        // The page lists the fonts for the terminal's settings. The browser would ask the person first.
        .on_permission_request(|_, kind| match kind {
            PermissionKind::LocalFonts => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .inner_size(1400.0, 900.0)
        .min_inner_size(964.0, 600.0)
        .focused(!unfocused)
        .additional_browser_args(BROWSER_ARGUMENTS)
        .data_directory(browser.clone());
    #[cfg(not(target_os = "macos"))]
    let window = window.decorations(false);
    // The system keeps its three buttons there, over the page.
    #[cfg(target_os = "macos")]
    let window = window
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(12.0, 12.0));
    // macOS takes a number there, and no folder.
    #[cfg(target_os = "macos")]
    let window = window.data_store_identifier(crate::place::number_of(&browser));
    wait_for_last_word(&window.build()?);
    Ok(())
}
