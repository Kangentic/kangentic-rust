//! The browser behind the panes: one WebView2 environment, and the profiles in it.

use std::cell::Cell;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::rc::Rc;
use std::sync::Arc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BrowserProcessExitedEventHandler, ClearBrowsingDataCompletedHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
};
use windows::Win32::Foundation::{E_POINTER, HWND};
use windows::core::{HSTRING, Interface, PCWSTR};

use super::{Home, LIVE, ProfileHold, next_id, process_kind, window};
use crate::turns::BrowserUse;
use crate::{PaneError, PaneProcess, ProfileName, ReplyTo, WindowThread};

/// What wry turns off for the app's own screen: the menu that pops up over selected text, the toolbar over
/// a PDF, and SmartScreen, which would send every address to Microsoft.
///
/// A page never hears that the system asks for less motion. The original gives its whole browser that switch.
const BROWSER_ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --force-prefers-no-reduced-motion";

pub(super) type BrowserWaiter = Box<dyn FnOnce(Result<Browser, PaneError>)>;

/// A browser that runs. `generation` tells it from the one that replaces it after a crash.
#[derive(Clone)]
pub(super) struct Browser {
    system: u64,
    pub(super) environment: ICoreWebView2Environment10,
    pub(super) generation: u64,
}

pub(super) enum BrowserSlot {
    /// `generation` tells the start from a later one, when the panes are shut down in between.
    Starting {
        generation: u64,
        waiters: Vec<BrowserWaiter>,
    },
    Running(Browser),
}

/// An answer that can come from a call or from its callback, whichever happens. The first one counts.
pub(super) struct SharedReply<T>(Rc<Cell<Option<ReplyTo<T>>>>);

impl<T> SharedReply<T> {
    pub(super) fn new(to: ReplyTo<T>) -> Self {
        Self(Rc::new(Cell::new(Some(to))))
    }

    pub(super) fn send(&self, answer: Result<T, PaneError>) {
        if let Some(to) = self.0.take() {
            to.send(answer);
        }
    }
}

impl<T> Clone for SharedReply<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

/// Run `then` with the browser of `system`, starting it when it does not run.
pub(super) fn with_browser(
    system: u64,
    home: &Home,
    thread: &Arc<dyn WindowThread>,
    then: BrowserWaiter,
) {
    enum Next {
        Use(Browser, BrowserWaiter),
        Start(u64),
        Wait,
    }
    let next = LIVE.with(|live| match live.browsers.borrow_mut().entry(system) {
        Entry::Occupied(mut slot) => match slot.get_mut() {
            BrowserSlot::Running(browser) => Next::Use(browser.clone(), then),
            BrowserSlot::Starting { waiters, .. } => {
                waiters.push(then);
                Next::Wait
            }
        },
        Entry::Vacant(slot) => {
            let generation = next_id();
            slot.insert(BrowserSlot::Starting {
                generation,
                waiters: vec![then],
            });
            Next::Start(generation)
        }
    });
    match next {
        Next::Use(browser, then) => then(Ok(browser)),
        Next::Wait => {}
        Next::Start(generation) => {
            let (home, thread) = (home.clone(), Arc::clone(thread));
            let start = move || {
                if !is_starting(system, generation) {
                    return;
                }
                if let Err(error) = start_browser(system, generation, &home, thread) {
                    browser_started(system, generation, Err(error));
                }
            };
            LIVE.with(|live| live.uses.before_start(system, Box::new(start)));
        }
    }
}

/// Whether this start is still wanted. The panes can be shut down in between, and a slot is then a later
/// start's.
fn is_starting(system: u64, generation: u64) -> bool {
    LIVE.with(|live| {
        matches!(live.browsers.borrow().get(&system),
            Some(BrowserSlot::Starting { generation: started, .. }) if *started == generation)
    })
}

