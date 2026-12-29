//! One pane: its window, its page, and the handle the app holds.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use webview2_com::AddScriptToExecuteOnDocumentCreatedCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::{HWND, RECT};
use windows::core::{HSTRING, Interface};

use super::browser::{self, Browser, SharedReply};
use super::protocol_calls::ProtocolCalls;
use super::{Home, LIVE, events, next_id, tint, window};
use crate::deleted;
use crate::geometry::{Rect, holes_in_pane};
use crate::turns::ProfileKey;
use crate::{
    Answer, CdpEvents, Pane, PaneClient, PaneError, PaneEvent, PaneSetup, PaneState, Place,
    PopupOpener, ProfileName, Reply, ReplyTo, Tint, WindowThread, cdp_events, reply,
};

/// A pane's objects, on the window's thread.
pub(super) struct LivePane {
    pub(super) id: u64,
    pub(super) system: u64,
    /// The browser this pane runs in.
    pub(super) generation: u64,
    pub(super) home: Home,
    pub(super) thread: Arc<dyn WindowThread>,
    pub(super) profile: ProfileName,
    host: HWND,
    pub(super) controller: ICoreWebView2Controller,
    pub(super) view: ICoreWebView2,
    pub(super) client: Arc<dyn PaneClient>,
    state: Arc<Mutex<PaneState>>,
    bounds: Cell<Rect>,
    /// Measured from the window's corner, so a cut stays put when the pane moves.
    holes: RefCell<Vec<Rect>>,
    calls: ProtocolCalls,
    /// The navigation that is loading, by WebView2's id.
    pub(super) loading: Cell<Option<u64>>,
    /// The page's downloads that still run. WebView2 stops reporting on one that nobody holds.
    pub(super) downloads: RefCell<HashMap<u64, LiveDownload>>,
}

impl LivePane {
    pub(super) fn belongs_to(&self, system: u64, profile: Option<&ProfileName>) -> bool {
        self.system == system && profile.is_none_or(|profile| *profile == self.profile)
    }

    /// Tell the app, after the state it can read already says so.
    pub(super) fn tell(&self, event: PaneEvent) {
        lock(&self.state).apply(&event);
        self.client.event(event);
    }

    pub(super) fn zoom(&self) -> f64 {
        lock(&self.state).zoom
    }

    /// The page's process ended, and it answers nothing it was asked before.
    pub(super) fn fail_waiting(&self, error: &PaneError) {
        self.calls.fail_waiting(error);
    }

    fn place(&self, bounds: Rect) -> Result<(), PaneError> {
        let before = self.bounds.replace(bounds);
        window::place(self.host, bounds)?;
        if (before.width, before.height) != (bounds.width, bounds.height) {
            self.fill_host()?;
        }
        if !self.holes.borrow().is_empty() {
            self.apply_cut()?;
        }
        Ok(())
    }

    /// Give the page its window's whole size.
    fn fill_host(&self) -> Result<(), PaneError> {
        let bounds = self.bounds.get();
        let inside = RECT {
            left: 0,
            top: 0,
            right: bounds.width,
            bottom: bounds.height,
        };
        // SAFETY: this is the page's thread.
        unsafe { self.controller.SetBounds(inside) }?;
        Ok(())
    }

    fn cut(&self, holes: Vec<Rect>) -> Result<(), PaneError> {
        let before = self.holes.replace(holes);
        if before.is_empty() && self.holes.borrow().is_empty() {
            return Ok(());
        }
        self.apply_cut()
    }

    fn apply_cut(&self) -> Result<(), PaneError> {
        let bounds = self.bounds.get();
        let holes = holes_in_pane(bounds, &self.holes.borrow());
        window::cut(self.host, bounds.width, bounds.height, &holes)
    }

    fn move_to(&self, place: Place) -> Result<(), PaneError> {
        let parent = window::parent(place.window)?;
        self.cut(Vec::new())?;
        window::set_parent(self.host, parent)?;
        self.place(place.bounds)?;
        window::raise(self.host)?;
        self.window_moved()?;
        window::show(self.host, place.is_shown);
        Ok(())
    }

    fn window_moved(&self) -> Result<(), PaneError> {
        // SAFETY: this is the page's thread.
        unsafe { self.controller.NotifyParentWindowPositionChanged() }?;
        Ok(())
    }

