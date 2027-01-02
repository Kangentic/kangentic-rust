//! The pages, and what the app does to them. All of it runs on Chromium's main thread.
//!
//! Chromium can call a handler in the middle of a call to it, and every handler looks its page up here. So nothing
//! in this module calls Chromium while it holds [`PAGES`].

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use cef::*;
use kangentic_browser_pane::PaneEvent;
use serde_json::{Value, json};

use super::{asks, client, on_ui, on_ui_after, own, path_text, say, say_with, system};
use crate::link::{NewPage, PaneId, ToApp, ToHelper};
use crate::loads::Loads;
use crate::own_page::{OWN_ORIGIN, origin_of};

/// The helper's own DevTools commands count from here. The app's count from 1 for each pane.
const OWN_COMMANDS: i32 = 1_000_000_000;
/// A page that clears a profile has the number of its request with this bit.
const CLEARS: PaneId = 1 << 63;
/// What stays open longer than this when the app wants everything closed is left to Chromium's own end.
const CLOSE_LIMIT_MS: i64 = 5000;
/// The same when the app has ended without a word. Its windows went with it, so no page can close as it should.
#[cfg(not(target_os = "macos"))]
const ALONE_LIMIT_MS: i64 = 1000;
/// How long nobody comes to the front while a page that crashed gets a new process, when no document comes of it.
const FRONT_LIMIT_MS: i64 = 1000;
/// How long a page that closes may take to leave its document, which a page that hangs never does.
const LEAVE_LIMIT_MS: i64 = 2000;

/// One page.
#[derive(Default)]
pub(super) struct Page {
    /// Missing until Chromium has made it. What the app asks before that waits in `early`.
    browser: Option<Browser>,
    /// The page is still loading the blank document it starts with. Without one Chromium starts no process for the
    /// page, and a DevTools command waits for ever. Nobody hears of this load.
    is_blank: bool,
    /// It began with one. A popup does not.
    began_blank: bool,
    /// Only the app's own page has it. That one begins with its address and not with a blank one.
    own: Option<Own>,
    early: Vec<(ToHelper, Vec<u8>)>,
    pub(super) loads: Loads,
    pub(super) history: (bool, bool),
    pub(super) start_scripts: Vec<String>,
    pub(super) user_agent: Option<String>,
    pub(super) downloads: HashMap<u32, Download>,
    pub(super) is_closing: bool,
    /// Chromium shows the page's boxes itself, to the person.
    pub(super) shows_boxes: bool,
    /// Chromium showed a box of its own over the page.
    pub(super) had_box: bool,
    /// It closes once it has left its document.
    is_leaving: bool,
    /// Its process is gone, and no document has come since.
    has_crashed: bool,
    /// Whether the app heard that the page has the keyboard.
    has_focus: bool,
    zoom: f64,
    /// The part of a turn of the wheel that has not zoomed yet.
    #[cfg(not(target_os = "macos"))]
    turned: f64,
    /// Kept as long as the page, because dropping it ends the DevTools messages.
    observer: Option<Registration>,
    listens: HashSet<String>,
    answered: Vec<Answered>,
    /// For a page that clears a profile: the answers it still waits for, and the first that was an error.
    clears: usize,
    clear_error: Option<String>,
}

/// What the app's own page has beside the rest.
pub(super) struct Own {
    pub(super) bridge: String,
    /// It stays there.
    pub(super) origin: String,
    background: Option<[u8; 3]>,
    /// Its program has called the app, which it does before it draws anything.
    #[cfg(windows)]
    has_begun: bool,
}

/// A file on its way to the path the app gave.
pub(super) struct Download {
    pub(super) path: PathBuf,
    /// Missing until Chromium first says how far it is.
    pub(super) running: Option<DownloadItemCallback>,
}

/// A permission the app gave a page or denied it.
struct Answered {
    origin: String,
    top: String,
    /// Chromium's bits for what was asked.
    requested: u32,
}

thread_local! {
    static PAGES: RefCell<HashMap<PaneId, Page>> = RefCell::default();
    /// The profiles in use, by folder. One stays until the browser ends.
    static PROFILES: RefCell<HashMap<String, RequestContext>> = RefCell::default();
    static IS_ENDING: RefCell<bool> = const { RefCell::new(false) };
    static COMING_BACK: RefCell<ComingBack> = RefCell::default();
}

/// The pages that crashed and load again, each with the number of its last load. The front has one lock for all of them.
#[derive(Default)]
struct ComingBack {
    loads: HashMap<PaneId, u64>,
    last: u64,
}

impl ComingBack {
    fn starts(&mut self, pane: PaneId) -> u64 {
        self.last += 1;
        self.loads.insert(pane, self.last);
        self.last
    }

    /// A document is there. Answers whether no other page is on its way.
    fn arrived(&mut self, pane: PaneId) -> bool {
        self.loads.remove(&pane);
        self.loads.is_empty()
    }

