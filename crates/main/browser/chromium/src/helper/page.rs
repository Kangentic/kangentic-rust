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

use super::{asks, client, on_ui, on_ui_after, path_text, say, say_with, system};
use crate::link::{NewPage, PaneId, ToApp, ToHelper};
use crate::loads::Loads;

/// The helper's own DevTools commands count from here. The app's count from 1 for each pane.
const OWN_COMMANDS: i32 = 1_000_000_000;
/// A page that clears a profile has the number of its request with this bit.
const CLEARS: PaneId = 1 << 63;
/// What stays open longer than this when the app wants everything closed is left to Chromium's own end.
const CLOSE_LIMIT_MS: i64 = 5000;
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
    early: Vec<(ToHelper, Vec<u8>)>,
    pub(super) loads: Loads,
    pub(super) history: (bool, bool),
    pub(super) start_scripts: Vec<String>,
    pub(super) user_agent: Option<String>,
    pub(super) downloads: HashMap<u32, Download>,
    pub(super) is_closing: bool,
    /// Chromium showed a box of its own over the page.
    pub(super) had_box: bool,
    /// It closes once it has left its document.
    is_leaving: bool,
    /// Whether the app heard that the page has the keyboard.
    has_focus: bool,
    zoom: f64,
    /// Kept as long as the page, because dropping it ends the DevTools messages.
    observer: Option<Registration>,
    listens: HashSet<String>,
    answered: Vec<Answered>,
    /// For a page that clears a profile: the answers it still waits for, and the first that was an error.
    clears: usize,
    clear_error: Option<String>,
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
}

/// Read or change a page. `work` must not call Chromium.
pub(super) fn with<T>(pane: PaneId, work: impl FnOnce(&mut Page) -> T) -> Option<T> {
    PAGES.with(|pages| pages.borrow_mut().get_mut(&pane).map(work))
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
        ToHelper::Start { .. } | ToHelper::Answer { .. } => return,
        ToHelper::Size { pane, .. }
        | ToHelper::Moved { pane }
        | ToHelper::Focus { pane }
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

fn act(pane: PaneId, message: ToHelper, body: &[u8]) {
    let (Some(browser), Some(host)) = (browser(pane), host(pane)) else {
        return;
    };
    match message {
        ToHelper::Size { width, height, .. } => system::resize(host.window_handle(), width, height),
        ToHelper::Moved { .. } => {
            host.notify_move_or_resize_started();
            host.notify_screen_info_changed();
        }
        // The app hid the pane meanwhile. The keyboard would be in a page nobody sees.
        ToHelper::Focus { .. } if !system::is_shown(host.window_handle()) => {}
        ToHelper::Focus { .. } => host.set_focus(1),
        ToHelper::Close { .. } => close(pane),
        ToHelper::DevTools { .. } => {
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

fn profile(folder: &str) -> Option<RequestContext> {
    if let Some(profile) = PROFILES.with(|profiles| profiles.borrow().get(folder).cloned()) {
        return Some(profile);
    }
    let root = request_context_get_global_context()
        .and_then(|_| DATA_DIR.with(|data_dir| data_dir.borrow().clone()))?;
    let settings = RequestContextSettings {
        cache_path: path_text(&root.join(folder)),
        ..Default::default()
    };
    let profile = request_context_create_context(Some(&settings), None)?;
    PROFILES.with(|profiles| {
        profiles
            .borrow_mut()
            .insert(folder.to_owned(), profile.clone())
    });
    Some(profile)
}

thread_local! {
    static DATA_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub(super) fn set_data_dir(data_dir: PathBuf) {
    DATA_DIR.with(|known| *known.borrow_mut() = Some(data_dir));
}

/// What a page's renderer needs to know before the first script runs.
pub(super) fn for_renderer(start_scripts: &[String]) -> Option<DictionaryValue> {
    let list = list_value_create()?;
    for (index, script) in start_scripts.iter().enumerate() {
        list.set_string(index, Some(&script.as_str().into()));
    }
    let info = dictionary_value_create()?;
    info.set_list(Some(&"scripts".into()), Some(&mut list.clone()));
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
        ..Default::default()
    };
    Some(info.set_as_child(parent, &bounds))
}

fn create(new: NewPage) {
    let pane = new.pane;
    let page = Page {
        is_blank: true,
        began_blank: true,
        start_scripts: new.start_scripts.clone(),
        zoom: 1.0,
        ..Default::default()
    };
    add(pane, page);
    let mut early = Vec::new();
    if let Some(user_agent) = new.user_agent {
        early.push((ToHelper::UserAgent { pane, user_agent }, Vec::new()));
    }
    if let Some(url) = new.url {
        early.push((ToHelper::Navigate { pane, url }, Vec::new()));
    }
    with(pane, |page| page.early = early);
    let size = (new.width, new.height);
    open(pane, &new.folder, new.window, size, &new.start_scripts);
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

fn open(
    pane: PaneId,
    folder: &str,
    window: isize,
    (width, height): (i32, i32),
    start_scripts: &[String],
) {
    let is_ending = IS_ENDING.with(|is_ending| *is_ending.borrow());
    let url = with(pane, |page| page.is_blank)
        .unwrap_or(false)
        .then(|| CefString::from("about:blank"));
    let mut profile = if is_ending { None } else { profile(folder) };
    let info = window_info(window, width, height);
    let made = profile.is_some()
        && info.is_some()
        && browser_host_create_browser(
            info.as_ref(),
            Some(&mut client::PageClient::new(pane)),
            url.as_ref(),
            Some(&BrowserSettings::default()),
            for_renderer(start_scripts).as_mut(),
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
    }
    say(ToApp::Created { pane });
    for (message, body) in early.unwrap_or_default() {
        act(pane, message, &body);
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

/// The app is done with the browser, or gone.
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
    open(pane, &folder, window, (200, 200), &[]);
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