    fn focus(&self, reason: COREWEBVIEW2_MOVE_FOCUS_REASON) -> Result<(), PaneError> {
        // SAFETY: this is the page's thread.
        unsafe { self.controller.MoveFocus(reason) }?;
        Ok(())
    }

    fn set_zoom(&self, factor: f64) -> Result<(), PaneError> {
        // SAFETY: this is the page's thread.
        unsafe { self.controller.SetZoomFactor(factor) }?;
        // The browser reports only the zoom the user changes.
        events::zoom_changed(self)?;
        Ok(())
    }

    fn set_muted(&self, is_muted: bool) -> Result<(), PaneError> {
        // SAFETY: this is the page's thread.
        unsafe { self.view.cast::<ICoreWebView2_8>()?.SetIsMuted(is_muted) }?;
        Ok(())
    }

    fn set_user_agent(&self, user_agent: &str) -> Result<(), PaneError> {
        // SAFETY: this is the page's thread, and the text outlives the call.
        unsafe {
            let settings = self.view.Settings()?.cast::<ICoreWebView2Settings2>()?;
            settings.SetUserAgent(&HSTRING::from(user_agent))
        }?;
        Ok(())
    }

    /// Turn off what a browser adds and the original's pane does not have.
    fn apply_settings(&self, shows_dialogs: bool) -> Result<(), PaneError> {
        // SAFETY: this is the page's thread.
        unsafe {
            let settings = self.view.Settings()?;
            // The app answers a page's dialogs (`PaneClient::dialog`), and no box is shown, unless it wants the box.
            settings.SetAreDefaultScriptDialogsEnabled(shows_dialogs)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsBuiltInErrorPageEnabled(false)?;
            // The app has its own keys for reload and zoom, and none for print or find.
            settings
                .cast::<ICoreWebView2Settings3>()?
                .SetAreBrowserAcceleratorKeysEnabled(false)?;
            let saving = settings.cast::<ICoreWebView2Settings4>()?;
            saving.SetIsPasswordAutosaveEnabled(false)?;
            saving.SetIsGeneralAutofillEnabled(false)?;
            settings
                .cast::<ICoreWebView2Settings6>()?
                .SetIsSwipeNavigationEnabled(false)?;
            settings
                .cast::<ICoreWebView2Settings8>()?
                .SetIsReputationCheckingRequired(false)?;
        }
        Ok(())
    }
}

pub(super) fn lock(state: &Mutex<PaneState>) -> MutexGuard<'_, PaneState> {
    // The state is whole after every change, so a panic elsewhere does not make it wrong.
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn live_pane(id: u64) -> Option<Rc<LivePane>> {
    LIVE.with(|live| live.panes.borrow().get(&id).cloned())
}

/// Windows is taking a pane's window away with the window around it.
pub(super) fn host_destroyed(host: HWND) {
    let pane = LIVE.with(|live| {
        live.panes
            .borrow()
            .values()
            .find(|pane| pane.host == host)
            .map(|pane| pane.id)
    });
    if let Some(pane) = pane {
        close(pane, &PaneError::Closed);
    }
}

pub(super) fn close_all(is_closing: impl Fn(&LivePane) -> bool) {
    let closing: Vec<u64> = LIVE.with(|live| {
        let panes = live.panes.borrow();
        panes
            .values()
            .filter(|pane| is_closing(pane))
            .map(|pane| pane.id)
            .collect()
    });
    for pane in closing {
        close(pane, &PaneError::Closed);
    }
}

/// Close a pane and answer everything that waits on it with `error`. Closing it again does nothing.
pub(super) fn close(id: u64, error: &PaneError) {
    // Out of the list first, so `host_destroyed` does not find it when its window goes below.
    let Some(pane) = LIVE.with(|live| live.panes.borrow_mut().remove(&id)) else {
        return;
    };
    // First, so whoever hears an answer below can already read that the pane is closed.
    lock(&pane.state).apply(&PaneEvent::Closed);
    let popups: Vec<HeldPopup> = LIVE.with(|live| {
        let mut popups = live.popups.borrow_mut();
        popups
            .extract_if(|_, popup| popup.opener == id)
            .map(|(_, popup)| popup)
            .collect()
    });
    drop(popups);
    pane.calls.end(error);
    window::release_keyboard(pane.host);
    let downloads: Vec<(PathBuf, bool)> = pane
        .downloads
        .take()
        .into_values()
        .map(LiveDownload::end)
        .collect();
    // A browser that ended has closed the page already, which answers an error that needs nothing
    // done.
    // SAFETY: this is the page's thread.
    let _ = unsafe { pane.controller.Close() };
    window::destroy(pane.host);
    for (path, completed) in downloads {
        pane.tell(PaneEvent::DownloadFinished { path, completed });
    }
    pane.tell(PaneEvent::Closed);
}