    /// The time of a load is over. A later load of the same page has a time of its own.
    fn is_late(&mut self, pane: PaneId, load: u64) -> bool {
        if self.loads.get(&pane) == Some(&load) {
            self.loads.remove(&pane);
        }
        self.loads.is_empty()
    }
}

fn coming_back<T>(work: impl FnOnce(&mut ComingBack) -> T) -> T {
    COMING_BACK.with(|pages| work(&mut pages.borrow_mut()))
}

/// Read or change a page. `work` must not call Chromium.
pub(super) fn with<T>(pane: PaneId, work: impl FnOnce(&mut Page) -> T) -> Option<T> {
    PAGES.with(|pages| pages.borrow_mut().get_mut(&pane).map(work))
}

/// Chromium reads the cookies before it takes a file from us, and on Linux they wait until the keyring is open. The app has
/// none, and its board does not wait for a password. A page that comes from the server of a preview tells it with a cookie
/// which build it runs.
fn needs_cookies(own: Option<&Own>) -> bool {
    own.is_none_or(|own| own.origin != origin_of(OWN_ORIGIN))
}

pub(super) fn is_own(pane: PaneId) -> bool {
    with(pane, |page| page.own.is_some()) == Some(true)
}

/// Whether the address is of the app's own page, and this is that page.
pub(super) fn is_at_home(pane: PaneId, url: &str) -> bool {
    let is_home = |own: &Own| own.origin == origin_of(url);
    with(pane, |page| page.own.as_ref().is_some_and(is_home)) == Some(true)
}

pub(super) fn tell(pane: PaneId, event: PaneEvent) {
    let is_open = with(pane, |page| !page.is_closing && !page.is_blank).unwrap_or(false);
    if is_open && pane & CLEARS == 0 {
        say(ToApp::Event { pane, event });
    }
}

/// Whether the page has the keyboard now. The app hears it when that is new.
pub(super) fn set_focus(pane: PaneId, has_focus: bool) {
    let had_focus = with(pane, |page| {
        std::mem::replace(&mut page.has_focus, has_focus)
    });
    match (had_focus, has_focus) {
        (Some(false), true) => tell(pane, PaneEvent::Focused),
        (Some(true), false) => tell(pane, PaneEvent::Blurred),
        _ => {}
    }
}

fn browser(pane: PaneId) -> Option<Browser> {
    with(pane, |page| page.browser.clone()).flatten()
}

fn host(pane: PaneId) -> Option<BrowserHost> {
    browser(pane)?.host()
}

/// Every open page and its window.
pub(super) fn all_windows() -> Vec<(PaneId, sys::cef_window_handle_t)> {
    let browsers: Vec<_> = PAGES.with(|pages| {
        let pages = pages.borrow();
        let open = pages.iter().filter(|(_, page)| !page.is_closing);
        open.filter_map(|(pane, page)| Some((*pane, page.browser.clone()?)))
            .collect()
    });
    browsers
        .into_iter()
        .filter_map(|(pane, browser)| Some((pane, browser.host()?.window_handle())))
        .collect()
}

pub(super) fn handle(message: ToHelper, body: Vec<u8>) {
    let pane = match &message {
        ToHelper::Create(_) | ToHelper::ClearProfile { .. } => None,
        ToHelper::Quit => return quit(),
        ToHelper::Start { .. } | ToHelper::Answer { .. } | ToHelper::File { .. } => return,
        ToHelper::Size { pane, .. }
        | ToHelper::Moved { pane }
        | ToHelper::Focus { pane }
        | ToHelper::Rest { pane, .. }
        | ToHelper::Close { pane }
        | ToHelper::DevTools { pane }
        | ToHelper::Listen { pane, .. }
        | ToHelper::Navigate { pane, .. }
        | ToHelper::Reload { pane }
        | ToHelper::Stop { pane }
        | ToHelper::Back { pane }
        | ToHelper::Forward { pane }
        | ToHelper::Zoom { pane, .. }
        | ToHelper::Mute { pane, .. }
        | ToHelper::ShowBoxes { pane }
        | ToHelper::Say { pane, .. }
        | ToHelper::UserAgent { pane, .. } => Some(*pane),
    };
    match (pane, message) {
        (None, ToHelper::Create(page)) => create(page),
        (
            None,
            ToHelper::ClearProfile {
                clear,
                folder,
                window,
            },
        ) => clear_profile(clear, folder, window),
        (Some(pane), message) => {
            // A page that was never made, or is gone already, hears nothing.
            let now = with(pane, |page| {
                if page.browser.is_some() && !page.is_blank {
                    return Some((message, body));
                }
                page.early.push((message, body));
                None
            });
            if let Some((message, body)) = now.flatten() {
                act(pane, message, &body);
            }
        }
        (None, _) => {}
    }
}

/// Whether a document comes of it, in a new process when the last one is gone. The tools of an agent load one through DevTools.
fn loads(message: &ToHelper, body: &[u8]) -> bool {
    match message {
        ToHelper::Reload { .. }
        | ToHelper::Navigate { .. }
        | ToHelper::Back { .. }
        | ToHelper::Forward { .. } => true,
        ToHelper::DevTools { .. } => [&b"\"Page.navigate\""[..], b"\"Page.reload\""]
            .iter()
            .any(|method| body.windows(method.len()).any(|part| part == *method)),
        _ => false,
    }
}

