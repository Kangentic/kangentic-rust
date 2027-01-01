//! The program that holds Chromium: one browser for every pane of the app, and nothing of the app.
//!
//! Chromium's main thread runs its own message loop here. A second thread reads what the app says and hands each
//! message to the main one, and a third writes what the app hears, so a large picture holds up no page.
//! Chromium starts its other processes from this same program, and they return early from [`run`].
//!
//! On macOS there is no such program. The same pages run in the app, on its main thread: see `in_app`. The program is
//! only what Chromium starts its other processes from.

mod asks;
mod client;
#[cfg(target_os = "linux")]
mod driven;
#[cfg(windows)]
mod ground;
#[cfg(target_os = "macos")]
pub(crate) mod in_app;
mod own;
mod page;
mod renderer;
mod system;

use std::ffi::c_void;
#[cfg(not(target_os = "macos"))]
use std::io::{BufReader, Read, Write};
use std::path::Path;
use std::sync::mpsc::Sender;
#[cfg(not(target_os = "macos"))]
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(not(target_os = "macos"))]
use std::thread::{self, JoinHandle};

use cef::*;

use crate::WITHOUT_GRAPHICS_CARD;
use crate::compile_ahead::FirstRenderer;
use crate::link::ToApp;
#[cfg(not(target_os = "macos"))]
use crate::link::{self, ToHelper};

/// The app says this version to agents without asking this program.
const _: () = assert!(
    crate::CHROMIUM[0] == sys::CHROME_VERSION_MAJOR
        && crate::CHROMIUM[1] == sys::CHROME_VERSION_MINOR
        && crate::CHROMIUM[2] == sys::CHROME_VERSION_BUILD
        && crate::CHROMIUM[3] == sys::CHROME_VERSION_PATCH
);

type Work = Box<dyn FnOnce() + Send>;
type Said = (ToApp, Vec<u8>);

static FIRST_RENDERER: FirstRenderer = FirstRenderer::new();

/// What the app hears, in its order. None when nobody listens.
static TO_APP: Mutex<Option<Sender<Said>>> = Mutex::new(None);

/// Say everything from here on to this one, or to nobody.
fn say_to(to_app: Option<Sender<Said>>) {
    *TO_APP.lock().unwrap_or_else(PoisonError::into_inner) = to_app;
}

fn say(message: ToApp) {
    say_with(message, Vec::new());
}

fn say_with(message: ToApp, body: Vec<u8>) {
    if let Some(to_app) = &*TO_APP.lock().unwrap_or_else(PoisonError::into_inner) {
        // A writer that stopped means that the app is gone, and the reader hears that too.
        let _ = to_app.send((message, body));
    }
}

#[cfg(not(target_os = "macos"))]
fn start_writer(mut output: impl Write + Send + 'static) -> JoinHandle<()> {
    let (sender, messages) = channel::<Said>();
    say_to(Some(sender));
    thread::spawn(move || link::write_all(&mut output, messages))
}

#[cfg(not(target_os = "macos"))]
fn stop_writer(writer: JoinHandle<()>) {
    say_to(None);
    // It fails when the writer panicked, and the program ends next either way.
    let _ = writer.join();
}

fn text(value: Option<&CefString>) -> String {
    value.map(ToString::to_string).unwrap_or_default()
}

fn owned(value: &CefStringUserfree) -> String {
    CefString::from(value).to_string()
}

wrap_task! {
    struct UiTask {
        work: Arc<Mutex<Option<Work>>>,
    }

    impl Task {
        fn execute(&self) {
            let work = self.work.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(work) = work {
                work();
            }
        }
    }
}

/// Run something on Chromium's main thread, in a turn of its own.
fn on_ui(work: impl FnOnce() + Send + 'static) {
    let mut task = UiTask::new(Arc::new(Mutex::new(Some(Box::new(work)))));
    post_task(ThreadId::UI, Some(&mut task));
}