pub(super) struct LiveDownload {
    pub(super) operation: ICoreWebView2DownloadOperation,
    pub(super) path: PathBuf,
}

impl LiveDownload {
    /// Cancel it, unless it is complete and only its report is still on the way. It would otherwise go on,
    /// and WebView2 tells nobody how it ends once the page is closed.
    fn end(self) -> (PathBuf, bool) {
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        // SAFETY: this is the page's thread, and `state` outlives the call. A download whose browser is gone
        // answers an error that needs nothing done.
        let is_complete = unsafe { self.operation.State(&mut state) }.is_ok()
            && state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED;
        if !is_complete {
            // A download whose browser is gone needs no cancel.
            // SAFETY: as above.
            let _ = unsafe { self.operation.Cancel() };
        }
        (self.path, is_complete)
    }
}

/// A popup the app has not decided on. Dropped, it lets the page's script go on: with the window it asked
/// for when [`HeldPopup::accept`] worked, and with none otherwise.
pub(super) struct HeldPopup {
    /// The pane whose page asked.
    pub(super) opener: u64,
    pub(super) args: ICoreWebView2NewWindowRequestedEventArgs,
    pub(super) deferral: ICoreWebView2Deferral,
}

impl HeldPopup {
    fn accept(self, view: &ICoreWebView2) -> Result<(), PaneError> {
        // SAFETY: this is the page's thread, and the deferral keeps the arguments alive.
        unsafe { self.args.SetNewWindow(view) }?;
        Ok(())
    }
}

impl Drop for HeldPopup {
    fn drop(&mut self) {
        // SAFETY: this is the page's thread, and the deferral keeps the arguments alive.
        unsafe {
            // A page that is gone answers an error that needs nothing done.
            let _ = self.args.SetHandled(true);
            let _ = self.deferral.Complete();
        }
    }
}

/// The half of a popup request the app holds, on any thread.
pub(super) struct WindowsPopup {
    pub(super) id: u64,
    pub(super) system: u64,
    pub(super) home: Home,
    pub(super) thread: Arc<dyn WindowThread>,
    pub(super) profile: ProfileName,
}

fn take_popup(id: u64) -> Option<HeldPopup> {
    LIVE.with(|live| live.popups.borrow_mut().remove(&id))
}

impl PopupOpener for WindowsPopup {
    fn open(self: Box<Self>, setup: PaneSetup) -> Reply<Arc<dyn Pane>> {
        let (to, answer) = reply();
        let id = self.id;
        let new = NewPane {
            system: self.system,
            home: self.home.clone(),
            thread: Arc::clone(&self.thread),
            profile: self.profile.clone(),
            setup,
        };
        // `self` is dropped after this work is posted, so the refusal below finds the popup taken.
        self.thread.run(Box::new(move || match take_popup(id) {
            Some(popup) => create(new, Some(popup), to),
            None => to.send(Err(PaneError::Closed)),
        }));
        answer
    }
}

impl Drop for WindowsPopup {
    fn drop(&mut self) {
        let id = self.id;
        self.thread.run(Box::new(move || drop(take_popup(id))));
    }
}

pub(super) struct NewPane {
    pub(super) system: u64,
    pub(super) home: Home,
    pub(super) thread: Arc<dyn WindowThread>,
    pub(super) profile: ProfileName,
    pub(super) setup: PaneSetup,
}

/// A pane that is not listed yet, until this is dropped. A delete of its profile or a shut down closes it.
struct PaneBeingMade(u64);

impl PaneBeingMade {
    fn new(key: ProfileKey) -> Self {
        let id = next_id();
        LIVE.with(|live| live.profiles.start_making(id, key));
        Self(id)
    }

    fn is_wanted(&self) -> bool {
        LIVE.with(|live| live.profiles.is_wanted(self.0))
    }
}

impl Drop for PaneBeingMade {
    fn drop(&mut self) {
        LIVE.with(|live| live.profiles.end_making(self.0));
    }
}