/// What the panes need of their browser, whichever it is. Call it before anything else holds the options.
pub(super) fn privacy(options: &CoreWebView2EnvironmentOptions) {
    // SAFETY: the caller made these options, and nothing reads them yet.
    unsafe {
        // A crash report would leave this computer with a copy of the page's memory.
        options.set_is_custom_crash_reporting_enabled(true);
        // The original's browser blocks no trackers, and blocking breaks some sign-ins.
        options.set_enable_tracking_prevention(false);
    }
}

fn start_browser(
    system: u64,
    generation: u64,
    home: &Home,
    thread: Arc<dyn WindowThread>,
) -> Result<(), PaneError> {
    if home.is_of_the_app {
        let environment = LIVE.with(|live| live.app.borrow().clone());
        let environment = environment.ok_or(PaneError::Unavailable)?;
        listen_for_end(&environment, thread)?;
        browser_started(system, generation, Ok(environment));
        return Ok(());
    }
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: nothing else holds `options` yet, which is what this setter asks for.
    unsafe { options.set_additional_browser_arguments(BROWSER_ARGUMENTS.to_owned()) };
    privacy(&options);
    let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |code, environment| {
            let environment = code
                .and_then(|()| environment.ok_or_else(|| E_POINTER.into()))
                .and_then(|environment| environment.cast::<ICoreWebView2Environment10>())
                .and_then(|environment| {
                    listen_for_end(&environment, Arc::clone(&thread))?;
                    Ok(environment)
                });
            browser_started(system, generation, environment.map_err(PaneError::from));
            Ok(())
        },
    ));
    // SAFETY: every argument outlives the call, and WebView2 keeps its own reference to the handler. The
    // handler runs on this thread.
    unsafe {
        webview2_com::Microsoft::Web::WebView2::Win32::CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(home.data_dir.as_path()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &made,
        )
    }?;
    Ok(())
}

fn browser_started(
    system: u64,
    generation: u64,
    environment: Result<ICoreWebView2Environment10, PaneError>,
) {
    let browser = environment.map(|environment| Browser {
        system,
        environment,
        generation,
    });
    if !is_starting(system, generation) {
        return;
    }
    let slot = LIVE.with(|live| {
        let mut browsers = live.browsers.borrow_mut();
        let slot = browsers.remove(&system);
        if let Ok(browser) = &browser {
            browsers.insert(system, BrowserSlot::Running(browser.clone()));
        }
        slot
    });
    if let Some(BrowserSlot::Starting { waiters, .. }) = slot {
        for then in waiters {
            then(browser.clone());
        }
    }
}

/// Forget a browser that ended, so the next pane starts another. Every pane of the old one reports the
/// end, some after a new browser runs, so only the one that ended is forgotten.
pub(super) fn forget_browser(system: u64, generation: u64) {
    let ended = LIVE.with(|live| {
        let mut browsers = live.browsers.borrow_mut();
        let has_ended =
            matches!(browsers.get(&system), Some(BrowserSlot::Running(browser)) if browser.generation == generation);
        has_ended.then(|| browsers.remove(&system))
    });
    drop(ended);
}

/// Whether new panes of `system` still go to this browser.
pub(super) fn is_current(system: u64, generation: u64) -> bool {
    LIVE.with(|live| {
        matches!(live.browsers.borrow().get(&system),
            Some(BrowserSlot::Running(browser)) if browser.generation == generation)
    })
}

/// Whether new pages of `system` go to a browser that starts or runs now. The slot of a browser whose last
/// page closed stays, and its next page starts another process.
pub(super) fn is_running(system: u64) -> bool {
    LIVE.with(|live| match live.browsers.borrow().get(&system) {
        Some(BrowserSlot::Starting { .. }) => true,
        Some(BrowserSlot::Running(_)) => live.uses.has_any(system),
        None => false,
    })
}