fn on_ui_after(milliseconds: i64, work: impl FnOnce() + Send + 'static) {
    let mut task = UiTask::new(Arc::new(Mutex::new(Some(Box::new(work)))));
    post_delayed_task(ThreadId::UI, Some(&mut task), milliseconds);
}

/// Read what the app says until it is gone. Answers a page waits for go straight to it.
#[cfg(not(target_os = "macos"))]
fn read_all(mut input: impl Read) {
    while let Ok(Some((message, body))) = link::read::<ToHelper>(&mut input) {
        match message {
            ToHelper::Answer { ask, answer } => asks::answered(ask, answer),
            ToHelper::File { file, head } => {
                own::file_given(file, head.map(|head| (head, body)));
            }
            message => on_ui(move || page::handle(message, body)),
        }
    }
    own::let_go();
    on_ui(page::quit_alone);
}

/// What to do once Chromium can make pages. Missing in Chromium's other processes.
type Ready = Arc<Mutex<Option<Work>>>;

// `without_graphics_card` is for macOS. Elsewhere Chromium reads the switches on the command line of its program.
wrap_app! {
    struct HelperApp {
        ready: Ready,
        without_graphics_card: bool,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            // The browser process alone. Chromium passes on to the others what they need.
            if let Some(command_line) = command_line && text(process_type).is_empty() {
                set_switches(command_line);
                if self.without_graphics_card {
                    for switch in WITHOUT_GRAPHICS_CARD {
                        command_line.append_switch(Some(&switch.into()));
                    }
                }
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Browsers::new(self.ready.clone()))
        }

        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(renderer::Scripts::new())
        }
    }
}

wrap_browser_process_handler! {
    struct Browsers {
        ready: Ready,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            let ready = self.ready.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(ready) = ready {
                ready();
            }
        }

        /// Only asked where the app turns Chromium's loop, and from any thread.
        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            system::turn_in(delay_ms);
        }

        /// Chromium tells nobody of a process for the graphics that ended, so the app watches each one.
        fn on_before_child_process_launch(&self, command_line: Option<&mut CommandLine>) {
            let Some(line) = command_line else { return };
            match owned(&line.switch_value(Some(&"type".into()))).as_str() {
                "gpu-process" if cfg!(windows) => say(ToApp::GraphicsStarts),
                "renderer" => {
                    // One that a script gave this browser stays. `port-first-functions.mjs` turns the note off with it.
                    if let Some((switch, value)) = FIRST_RENDERER.switch()
                        && line.has_switch(Some(&switch.into())) == 0
                    {
                        line.append_switch_with_value(Some(&switch.into()), Some(&value.into()));
                    }
                }
                _ => {}
            }
        }

        // Another copy on the same data folder. Chromium would open a window of its own for it.
        fn on_already_running_app_relaunch(
            &self,
            _command_line: Option<&mut CommandLine>,
            _current_directory: Option<&CefString>,
        ) -> i32 {
            1
        }
    }
}

/// The switches without a value, on every system.
const SWITCHES: &[&str] = &[
    // Else a page drops clicks and keys until it has drawn once, which takes a second on a busy computer. An
    // agent hears nothing of that.
    "allow-pre-commit-input",
    // Chromium would load a page that failed again and again. Electron does not.
    "disable-auto-reload",
    // Nothing is sent but what a page asks for. The check `quiet` of `chromium_pane_check` holds it.
    "disable-background-networking",
    "disable-breakpad",
    // Chrome's own box for a name and a password. The app shows none.
    "disable-chrome-login-prompt",
    "disable-client-side-phishing-detection",
    "disable-component-update",
    "disable-default-apps",
    "disable-domain-reliability",
    "disable-field-trial-config",
    "disable-sync",
    // Motion never follows the system's wish for less of it, in the app and in its panes, as in the original.
    "force-prefers-no-reduced-motion",
    "metrics-recording-only",
    "no-default-browser-check",
    "no-first-run",
    "no-pings",
    // Without a file behind it, Chromium has no list of models for this computer and asks nobody for one. It asks at each
    // start, whatever `disable-component-update` says. A page hears "unavailable" either way.
    "optimization-guide-manifest-override",
    // A pane the user does not see still runs, so an agent can drive it.
    "disable-background-timer-throttling",
    "disable-backgrounding-occluded-windows",
    "disable-renderer-backgrounding",
];