/// Create a pane, starting the browser when it does not run. Runs on the window's thread.
pub(super) fn create(new: NewPane, popup: Option<HeldPopup>, to: ReplyTo<Arc<dyn Pane>>) {
    let key = (new.system, new.profile.clone());
    let making = PaneBeingMade::new(key.clone());
    let create = move || {
        if !making.is_wanted() {
            return to.send(Err(PaneError::Closed));
        }
        let (system, home, thread) = (new.system, new.home.clone(), Arc::clone(&new.thread));
        let profile = new.profile.clone();
        let then = move |browser| match browser {
            Ok(browser) => create_in(&browser, new, making, popup, to),
            Err(error) => to.send(Err(error)),
        };
        // Before the profile is made, so no crash in between can cost what it will hold.
        if let Err(error) = deleted::keep(&home.data_dir, &profile) {
            return then(Err(error.into()));
        }
        browser::with_browser(system, &home, &thread, Box::new(then));
    };
    LIVE.with(|live| live.profiles.when_free(&key, Box::new(create)));
}

fn create_in(
    browser: &Browser,
    new: NewPane,
    making: PaneBeingMade,
    popup: Option<HeldPopup>,
    to: ReplyTo<Arc<dyn Pane>>,
) {
    let place = new.setup.place;
    let host = match window::parent(place.window)
        .and_then(|parent| window::create_child(parent, place.bounds))
    {
        Ok(host) => host,
        Err(error) => return to.send(Err(error)),
    };
    let reply = SharedReply::new(to);
    let from_page = reply.clone();
    let (generation, profile) = (browser.generation, new.profile.clone());
    let user_agent = new.setup.user_agent.clone();
    let asked = browser::create_controller(browser, host, &profile, move |controller| {
        let started =
            controller.and_then(|controller| start(new, &making, generation, host, controller));
        // Listed now, or given up.
        drop(making);
        match started {
            Ok((pane, scripts)) => add_scripts(pane.id, scripts, move |added| {
                let ready =
                    added.and_then(|()| finish(pane, popup, user_agent.as_deref(), place.is_shown));
                from_page.send(ready);
            }),
            Err(error) => {
                window::destroy(host);
                from_page.send(Err(error));
            }
        }
    });
    if let Err(error) = asked {
        window::destroy(host);
        reply.send(Err(error));
    }
}

/// Set up a page that was just made, and list it. The handle closes the pane when it is dropped, so every
/// way out from here on cleans up.
fn start(
    new: NewPane,
    making: &PaneBeingMade,
    generation: u64,
    host: HWND,
    controller: ICoreWebView2Controller,
) -> Result<(WindowsPane, Vec<String>), PaneError> {
    if !window::exists(host) {
        // The caller hears of the window. A page that does not close goes with its browser.
        // SAFETY: this is the page's thread. The window around the page went while the page was made.
        let _ = unsafe { controller.Close() };
        return Err(PaneError::BadWindow);
    }
    if !making.is_wanted() || !browser::is_current(new.system, generation) {
        // The caller hears that the pane is closed. A page that does not close goes with its
        // browser.
        // SAFETY: this is the page's thread. The pane was closed, or its browser ended, while the page was
        // made.
        let _ = unsafe { controller.Close() };
        return Err(PaneError::Closed);
    }
    // SAFETY: this is the page's thread.
    let view = unsafe { controller.CoreWebView2() }?;
    let state = Arc::new(Mutex::new(PaneState::default()));
    let live = Rc::new(LivePane {
        id: next_id(),
        system: new.system,
        generation,
        home: new.home,
        thread: Arc::clone(&new.thread),
        profile: new.profile,
        host,
        controller,
        calls: ProtocolCalls::new(view.clone()),
        view,
        client: new.setup.client,
        state: Arc::clone(&state),
        bounds: Cell::new(new.setup.place.bounds),
        holes: RefCell::default(),
        loading: Cell::default(),
        downloads: RefCell::default(),
    });
    LIVE.with(|panes| panes.panes.borrow_mut().insert(live.id, Rc::clone(&live)));
    let pane = WindowsPane {
        id: live.id,
        thread: new.thread,
        state,
    };
    live.fill_host()?;
    // The page was made in a window that is not shown yet, and takes that for being hidden itself. A
    // hidden page is not drawn, loses clicks, and never answers a screenshot.
    // SAFETY: this is the page's thread.
    unsafe { live.controller.SetIsVisible(true) }?;
    live.apply_settings(new.setup.shows_dialogs)?;
    if let Some(user_agent) = &new.setup.user_agent {
        live.set_user_agent(user_agent)?;
    }
    events::listen(&live)?;
    Ok((pane, new.setup.start_scripts))
}