/// Let go of the browser of `system`, whose panes are closed, and answer when its process has ended. The browser of
/// the app goes on, so there it is when no page is on its way any more.
pub(super) fn end_browser(system: u64, is_of_the_app: bool, to: ReplyTo<()>) {
    if is_of_the_app {
        return LIVE.with(|live| {
            live.uses
                .after_making(system, Box::new(move || to.send(Ok(()))));
        });
    }
    let released = LIVE.with(|live| live.browsers.borrow_mut().remove(&system));
    drop(released);
    LIVE.with(|live| {
        live.uses
            .after_end(system, Box::new(move || to.send(Ok(()))));
    });
}

/// A page that is being made, until this is dropped.
///
/// Its browser process counts as used from then on until it ends. The environment is what reports that
/// end, so it is kept as long. WebView2's own list of processes is empty while a browser is still ending.
struct PageBeingMade {
    id: BrowserUse,
    browser: Browser,
}

impl PageBeingMade {
    fn new(browser: Browser) -> Self {
        let id = BrowserUse::Making(next_id());
        LIVE.with(|live| {
            live.uses
                .start(id, browser.system, browser.environment.clone());
        });
        Self { id, browser }
    }

    fn made(&self, controller: &ICoreWebView2Controller) -> windows::core::Result<()> {
        let mut process = 0;
        // SAFETY: this is the page's thread, and `process` outlives the call.
        unsafe { controller.CoreWebView2()?.BrowserProcessId(&mut process) }?;
        let environment = self.browser.environment.clone();
        LIVE.with(|live| {
            live.uses.made(
                self.id,
                BrowserUse::Process(process),
                self.browser.system,
                environment,
            );
        });
        Ok(())
    }
}

impl Drop for PageBeingMade {
    fn drop(&mut self) {
        LIVE.with(|live| live.uses.end(self.id));
    }
}

/// Hear of every process of this environment that ends, whether it crashed or its last page closed.
fn listen_for_end(
    environment: &ICoreWebView2Environment10,
    thread: Arc<dyn WindowThread>,
) -> windows::core::Result<()> {
    let exited = BrowserProcessExitedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut id = 0;
        // SAFETY: the arguments are alive until this returns, and `id` outlives the call.
        unsafe { args.BrowserProcessId(&mut id) }?;
        // In a turn of its own, because it can let go of the environment that is calling.
        thread.run(Box::new(move || {
            LIVE.with(|live| live.uses.end(BrowserUse::Process(id)));
        }));
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: this is the environment's thread, and WebView2 keeps its own reference to the handler.
    unsafe { environment.add_BrowserProcessExited(&exited, &mut token) }
}

/// Create a page of `profile` in `host`. `then` runs only when this answers `Ok`.
pub(super) fn create_controller(
    browser: &Browser,
    host: HWND,
    profile: &ProfileName,
    then: impl FnOnce(Result<ICoreWebView2Controller, PaneError>) + 'static,
) -> Result<(), PaneError> {
    let page = PageBeingMade::new(browser.clone());
    let made =
        CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, controller| {
            let controller = code.and_then(|()| controller.ok_or_else(|| E_POINTER.into()));
            if let Ok(controller) = &controller {
                // A page whose browser is gone already says so to whoever uses it next.
                let _ = page.made(controller);
            }
            drop(page);
            then(controller.map_err(PaneError::from));
            Ok(())
        }));
    // SAFETY: every argument outlives the call, `host` is a live window of this thread, and WebView2 keeps
    // its own reference to the handler. The handler runs on this thread.
    unsafe {
        let options = browser.environment.CreateCoreWebView2ControllerOptions()?;
        options.SetProfileName(&HSTRING::from(profile.as_str()))?;
        browser
            .environment
            .CreateCoreWebView2ControllerWithOptions(host, &options, &made)
    }?;
    Ok(())
}

/// What to clear from a profile.
#[derive(Clone, Copy)]
pub(super) enum ProfileData {
    /// What the pages keep, and the cache.
    Site,
    /// History, permissions and the rest too.
    All,
}

impl ProfileData {
    fn kinds(self) -> COREWEBVIEW2_BROWSING_DATA_KINDS {
        match self {
            Self::Site => COREWEBVIEW2_BROWSING_DATA_KINDS(
                COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS.0
                    | COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0,
            ),
            Self::All => COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_PROFILE,
        }
    }
}