/// What Chromium does by itself and must not, on every system.
const FEATURES_OFF: &[&str] = &[
    // Asks Google at each start whether the address bar may offer its AI mode. There is no address bar.
    "AimEnabled",
    // Asks Google what the fields of a form are for, and tells it which forms were sent.
    "AutofillServerCommunication",
    // With this one or `RenderDocument`, a page of the same site that waits to load holds back
    // `Runtime.terminateExecution`, so a page that hangs could only leave for another site.
    "BackForwardCache",
    // A page under other windows still draws, so an agent gets pictures of it.
    "CalculateNativeWinOcclusion",
    // Asks the computer's name servers, when it knows them, whether they answer over HTTPS too. Electron does not, so a
    // name is looked up as it was there.
    "DnsOverHttpsUpgrade",
    "GlobalMediaControls",
    "HardwareMediaKeyHandling",
    "MediaRouter",
    // Asks Google for the time.
    "NetworkTimeServiceQuerying",
    "OptimizationHints",
    "RenderDocument",
    // A process that waits for the next site. It starts before the one of the app's page and would take the switch of
    // [`FirstRenderer`]. Without it the app needs less memory at rest. A change to another site in a pane takes some 25 ms longer.
    "SpareRendererForSitePerProcess",
    "Translate",
    // Either of the two loads a model from Google for the offer to translate, with `Translate` off too.
    "TranslateRankerEnforcement",
    "TranslateRankerQuery",
];

fn set_switches(command_line: &CommandLine) {
    for switch in SWITCHES {
        command_line.append_switch(Some(&(*switch).into()));
    }
    // The app's own sounds come without a click too.
    command_line.append_switch_with_value(
        Some(&"autoplay-policy".into()),
        Some(&"no-user-gesture-required".into()),
    );
    command_line.append_switch_with_value(
        Some(&"disable-features".into()),
        Some(&FEATURES_OFF.join(",").as_str().into()),
    );
    #[cfg(target_os = "linux")]
    if driven::has_webgl() {
        command_line.append_switch(Some(&"enable-unsafe-swiftshader".into()));
    }
    for switch in more_switches().lines() {
        let (name, value) = switch.split_once('=').unwrap_or((switch, ""));
        command_line.append_switch_with_value(Some(&name.into()), Some(&value.into()));
    }
    for (switch, value) in system::SWITCHES {
        command_line.append_switch_with_value(Some(&switch.into()), Some(&value.into()));
    }
}

/// What a test asks for beyond our own, one in a line. A browser for users does not listen.
fn more_switches() -> String {
    #[cfg(target_os = "linux")]
    return driven::switches();
    #[cfg(all(windows, feature = "driven"))]
    return std::env::var("KANGENTIC_DRIVEN_SWITCHES").unwrap_or_default();
    #[cfg(not(any(target_os = "linux", all(windows, feature = "driven"))))]
    String::new()
}

/// Where the tests drive the pages from.
fn debugging_port() -> Option<i32> {
    #[cfg(target_os = "linux")]
    return driven::debugging_port();
    // Without a port no test drives this browser.
    #[cfg(all(windows, feature = "driven"))]
    return std::env::var("KANGENTIC_DRIVEN_PORT").ok()?.parse().ok();
    #[cfg(not(any(target_os = "linux", all(windows, feature = "driven"))))]
    None
}

