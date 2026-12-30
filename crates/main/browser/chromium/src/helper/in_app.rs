//! The same pages with no program around them: on macOS the app holds Chromium itself. `crate::in_app` decides when
//! each of these runs. All of them but [`listen`] and [`hear`] run on the app's main thread.

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;
use std::sync::mpsc::channel;
use std::thread;

use cef::*;

use super::{
    HelperApp, Ready, Said, Work, asks, on_ui, own, page, path_text, say_to, settings, system,
};
use crate::app_side;
use crate::in_app::bundle::{self, Bundle};
use crate::link::{ToApp, ToHelper};

/// Tell this one everything a new browser says, and at last that it ended. On a thread of its own, so a large picture
/// holds up no page.
pub(crate) fn listen(said: Box<dyn Fn(app_side::Said) + Send>) {
    let (sender, messages) = channel::<Said>();
    say_to(Some(sender));
    thread::spawn(move || {
        for (message, body) in messages {
            said(app_side::Said::Message(message, body));
        }
        said(app_side::Said::Ended { exit_code: None });
    });
}

/// Tell the app something of a browser that has no pages.
pub(crate) fn tell_app(message: ToApp) {
    super::say(message);
}

/// The browser ended.
pub(crate) fn hang_up() {
    say_to(None);
}

/// The app says something, on any thread, once Chromium is ready. An answer a page waits for goes straight to it.
pub(crate) fn hear(message: ToHelper, body: Vec<u8>) {
    match message {
        ToHelper::Answer { ask, answer } => asks::answered(ask, answer),
        ToHelper::File { file, head } => {
            own::file_given(file, head.map(|head| (head, body)));
        }
        message => on_ui(move || page::handle(message, body)),
    }
}

fn load(library: &Path) -> Result<(), String> {
    let path = library.to_str().and_then(|path| CString::new(path).ok());
    let path = path.ok_or("the app lies in a folder whose name Chromium cannot read")?;
    // SAFETY: a text is never empty here: `CString` ends with a zero.
    let first = unsafe { &*path.as_ptr() };
    if load_library(Some(first)) != 1 {
        return Err(format!("{} cannot be loaded", library.display()));
    }
    // Chromium's functions answer for the version these bindings were made for.
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    Ok(())
}

/// Load Chromium, which adds its own classes to the app.
pub(crate) fn load_framework(parts: &Bundle) -> Result<(), String> {
    load(&parts.library())
}

/// Start the one Chromium of this process. `when_ready` runs once it can make pages.
pub(crate) fn start(
    parts: &Bundle,
    data_dir: PathBuf,
    without_graphics_card: bool,
    when_ready: Work,
) -> Result<(), String> {
    let ready = Ready::default();
    *ready.lock().unwrap_or_else(PoisonError::into_inner) = Some(when_ready);
    page::set_data_dir(data_dir.clone());
    let settings = Settings {
        external_message_pump: 1,
        framework_dir_path: path_text(&parts.framework),
        main_bundle_path: path_text(&parts.app),
        browser_subprocess_path: path_text(&parts.helper),
        // This is the command line of the app, and none of its words is for Chromium.
        command_line_args_disabled: 1,
        ..settings(&data_dir, true)
    };
    let arguments = args::Args::new();
    let started = initialize(
        Some(arguments.as_main_args()),
        Some(&settings),
        Some(&mut HelperApp::new(ready, without_graphics_card)),
        std::ptr::null_mut(),
    );
    if started != 1 {
        return Err("Chromium did not start".to_owned());
    }
    Ok(())
}

/// One turn of Chromium's loop, and what the app has to hear after it.
pub(crate) fn turn() {
    do_message_loop_work();
    if !page::is_empty() {
        system::tell_focus();
    }
}

/// Close every page.
pub(crate) fn close_all() {
    page::quit();
}

pub(crate) fn has_pages() -> bool {
    !page::is_empty()
}

/// End Chromium for good, with the app.
pub(crate) fn shut_down() {
    page::rest();
    hang_up();
    shutdown();
}

/// What a helper app of the bundle does: the work of one of Chromium's other processes.
pub(super) fn other_process() -> i32 {
    let Ok(program) = std::env::current_exe() else {
        return 2;
    };
    // Looked for first, because the crate's own way ends in a panic.
    let sandboxed = bundle::sandbox_of_helper(&program).is_some_and(|library| library.is_file());
    let (true, Some(library)) = (sandboxed, bundle::library_of_helper(&program)) else {
        return 2;
    };
    let arguments = args::Args::new();
    // Before Chromium loads. It lasts as long as this value.
    let mut sandbox = sandbox::Sandbox::new();
    sandbox.initialize(arguments.as_main_args());
    if load(&library).is_err() {
        return 2;
    }
    let mut app = HelperApp::new(Ready::default(), false);
    execute_process(
        Some(arguments.as_main_args()),
        Some(&mut app),
        std::ptr::null_mut(),
    )
}