/// The color that a DevTools command gives the page where it has drawn nothing.
#[cfg(any(windows, test))]
fn new_background(command: &[u8]) -> Option<[u8; 3]> {
    const METHOD: &[u8] = b"\"Emulation.setDefaultBackgroundColorOverride\"";
    // Commands can be large, and this one is rare.
    let is_it = command.windows(METHOD.len()).any(|part| part == METHOD);
    let command: Value = is_it.then(|| serde_json::from_slice(command).ok())??;
    let color = &command["params"]["color"];
    let part = |name: &str| u8::try_from(color[name].as_u64()?).ok();
    Some([part("r")?, part("g")?, part("b")?])
}

pub(super) fn crashed(pane: PaneId) {
    with(pane, |page| page.has_crashed = true);
}

/// A document is there.
pub(super) fn is_back(pane: PaneId) {
    if with(pane, |page| std::mem::take(&mut page.has_crashed)) == Some(true)
        && coming_back(|pages| pages.arrived(pane))
    {
        system::hold_front(false);
    }
}

fn act(pane: PaneId, message: ToHelper, body: &[u8]) {
    let (Some(browser), Some(host)) = (browser(pane), host(pane)) else {
        return;
    };
    if with(pane, |page| page.has_crashed) == Some(true) && loads(&message, body) {
        let load = coming_back(|pages| pages.starts(pane));
        system::hold_front(true);
        on_ui_after(FRONT_LIMIT_MS, move || {
            if coming_back(|pages| pages.is_late(pane, load)) {
                system::hold_front(false);
            }
        });
    }
    match message {
        ToHelper::Size { width, height, .. } => system::resize(host.window_handle(), width, height),
        ToHelper::Moved { .. } => {
            host.notify_move_or_resize_started();
            host.notify_screen_info_changed();
        }
        // The app hid the pane meanwhile. The keyboard would be in a page nobody sees.
        ToHelper::Focus { .. } if !system::is_shown(host.window_handle()) => {}
        ToHelper::Rest { rests, .. } => system::rest(host.window_handle(), rests),
        ToHelper::Focus { .. } => {
            // Windows can give the keyboard back before it says that the window is no longer minimized.
            system::rest(host.window_handle(), false);
            host.set_focus(1);
            #[cfg(target_os = "linux")]
            system::give_keyboard(pane, host.window_handle());
        }
        ToHelper::Close { .. } => close(pane),
        ToHelper::DevTools { .. } => {
            // The app gives its window and the page another color by it, such as one that waited while the theme changed.
            #[cfg(windows)]
            if let Some(has_begun) = with(pane, |page| Some(page.own.as_ref()?.has_begun)).flatten()
                && let Some(color) = new_background(body)
            {
                system::give_ground(host.window_handle(), color, has_begun);
            }
            listen_to_devtools(pane, &host);
            host.send_dev_tools_message(Some(body));
        }
        ToHelper::Listen { methods, .. } => {
            with(pane, |page| page.listens = methods.into_iter().collect());
            listen_to_devtools(pane, &host);
        }
        ToHelper::Navigate { url, .. } => {
            if let Some(frame) = browser.main_frame() {
                frame.load_url(Some(&url.as_str().into()));
            }
        }
        ToHelper::Reload { .. } => browser.reload(),
        ToHelper::Stop { .. } => browser.stop_load(),
        ToHelper::Back { .. } if is_after_blank(pane) => {}
        ToHelper::Back { .. } => browser.go_back(),
        ToHelper::Forward { .. } => browser.go_forward(),
        ToHelper::Zoom { factor, .. } => {
            with(pane, |page| page.zoom = factor);
            apply_zoom(pane);
        }
        ToHelper::Mute { is_muted, .. } => host.set_audio_muted(i32::from(is_muted)),
        ToHelper::Say { word, is_text, .. } => own::said(pane, &browser, word, is_text, body),
        ToHelper::ShowBoxes { .. } => drop(with(pane, |page| page.shows_boxes = true)),
        ToHelper::UserAgent { user_agent, .. } => {
            let params = json!({"userAgent": user_agent});
            with(pane, |page| page.user_agent = Some(user_agent));
            command(pane, 0, "Emulation.setUserAgentOverride", params);
        }
        _ => {}
    }
}

/// Chromium keeps one zoom for each host of a profile, so it is set again on every new page.
pub(super) fn apply_zoom(pane: PaneId) {
    let Some(factor) = with(pane, |page| page.zoom) else {
        return;
    };
    let level = factor.ln() / 1.2_f64.ln();
    if let Some(host) = host(pane)
        && (host.zoom_level() - level).abs() > 1e-6
    {
        host.set_zoom_level(level);
    }
}