/// Add the scripts one after another, because a popup's page may only be handed over once they are in.
fn add_scripts(
    id: u64,
    mut scripts: Vec<String>,
    then: impl FnOnce(Result<(), PaneError>) + 'static,
) {
    if scripts.is_empty() {
        return then(Ok(()));
    }
    let Some(pane) = live_pane(id) else {
        return then(Err(PaneError::Closed));
    };
    let script = scripts.remove(0);
    let then = Rc::new(Cell::new(Some(then)));
    let from_browser = Rc::clone(&then);
    let added =
        AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |code, _| {
            if let Some(then) = from_browser.take() {
                match code {
                    Ok(()) => add_scripts(id, scripts, then),
                    Err(error) => then(Err(error.into())),
                }
            }
            Ok(())
        }));
    // SAFETY: this is the page's thread, the text outlives the call, and WebView2 keeps its own reference
    // to the handler.
    let asked = unsafe {
        pane.view
            .AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &added)
    };
    // Taken only after a refusal. Otherwise it is the browser's to call.
    if let Err(error) = asked
        && let Some(then) = then.take()
    {
        then(Err(error.into()));
    }
}

fn finish(
    pane: WindowsPane,
    popup: Option<HeldPopup>,
    user_agent: Option<&str>,
    is_shown: bool,
) -> Result<Arc<dyn Pane>, PaneError> {
    let live = live_pane(pane.id).ok_or(PaneError::Closed)?;
    if let Some(popup) = popup {
        popup.accept(&live.view)?;
        // The page that opens now is another one than `start` set up, and forgot this.
        if let Some(user_agent) = user_agent {
            live.set_user_agent(user_agent)?;
        }
    }
    window::raise(live.host)?;
    window::show(live.host, is_shown);
    Ok(Arc::new(pane))
}

/// A command without parameters has an empty object, which the browser wants.
pub(super) fn as_parameters(params: &Value) -> String {
    if params.is_null() {
        "{}".to_owned()
    } else {
        params.to_string()
    }
}

/// The app's handle to a pane, on any thread.
struct WindowsPane {
    id: u64,
    thread: Arc<dyn WindowThread>,
    state: Arc<Mutex<PaneState>>,
}

impl WindowsPane {
    /// Do something to the pane and answer what came of it.
    fn with<T: Send + 'static>(
        &self,
        work: impl FnOnce(&LivePane) -> Result<T, PaneError> + Send + 'static,
    ) -> Reply<T> {
        let (to, answer) = reply();
        let id = self.id;
        self.thread.run(Box::new(move || {
            to.send(
                live_pane(id)
                    .ok_or(PaneError::Closed)
                    .and_then(|pane| work(&pane)),
            );
        }));
        answer
    }

    /// The calls that take nothing and answer nothing.
    fn page(
        &self,
        work: impl FnOnce(&ICoreWebView2) -> windows::core::Result<()> + Send + 'static,
    ) -> Reply<()> {
        self.with(move |pane| Ok(work(&pane.view)?))
    }
}

impl Drop for WindowsPane {
    fn drop(&mut self) {
        let id = self.id;
        self.thread
            .run(Box::new(move || close(id, &PaneError::Closed)));
    }
}

/// WebView2 takes the scroll bars away for a picture past the viewport, and forgets to lay the page out again. No command
/// brings them back, and a style that comes and goes does. The page's own scripts do not hear of a style sheet that stands
/// in no element.
const SCROLL_BARS_BACK: &str = "(() => {
  const before = [...document.adoptedStyleSheets];
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('html { overflow: hidden !important }');
  document.adoptedStyleSheets = [...before, sheet];
  void document.documentElement.clientWidth;
  document.adoptedStyleSheets = before;
})()";

fn bring_scroll_bars_back(id: u64) {
    if let Some(pane) = live_pane(id) {
        let params = as_parameters(&json!({ "expression": SCROLL_BARS_BACK, "silent": true }));
        // Nobody waits for it. A page that does not answer keeps the bars it has.
        pane.calls.send("", "Runtime.evaluate", &params, reply().0);
    }
}

impl Pane for WindowsPane {
    fn state(&self) -> PaneState {
        lock(&self.state).clone()
    }

    fn place(&self, bounds: Rect) -> Reply<()> {
        self.with(move |pane| pane.place(bounds))
    }