fn settings(data_dir: &Path, is_sandboxed: bool) -> Settings {
    Settings {
        remote_debugging_port: debugging_port().unwrap_or_default(),
        no_sandbox: i32::from(!is_sandboxed),
        root_cache_path: path_text(data_dir),
        // The first profile, which the app's own page has. Without this it would keep nothing.
        // Chromium names its folder itself.
        cache_path: path_text(data_dir),
        cookieable_schemes_exclude_defaults: 1,
        log_severity: LogSeverity::DISABLE,
        // White, as every browser draws a page that sets no color.
        background_color: 0xFFFF_FFFF,
        disable_signal_handlers: 1,
        ..Default::default()
    }
}

fn path_text(path: &Path) -> CefString {
    path.to_string_lossy().as_ref().into()
}

/// Run the browser until the app lets go of it, or do the work of one of Chromium's other processes.
///
/// # Safety
/// `sandbox` is null, or what Chromium's own starter program hands over on Windows. `arguments` are those of this program.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub unsafe fn run(sandbox: *mut c_void, arguments: &args::Args) -> i32 {
    // Chromium's functions answer for the version these bindings were made for.
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let ready = Ready::default();
    let mut app = HelperApp::new(Arc::clone(&ready), false);
    let code = execute_process(
        Some(arguments.as_main_args()),
        Some(&mut app),
        sandbox.cast(),
    );
    if code >= 0 {
        return code;
    }
    let (from_app, to_app) = match system::streams() {
        Ok(streams) => streams,
        Err(_) => return 2,
    };
    let mut from_app = BufReader::new(from_app);
    let data_dir = match link::read::<ToHelper>(&mut from_app) {
        Ok(Some((ToHelper::Start { data_dir }, _))) => data_dir,
        _ => return 2,
    };
    system::hear_panics(&data_dir);
    system::wait_for_the_last(&data_dir);
    *ready.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(move || {
        thread::spawn(move || read_all(from_app));
    }));
    let writer = start_writer(to_app);
    let is_sandboxed = !sandbox.is_null() || system::has_own_sandbox();
    let settings = settings(&data_dir, is_sandboxed);
    let started = initialize(
        Some(arguments.as_main_args()),
        Some(&settings),
        Some(&mut app),
        sandbox.cast(),
    );
    if started != 1 {
        return 3;
    }
    page::set_data_dir(data_dir);
    system::watch_focus();
    run_message_loop();
    page::let_go();
    drop(app);
    shutdown();
    stop_writer(writer);
    0
}

/// Do the work of one of Chromium's other processes. On macOS the browser itself is the app.
///
/// # Safety
/// Nothing is asked of the caller. It is unsafe only to be the same function everywhere.
#[cfg(target_os = "macos")]
#[must_use]
pub unsafe fn run(_sandbox: *mut c_void, _: &args::Args) -> i32 {
    in_app::other_process()
}

/// Where Chromium's starter program enters the DLL. It has set up the sandbox, and hands it over.
#[cfg(windows)]
// SAFETY: no other crate of this program has a function of this name, and the starter calls it with these arguments.
#[unsafe(no_mangle)]
unsafe extern "C" fn RunWinMain(
    _instance: sys::HINSTANCE,
    _command_line: *const u16,
    _command_show: i32,
    sandbox: *mut c_void,
    _version: *const c_void,
) -> i32 {
    // SAFETY: the starter made it for this call.
    unsafe { run(sandbox, &args::Args::new()) }
}

#[cfg(test)]
mod tests {
    use super::{FEATURES_OFF, SWITCHES};

    #[test]
    fn motion_never_follows_the_system() {
        assert!(SWITCHES.contains(&"force-prefers-no-reduced-motion"));
    }

    #[test]
    fn no_spare_process_takes_the_switch_of_the_first_page() {
        assert!(FEATURES_OFF.contains(&"SpareRendererForSitePerProcess"));
    }
}