/// How often the page zooms now that the wheel turned with Ctrl held, below 0 for out. `turned` is in turns times the scale of
/// the screen.
#[cfg(not(target_os = "macos"))]
pub(super) fn zooms(pane: PaneId, turned: f64) -> i32 {
    let Some(host) = host(pane) else { return 0 };
    let scale = super::system::scale_of(host.window_handle());
    with(pane, |page| whole_turns(&mut page.turned, turned / scale)).unwrap_or(0)
}

/// From the smallest size of a page to the largest, 25 to 500 % in steps of a tenth.
#[cfg(not(target_os = "macos"))]
const ALL_STEPS: i32 = 32;

/// Parts of a turn add up, and the nearest whole number counts, as in Chromium. While a page is busy, Chromium joins the turns
/// it has not told the page yet into one, so each whole turn is a zoom of its own. The number comes from the page's process, and
/// more than `ALL_STEPS` changes nothing.
#[cfg(not(target_os = "macos"))]
fn whole_turns(rest: &mut f64, turned: f64) -> i32 {
    // It would stay in the rest, and the wheel would never zoom this pane again.
    if !turned.is_finite() {
        return 0;
    }
    *rest += turned;
    let whole = rest.round();
    *rest -= whole;
    (whole as i32).clamp(-ALL_STEPS, ALL_STEPS)
}

/// The app answered for a permission. Chromium writes that in the profile and would never ask again, but Electron
/// asks the app each time. So a yes and a no hold as long as the page.
pub(super) fn answered(pane: PaneId, origin: String, requested: u32) {
    let top = browser(pane)
        .and_then(|browser| browser.main_frame())
        .map(|page| page.url());
    let top = top.map(|url| super::owned(&url)).unwrap_or_default();
    with(pane, |page| {
        page.answered.push(Answered {
            origin,
            top,
            requested,
        })
    });
}

pub(super) fn forget_answered(pane: PaneId) {
    let answered = with(pane, |page| std::mem::take(&mut page.answered)).unwrap_or_default();
    let Some(profile) = host(pane).and_then(|host| host.request_context()) else {
        return;
    };
    for Answered {
        origin,
        top,
        requested,
    } in answered
    {
        let (origin, top) = (
            CefString::from(origin.as_str()),
            CefString::from(top.as_str()),
        );
        for kind in client::remembered(requested) {
            profile.set_content_setting(
                Some(&origin),
                Some(&top),
                kind,
                ContentSettingValues::DEFAULT,
            );
        }
    }
}

/// Whether the page before this one is the blank one a pane starts with, which nobody asked for. Taking it out of
/// Chromium's history takes a DevTools command, and Chromium reports no hang of a page that got one.
pub(super) fn is_after_blank(pane: PaneId) -> bool {
    if with(pane, |page| page.began_blank) != Some(true) {
        return false;
    }
    let is_after = Rc::new(Cell::new(false));
    if let Some(host) = host(pane) {
        let mut entries = client::FirstEntries::new(Rc::clone(&is_after));
        host.navigation_entries(Some(&mut entries), 0);
    }
    is_after.get()
}

// ---- DevTools ----

fn listen_to_devtools(pane: PaneId, host: &BrowserHost) {
    if with(pane, |page| page.observer.is_some()) == Some(false) {
        let observer = host.add_dev_tools_message_observer(Some(&mut client::DevTools::new(pane)));
        with(pane, |page| page.observer = observer);
    }
}

/// A command of the helper's own.
fn command(pane: PaneId, number: i32, method: &str, params: Value) {
    let Some(host) = host(pane) else { return };
    listen_to_devtools(pane, &host);
    let message = json!({"id": OWN_COMMANDS + number, "method": method, "params": params});
    host.send_dev_tools_message(Some(message.to_string().as_bytes()));
}

/// Pass on a DevTools message, unless nobody wants it.
pub(super) fn devtools(pane: PaneId, message: &[u8]) {
    // Chromium writes the method of an event first, and an answer's number.
    const EVENT: &[u8] = b"{\"method\":\"";
    const ANSWER: &[u8] = b"{\"id\":";
    let is_wanted = if let Some(rest) = message.strip_prefix(EVENT) {
        let method = rest.split(|byte| *byte == b'"').next().unwrap_or_default();
        let method = std::str::from_utf8(method).unwrap_or_default();
        with(pane, |page| page.listens.contains(method)).unwrap_or(false)
    } else {
        let number = message.strip_prefix(ANSWER).unwrap_or_default();
        let number = number
            .split(|byte| !byte.is_ascii_digit())
            .next()
            .unwrap_or_default();
        let number = std::str::from_utf8(number)
            .ok()
            .and_then(|number| number.parse::<i32>().ok());
        if number.is_some_and(|number| number >= OWN_COMMANDS) {
            return own_answer(pane, message);
        }
        true
    };
    if is_wanted {
        say_with(ToApp::DevTools { pane }, message.to_owned());
    }
}

// ---- Pages that come and go ----

