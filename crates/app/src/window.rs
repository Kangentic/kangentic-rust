//! The window, and the three commands its page has.

use std::io;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

use kangentic_core_link::Failure;
use kangentic_run_guard::RunGuard;
use tauri::ipc::{CapabilityBuilder, Channel};
use tauri::webview::PageLoadEvent;
use tauri::window::Color;
use tauri::{App, Manager, RunEvent, State, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::core::{CoreByName, WindowCore};
use crate::error::AppError;

const MAIN: &str = "main";

/// Zinc 900, which the original's window has until its page is drawn.
const BACKGROUND: Color = Color(0x18, 0x18, 0x1b, 0xff);

/// What the window shows.
pub enum Shows {
    /// The screens inside the program.
    Inside,
    /// A server on this computer, which live updates come from.
    Server(SocketAddr),
}

/// The core, for the commands.
struct Behind(Arc<dyn CoreByName>);

/// A refused command reaches the page as the text of a `Failure`.
fn refusal(failure: &Failure) -> String {
    serde_json::to_string(failure).unwrap_or_else(|_| failure.message.clone())
}

#[tauri::command]
async fn core_request(name: String, params: String, core: State<'_, Behind>) -> Result<String, String> {
    let answer = core.0.request(&name, &params);
    answer.await.map_err(|failure| refusal(&failure))
}

#[tauri::command]
fn core_follow(topic: String, updates: Channel<String>, core: State<'_, Behind>) -> Result<u32, String> {
    let hear = Box::new(move |update| {
        // Fails only when the page is gone, and then nobody has to hear it.
        let _ = updates.send(update);
    });
    core.0.follow(&topic, hear).map_err(|failure| refusal(&failure))
}

#[tauri::command]
fn core_unfollow(number: u32, core: State<'_, Behind>) {
    core.0.unfollow(number);
}

/// Opens the window and stays until it is closed.
pub fn open(guard: &RunGuard, shows: &Shows, unfocused: bool) -> Result<ExitCode, AppError> {
    let context = tauri::generate_context!();
    let name = context.config().product_name.clone().unwrap_or_default();
    let core = WindowCore::new(&name, guard.data_dir());
    let app = tauri::Builder::default()
        .manage(Behind(core.clone()))
        .invoke_handler(tauri::generate_handler![core_request, core_follow, core_unfollow])
        .build(context)?;
    show(&app, core.clone(), guard, shows, unfocused)?;
    let code = app.run_return(move |_, event| {
        if let RunEvent::WindowEvent {
            event: WindowEvent::Focused(now),
            ..
        } = event
        {
            core.set_in_front(now);
        }
    });
    Ok(u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from))
}

fn show(
    app: &App,
    core: Arc<dyn CoreByName>,
    guard: &RunGuard,
    shows: &Shows,
    unfocused: bool,
) -> Result<(), AppError> {
    let may_ask = CapabilityBuilder::new("screens")
        .window(MAIN)
        .permission("allow-core-request")
        .permission("allow-core-follow")
        .permission("allow-core-unfollow");
    let (address, may_ask, browser) = match shows {
        Shows::Inside => (WebviewUrl::default(), may_ask, "browser"),
        // Only this address, and only in a program that was started for live updates.
        Shows::Server(address) => {
            let url = Url::parse(&format!("http://{address}/"))
                .map_err(|error| AppError::io("the server's address")(io::Error::other(error)))?;
            let may_ask = may_ask.remote(format!("{url}*"));
            (WebviewUrl::External(url), may_ask, "browser-live")
        }
    };
    app.add_capability(may_ask)?;
    // The size and the smallest size of the original's window. Its own title bar belongs to a later task, so
    // this one has the system's.
    let name = app.config().product_name.clone().unwrap_or_default();
    let browser = guard.data_dir().join(browser);
    let window = WebviewWindowBuilder::new(app, MAIN, address)
        .title(name)
        .background_color(BACKGROUND)
        .on_page_load(move |_, page| {
            if page.event() == PageLoadEvent::Started {
                core.unfollow_all();
            }
        })
        .inner_size(1400.0, 900.0)
        .min_inner_size(964.0, 600.0)
        .focused(!unfocused)
        .data_directory(browser.clone());
    // macOS takes a number there, and no folder.
    #[cfg(target_os = "macos")]
    let window = window.data_store_identifier(crate::place::number_of(&browser));
    window.build()?;
    Ok(())
}