/// Clear a profile through a page of it that is never shown, because WebView2 only reaches a profile
/// through a page.
///
/// WebView2 can delete a profile too, and is not asked to: it then mostly refuses the name for the rest of
/// the app's run, even after the browser has ended and the folder is gone.
///
/// A delete holds the profile until this is done, and its folder is noted before it answers.
pub(super) fn clear_profile(
    browser: &Browser,
    profile: &ProfileName,
    data: ProfileData,
    hold: Option<ProfileHold>,
    to: ReplyTo<()>,
) {
    let host = match window::create_offscreen() {
        Ok(host) => host,
        Err(error) => return to.send(Err(error)),
    };
    let reply = SharedReply::new(to);
    let from_page = reply.clone();
    let asked = create_controller(browser, host, profile, move |controller| {
        let controller = match controller {
            Ok(controller) => controller,
            Err(error) => {
                window::destroy(host);
                return from_page.send(Err(error));
            }
        };
        let page = HiddenPage {
            controller,
            host,
            hold,
        };
        if let Err(error) = page.clear(data, from_page.clone()) {
            from_page.send(Err(error));
        }
    });
    if let Err(error) = asked {
        window::destroy(host);
        reply.send(Err(error));
    }
}

/// Closed when dropped.
struct HiddenPage {
    controller: ICoreWebView2Controller,
    host: HWND,
    hold: Option<ProfileHold>,
}

impl HiddenPage {
    fn profile(&self) -> windows::core::Result<ICoreWebView2Profile> {
        // SAFETY: the page is open, and this is its thread.
        unsafe {
            self.controller
                .CoreWebView2()?
                .cast::<ICoreWebView2_13>()?
                .Profile()
        }
    }

    /// Answers `reply` when the browser is done. The page stays open until then.
    fn clear(self, data: ProfileData, reply: SharedReply<()>) -> Result<(), PaneError> {
        let profile = self.profile()?.cast::<ICoreWebView2Profile2>()?;
        let done = ClearBrowsingDataCompletedHandler::create(Box::new(move |code| {
            let cleared = code.map_err(PaneError::from);
            let answer =
                cleared.and_then(|()| self.hold.as_ref().map_or(Ok(()), ProfileHold::note));
            drop(self);
            reply.send(answer);
            Ok(())
        }));
        // SAFETY: the profile's page is open until the handler runs, on this thread.
        unsafe { profile.ClearBrowsingData(data.kinds(), &done) }?;
        Ok(())
    }
}

impl Drop for HiddenPage {
    fn drop(&mut self) {
        // SAFETY: this is the page's thread. A page that is already closed answers an error that needs
        // nothing done.
        let _ = unsafe { self.controller.Close() };
        window::destroy(self.host);
    }
}

pub(super) fn processes(system: u64) -> Result<Vec<PaneProcess>, PaneError> {
    let environment = LIVE.with(|live| match live.browsers.borrow().get(&system) {
        Some(BrowserSlot::Running(browser)) => Some(browser.environment.clone()),
        _ => None,
    });
    let Some(environment) = environment else {
        return Ok(Vec::new());
    };
    // SAFETY: this is the environment's thread, and every out argument is a local that outlives its call.
    unsafe {
        let infos = environment
            .cast::<ICoreWebView2Environment8>()?
            .GetProcessInfos()?;
        let mut count = 0;
        infos.Count(&mut count)?;
        (0..count)
            .map(|index| {
                let info = infos.GetValueAtIndex(index)?;
                let (mut id, mut kind) = (0, COREWEBVIEW2_PROCESS_KIND::default());
                info.ProcessId(&mut id)?;
                info.Kind(&mut kind)?;
                Ok(PaneProcess {
                    id: id.cast_unsigned(),
                    kind: process_kind(kind),
                })
            })
            .collect()
    }
}

pub(super) type BrowserSlots = HashMap<u64, BrowserSlot>;