/// The profile of a page. The app's own page needs no cookies, and gets the one that Chromium makes
/// at each start whether somebody uses it or not. A second one would make the start longer, most of
/// all the first one, which has to make its folder.
fn profile(folder: &str, has_cookies: bool) -> Option<RequestContext> {
    let first = request_context_get_global_context()?;
    if !has_cookies {
        ask_nothing_about_passwords(&first);
        return Some(first);
    }
    if let Some(profile) = PROFILES.with(|profiles| profiles.borrow().get(folder).cloned()) {
        return Some(profile);
    }
    let root = DATA_DIR.with(|data_dir| data_dir.borrow().clone())?;
    let settings = RequestContextSettings {
        cache_path: path_text(&root.join(folder)),
        ..Default::default()
    };
    let mut quiet = QuietProfile::new();
    let profile = request_context_create_context(Some(&settings), Some(&mut quiet))?;
    PROFILES.with(|profiles| {
        profiles
            .borrow_mut()
            .insert(folder.to_owned(), profile.clone())
    });
    Some(profile)
}

/// Chromium asks Google about each name and password that a page sends, unless the profile says no.
const ASKS_ABOUT_PASSWORDS: &str = "profile.password_manager_leak_detection";

wrap_request_context_handler! {
    struct QuietProfile;

    impl RequestContextHandler {
        /// Before that a profile takes no setting. Its first page waits for it too.
        fn on_request_context_initialized(&self, profile: Option<&mut RequestContext>) {
            if let Some(profile) = profile {
                ask_nothing_about_passwords(profile);
            }
        }
    }
}

fn ask_nothing_about_passwords(profile: &RequestContext) {
    let Some(mut off) = value_create() else {
        return;
    };
    off.set_bool(0);
    // CEF does nothing without a place for its error, and `CefString::default()` is none. An error comes only where
    // Chromium no longer has the setting, and then the check `quiet` sees whom it asks.
    let mut error = CefString::from("");
    let name = ASKS_ABOUT_PASSWORDS.into();
    profile.set_preference(Some(&name), Some(&mut off), Some(&mut error));
}