    fn cut(&self, holes: Vec<Rect>) -> Reply<()> {
        self.with(move |pane| pane.cut(holes))
    }

    fn show(&self) -> Reply<()> {
        self.with(|pane| {
            window::show(pane.host, true);
            Ok(())
        })
    }

    fn hide(&self) -> Reply<()> {
        self.with(|pane| {
            window::show(pane.host, false);
            Ok(())
        })
    }

    fn take_input(&self, takes: bool) -> Reply<()> {
        self.with(move |pane| {
            window::take_input(pane.host, takes);
            Ok(())
        })
    }

    fn tint(&self, tint: Tint) -> Reply<()> {
        self.with(move |pane| tint::fade(pane.host, tint))
    }

    fn raise(&self) -> Reply<()> {
        self.with(|pane| window::raise(pane.host))
    }

    fn focus(&self) -> Reply<()> {
        self.with(|pane| pane.focus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC))
    }

    fn tab_into(&self, backward: bool) -> Reply<()> {
        let reason = if backward {
            COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS
        } else {
            COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT
        };
        self.with(move |pane| pane.focus(reason))
    }

    fn move_to(&self, place: Place) -> Reply<()> {
        self.with(move |pane| pane.move_to(place))
    }

    fn window_moved(&self) -> Reply<()> {
        self.with(LivePane::window_moved)
    }

    fn close(&self) -> Reply<()> {
        let (to, answer) = reply();
        let id = self.id;
        self.thread.run(Box::new(move || {
            close(id, &PaneError::Closed);
            to.send(Ok(()));
        }));
        answer
    }

    fn send(&self, session: Option<&str>, method: &str, params: Value) -> Answer {
        let (to, answer) = reply();
        let id = self.id;
        let hides_scroll_bars = method == "Page.captureScreenshot"
            && params["captureBeyondViewport"] == Value::Bool(true);
        let (session, method, params) = (
            session.unwrap_or_default().to_owned(),
            method.to_owned(),
            as_parameters(&params),
        );
        self.thread.run(Box::new(move || match live_pane(id) {
            Some(pane) if hides_scroll_bars => {
                let back = move || bring_scroll_bars_back(id);
                pane.calls
                    .send_and_then(&session, &method, &params, to, back);
            }
            Some(pane) => pane.calls.send(&session, &method, &params, to),
            None => to.send(Err(PaneError::Closed)),
        }));
        Answer::from_text(answer)
    }

    fn events(&self, methods: &[&str]) -> Reply<CdpEvents> {
        let methods: Vec<Arc<str>> = methods.iter().map(|method| Arc::from(*method)).collect();
        let (id, subscription, thread) = (self.id, next_id(), Arc::clone(&self.thread));
        let (sender, events) = cdp_events(move || {
            thread.run(Box::new(move || {
                if let Some(pane) = live_pane(id) {
                    pane.calls.unsubscribe(subscription);
                }
            }));
        });
        self.with(move |pane| {
            pane.calls.subscribe(subscription, &methods, &sender)?;
            Ok(events)
        })
    }

    fn navigate(&self, url: &str) -> Reply<()> {
        let url = HSTRING::from(url);
        // SAFETY: `page` runs this on the page's thread, and the text outlives the call.
        self.page(move |view| unsafe { view.Navigate(&url) })
    }

    fn reload(&self) -> Reply<()> {
        // SAFETY: `page` runs this on the page's thread.
        self.page(|view| unsafe { view.Reload() })
    }

    fn stop(&self) -> Reply<()> {
        // SAFETY: `page` runs this on the page's thread.
        self.page(|view| unsafe { view.Stop() })
    }

    fn go_back(&self) -> Reply<()> {
        // SAFETY: `page` runs this on the page's thread.
        self.page(|view| unsafe { view.GoBack() })
    }

    fn go_forward(&self) -> Reply<()> {
        // SAFETY: `page` runs this on the page's thread.
        self.page(|view| unsafe { view.GoForward() })
    }

    fn set_zoom(&self, factor: f64) -> Reply<()> {
        self.with(move |pane| pane.set_zoom(factor))
    }

    fn set_muted(&self, is_muted: bool) -> Reply<()> {
        self.with(move |pane| pane.set_muted(is_muted))
    }

    fn set_user_agent(&self, user_agent: &str) -> Reply<()> {
        let user_agent = user_agent.to_owned();
        self.with(move |pane| pane.set_user_agent(&user_agent))
    }
}