thread_local! {
    static DATA_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub(super) fn set_data_dir(data_dir: PathBuf) {
    DATA_DIR.with(|known| *known.borrow_mut() = Some(data_dir));
}

/// What a page's renderer needs to know before the first script runs.
pub(super) fn for_renderer(start_scripts: &[String], own: Option<&Own>) -> Option<DictionaryValue> {
    let list = list_value_create()?;
    for (index, script) in start_scripts.iter().enumerate() {
        list.set_string(index, Some(&script.as_str().into()));
    }
    let info = dictionary_value_create()?;
    info.set_list(Some(&"scripts".into()), Some(&mut list.clone()));
    if let Some(own) = own {
        for (name, value) in [("bridge", &own.bridge), ("origin", &own.origin)] {
            info.set_string(Some(&name.into()), Some(&value.as_str().into()));
        }
    }
    Some(info)
}

/// None when the app's window for it is gone. Chromium would open one of its own.
pub(super) fn window_info(window: isize, width: i32, height: i32) -> Option<WindowInfo> {
    let (parent, (width, height)) = system::window(window, (width, height))?;
    let bounds = Rect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let info = WindowInfo {
        runtime_style: RuntimeStyle::ALLOY,
        // Without it Chromium brings the app's window to the front with each page it makes.
        #[cfg(windows)]
        ex_style: windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE.0,
        ..Default::default()
    };
    Some(info.set_as_child(parent, &bounds))
}

fn create(new: NewPage) {
    let pane = new.pane;
    let is_own = new.own.is_some();
    super::FIRST_RENDERER.page_begins(is_own);
    let origin = new.url.as_deref().map(origin_of).unwrap_or_default();
    let own = new.own.map(|own| Own {
        bridge: own.bridge,
        origin: origin.to_owned(),
        background: own.background,
        #[cfg(windows)]
        has_begun: false,
    });
    let page = Page {
        is_blank: !is_own,
        began_blank: !is_own,
        own,
        start_scripts: new.start_scripts.clone(),
        zoom: 1.0,
        ..Default::default()
    };
    add(pane, page);
    let mut early = Vec::new();
    if let Some(user_agent) = new.user_agent {
        early.push((ToHelper::UserAgent { pane, user_agent }, Vec::new()));
    }
    let mut first = Some("about:blank".to_owned());
    if is_own {
        first = new.url;
    } else if let Some(url) = new.url {
        early.push((ToHelper::Navigate { pane, url }, Vec::new()));
    }
    with(pane, |page| page.early = early);
    let size = (new.width, new.height);
    open(pane, &new.folder, new.window, size, first.as_deref());
}

/// A page Chromium is about to make, whoever asked for it.
fn add(pane: PaneId, page: Page) {
    PAGES.with(|pages| pages.borrow_mut().insert(pane, page));
}

/// A popup's page. Chromium makes the browser for it itself.
pub(super) fn add_popup(pane: PaneId, start_scripts: Vec<String>, user_agent: Option<String>) {
    let early = user_agent.map(|user_agent| (ToHelper::UserAgent { pane, user_agent }, Vec::new()));
    let page = Page {
        early: early.into_iter().collect(),
        start_scripts,
        zoom: 1.0,
        ..Default::default()
    };
    add(pane, page);
}

fn open(pane: PaneId, folder: &str, window: isize, (width, height): (i32, i32), url: Option<&str>) {
    let is_ending = IS_ENDING.with(|is_ending| *is_ending.borrow());
    let url = url.map(CefString::from);
    let mut profile = if is_ending {
        None
    } else {
        let has_cookies = with(pane, |page| needs_cookies(page.own.as_ref()));
        profile(folder, has_cookies.unwrap_or(true))
    };
    let known = with(pane, |page| {
        let own = page.own.as_ref();
        let background = own.and_then(|own| own.background);
        (for_renderer(&page.start_scripts, own), background)
    });
    let (mut for_renderer, background) = known.unwrap_or_default();
    if let Some(profile) = profile.as_ref().filter(|_| is_own(pane)) {
        own::give_files(profile);
    }
    let settings = BrowserSettings {
        // Zero stands for the color of the whole browser.
        background_color: background.map_or(0, |[red, green, blue]| {
            u32::from_be_bytes([255, red, green, blue])
        }),
        ..Default::default()
    };
    let info = window_info(window, width, height);
    let made = profile.is_some()
        && info.is_some()
        && browser_host_create_browser(
            info.as_ref(),
            Some(&mut client::PageClient::new(pane)),
            url.as_ref(),
            Some(&settings),
            for_renderer.as_mut(),
            profile.as_mut(),
        ) == 1;
    if !made {
        failed(pane);
    }
}

/// Chromium did not make a page.
fn failed(pane: PaneId) {
    let known = PAGES.with(|pages| pages.borrow_mut().remove(&pane));
    let message = "the browser did not open a page".to_owned();
    if known.is_none() {
        return;
    }
    say(if pane & CLEARS == 0 {
        ToApp::NotCreated { pane, message }
    } else {
        ToApp::Cleared {
            clear: pane & !CLEARS,
            error: Some(message),
        }
    });
    look_ended();
}

pub(super) fn created(pane: PaneId, browser: Browser) {
    let state = with(pane, |page| {
        page.browser = Some(browser);
        (page.is_closing, page.is_blank)
    });
    match state {
        // It was asked to close before it was there. In a turn of its own, because Chromium is still making it.
        Some((true, _)) => on_ui(move || {
            if let Some(host) = host(pane) {
                host.close_browser(1);
            }
        }),
        Some(_) if pane & CLEARS != 0 => start_clearing(pane),
        Some((_, false)) => ready(pane),
        _ => {}
    }
}

/// The blank document a page starts with is there, or its process ended.
pub(super) fn blank_loaded(pane: PaneId) {
    if with(pane, |page| std::mem::take(&mut page.is_blank)) == Some(true) {
        ready(pane);
    }
}

pub(super) fn is_blank(pane: PaneId) -> bool {
    with(pane, |page| page.is_blank) == Some(true)
}

fn ready(pane: PaneId) {
    let early = with(pane, |page| std::mem::take(&mut page.early));
    if let Some(host) = host(pane) {
        system::made(host.window_handle());
        #[cfg(windows)]
        if let Some((color, has_begun)) = with(pane, |page| {
            let own = page.own.as_ref()?;
            Some((own.background?, own.has_begun))
        })
        .flatten()
        {
            system::give_ground(host.window_handle(), color, has_begun);
        }
        #[cfg(target_os = "linux")]
        if is_own(pane) {
            system::watch_around(host.window_handle());
        }
    }
    say(ToApp::Created { pane });
    for (message, body) in early.unwrap_or_default() {
        act(pane, message, &body);
    }
}

/// The app's own page called the app, or could not load.
#[cfg(windows)]
pub(super) fn begins(pane: PaneId) {
    let had = with(pane, |page| {
        let own = page.own.as_mut()?;
        Some(std::mem::replace(&mut own.has_begun, true))
    });
    if had.flatten() == Some(false)
        && let Some(host) = host(pane)
    {
        system::page_begins(host.window_handle());
    }
}

fn close(pane: PaneId) {
    let was_open = with(pane, |page| !std::mem::replace(&mut page.is_closing, true));
    if was_open == Some(true)
        && let Some(host) = host(pane)
    {
        forget_answered(pane);
        // A download belongs to the profile, and would go on with nobody told how it ends.
        let downloads = with(pane, |page| std::mem::take(&mut page.downloads)).unwrap_or_default();
        for download in downloads.into_values() {
            if let Some(running) = download.running {
                running.cancel();
            }
        }
        if with(pane, |page| page.had_box) == Some(true) {
            leave(pane);
        } else {
            host.close_browser(1);
        }
    }
}

/// Chromium ends when a page's window goes with a box in it. It takes the box away when the page goes to another site, and
/// not when the page only stops.
fn leave(pane: PaneId) {
    with(pane, |page| page.is_leaving = true);
    if let Some(frame) = browser(pane).and_then(|browser| browser.main_frame()) {
        frame.load_url(Some(&"about:blank".into()));
    }
    on_ui_after(LEAVE_LIMIT_MS, move || close_left(pane));
}

/// Another document is there. The box goes in the turn after this one, so the page closes in the turn after that.
pub(super) fn left(pane: PaneId) {
    if with(pane, |page| page.is_leaving) == Some(true) {
        on_ui(move || on_ui(move || close_left(pane)));
    }
}

fn close_left(pane: PaneId) {
    if with(pane, |page| std::mem::take(&mut page.is_leaving)) == Some(true)
        && let Some(host) = host(pane)
    {
        host.close_browser(1);
    }
}

/// Chromium wants to close a page's window. Answers whether it does that by itself. A page that closes itself stays,
/// and the app decides.
pub(super) fn may_close(pane: PaneId) -> bool {
    if with(pane, |page| page.is_closing) != Some(true) {
        tell(pane, PaneEvent::CloseRequested);
        return false;
    }
    system::end_window(pane)
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn window(pane: PaneId) -> Option<sys::cef_window_handle_t> {
    host(pane).map(|host| host.window_handle())
}

pub(super) fn gone(pane: PaneId) {
    let page = PAGES.with(|pages| pages.borrow_mut().remove(&pane));
    if let Some(mut page) = page {
        let clear_error = page.clear_error.take();
        let is_cut_off = page.clears > 0;
        drop(page);
        say(if pane & CLEARS == 0 {
            ToApp::Gone { pane }
        } else {
            ToApp::Cleared {
                clear: pane & !CLEARS,
                error: clear_error.or_else(|| {
                    is_cut_off.then(|| "the browser ended before the profile was clear".to_owned())
                }),
            }
        });
    }
    look_ended();
}

/// The app is gone.
#[cfg(not(target_os = "macos"))]
pub(super) fn quit_alone() {
    quit();
    on_ui_after(ALONE_LIMIT_MS, || system::end(system::run_number()));
}

/// The app is done with the browser.
pub(super) fn quit() {
    IS_ENDING.with(|is_ending| *is_ending.borrow_mut() = true);
    let panes: Vec<PaneId> = PAGES.with(|pages| pages.borrow().keys().copied().collect());
    panes.into_iter().for_each(close);
    look_ended();
    let run = system::run_number();
    on_ui_after(CLOSE_LIMIT_MS, move || system::end(run));
}

fn look_ended() {
    let is_empty = PAGES.with(|pages| pages.borrow().is_empty());
    if is_empty && IS_ENDING.with(|is_ending| *is_ending.borrow()) {
        system::end(system::run_number());
    }
}

#[cfg(target_os = "macos")]
pub(super) fn is_empty() -> bool {
    PAGES.with(|pages| pages.borrow().is_empty())
}

/// Let go of every page and profile, and be ready for the next browser. Chromium stays.
#[cfg(target_os = "macos")]
pub(super) fn rest() {
    let profiles: Vec<_> = PROFILES.with(|profiles| profiles.borrow().values().cloned().collect());
    for profile in profiles {
        // Else the last half a minute of cookies is lost when the app ends right after this.
        if let Some(cookies) = profile.cookie_manager(None) {
            cookies.flush_store(None);
        }
    }
    let_go();
    IS_ENDING.with(|is_ending| *is_ending.borrow_mut() = false);
}

/// Drop everything of Chromium's before it ends.
pub(super) fn let_go() {
    asks::let_go();
    let pages = PAGES.with(|pages| std::mem::take(&mut *pages.borrow_mut()));
    let profiles = PROFILES.with(|profiles| std::mem::take(&mut *profiles.borrow_mut()));
    drop((pages, profiles));
}

// ---- Clearing a profile ----

/// Everything a profile holds. An origin that is none stands for every origin.
const CLEARING: [(&str, &str); 3] = [
    ("Network.clearBrowserCookies", "{}"),
    ("Network.clearBrowserCache", "{}"),
    (
        "Storage.clearDataForOrigin",
        r#"{"origin": "*", "storageTypes": "all"}"#,
    ),
];

/// Clear a profile through a page of it nobody sees, because DevTools clears more than Chromium's own calls. The app
/// hears the end of it once that page is gone, because the window around it is the app's.
fn clear_profile(clear: u64, folder: String, window: isize) {
    let pane = clear | CLEARS;
    let page = Page {
        clears: CLEARING.len(),
        zoom: 1.0,
        ..Default::default()
    };
    add(pane, page);
    open(pane, &folder, window, (200, 200), None);
}

fn start_clearing(pane: PaneId) {
    for (number, (method, params)) in (1..).zip(CLEARING) {
        let params = serde_json::from_str(params).unwrap_or_default();
        command(pane, number, method, params);
    }
}

/// An answer to a command of the helper's own. Only the ones that clear a profile matter.
fn own_answer(pane: PaneId, message: &[u8]) {
    if pane & CLEARS == 0 {
        return;
    }
    let answer: Value = serde_json::from_slice(message).unwrap_or_default();
    let error = answer.get("error").map(|error| {
        let message = error["message"]
            .as_str()
            .unwrap_or("the browser did not clear it");
        message.to_owned()
    });
    let left = with(pane, |page| {
        page.clears = page.clears.saturating_sub(1);
        page.clear_error = page.clear_error.take().or(error);
        page.clears
    });
    if left == Some(0) {
        on_ui(move || close(pane));
    }
}

/// The process of a page that clears a profile ended, and what it still waits for may never come.
pub(super) fn clearing_crashed(pane: PaneId) {
    if pane & CLEARS != 0 {
        on_ui(move || close(pane));
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ComingBack, OWN_ORIGIN, Own, ToHelper, loads, needs_cookies, new_background, origin_of,
    };

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_turn_of_the_wheel_zooms_once_at_every_size_of_the_page() {
        // What a page hears of one turn, at the size it is drawn at. Chromium cuts the number to a whole one.
        for (hears, size) in [
            (120, 1.0),
            (109, 1.1),
            (99, 1.21),
            (133, 0.9),
            (24, 5.0),
            (480, 0.25),
        ] {
            let mut rest = 0.0;
            for sign in [1.0, -1.0, -1.0, 1.0, 1.0, 1.0] {
                let turned = sign * f64::from(hears) * size / 120.0;
                let zooms = super::whole_turns(&mut rest, turned);
                assert_eq!(f64::from(zooms), sign, "{hears} at {size}");
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn parts_of_a_turn_zoom_once_they_are_most_of_one() {
        let mut rest = 0.0;
        let zooms = [0.25; 8].map(|part| super::whole_turns(&mut rest, part));
        assert_eq!(zooms, [0, 1, 0, 0, 0, 1, 0, 0]);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn turns_that_a_busy_page_hears_as_one_zoom_once_each() {
        // Two turns back, heard by a page at 110 % and by one at 100 %.
        for turned in [-218.0 * 1.1 / 120.0, -2.0] {
            let mut rest = 0.0;
            assert_eq!(super::whole_turns(&mut rest, turned), -2);
            assert_eq!(super::whole_turns(&mut rest, 1.0), 1, "and nothing is left");
        }
        assert_eq!(super::whole_turns(&mut 0.0, 1e300), super::ALL_STEPS);
        assert_eq!(super::whole_turns(&mut 0.0, -1e300), -super::ALL_STEPS);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_turn_that_is_no_number_leaves_the_next_one_alone() {
        for none in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut rest = 0.25;
            assert_eq!(super::whole_turns(&mut rest, none), 0, "{none}");
            assert_eq!(super::whole_turns(&mut rest, 1.0), 1, "{none}");
        }
    }

    #[test]
    fn the_front_is_held_until_the_last_page_that_crashed_is_back_or_late() {
        let mut pages = ComingBack::default();
        let first = pages.starts(1);
        let second = pages.starts(2);
        assert!(
            !pages.is_late(1, first),
            "the second one is still on its way"
        );
        assert!(pages.arrived(2));
        assert!(pages.is_late(2, second), "its time ends after it came");

        let before = pages.starts(1);
        let after = pages.starts(1);
        assert!(!pages.is_late(1, before), "a later load has its own time");
        assert!(pages.is_late(1, after));
    }

    #[test]
    fn a_page_comes_back_by_a_load_of_the_person_and_of_an_agent() {
        let devtools = |method: &str| {
            let body = format!("{{\"id\":1,\"method\":\"{method}\",\"params\":{{}}}}");
            loads(&ToHelper::DevTools { pane: 1 }, body.as_bytes())
        };
        assert!(loads(&ToHelper::Reload { pane: 1 }, b""));
        assert!(devtools("Page.navigate") && devtools("Page.reload"));
        assert!(!devtools("Page.enable") && !devtools("Runtime.evaluate"));
        assert!(!loads(&ToHelper::Focus { pane: 1 }, b""));
    }

    #[test]
    fn a_page_s_new_color_is_read_from_its_command() {
        let command = |method: &str, params: &str| {
            let command = format!("{{\"id\":1,\"method\":\"{method}\",\"params\":{params}}}");
            new_background(command.as_bytes())
        };
        let method = "Emulation.setDefaultBackgroundColorOverride";
        let color = r#"{"color":{"r":250,"g":249,"b":7,"a":1.0}}"#;
        assert_eq!(command(method, color), Some([250, 249, 7]));
        assert_eq!(command(method, "{}"), None, "back to the first one");
        assert_eq!(command("Runtime.evaluate", color), None);
    }

    #[test]
    fn only_the_app_s_page_that_comes_from_the_app_has_no_cookies() {
        let own = |url: &str| Own {
            bridge: String::new(),
            origin: origin_of(url).to_owned(),
            background: None,
            #[cfg(windows)]
            has_begun: false,
        };
        assert!(!needs_cookies(Some(&own(&format!(
            "{OWN_ORIGIN}index.html"
        )))));
        assert!(needs_cookies(Some(&own("http://127.0.0.1:5174/"))));
        assert!(needs_cookies(None), "a pane");
    }
}
