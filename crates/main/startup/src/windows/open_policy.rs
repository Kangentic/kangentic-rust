//! What happens when a page asks for a new window (`window-open-policy.ts`).
//!
//! The app's own pages never get one: a link opens in the user's browser. A page in a Browser pane gets a real window,
//! because signing in with another site needs one that shares the pane's cookies and can talk to its opener.

use std::sync::LazyLock;

use kangentic_browser_sessions::cookies::loopback::is_loopback_host;
use kangentic_i18n::t;
use kangentic_pop_out::Rect;
use kangentic_shared_domain::browser::{
    EMBEDDED_BROWSER_SCHEMES, EXTERNAL_OPEN_SCHEMES, is_allowed_external_url,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use regex::Regex;
use serde::Serialize;
use url::Url;

/// `createExternalWindowOpenHandler(openExternal)`: the app's own page asked for a window. It never gets one. The
/// answer is the work that opens the address in the user's browser, to run after the page was told no.
pub fn open_external_window<Opened, Failure>(
    url: String,
    open_external: impl FnOnce(String) -> Opened,
) -> Option<impl Future<Output = ()>>
where
    Opened: Future<Output = Result<(), Failure>>,
    Failure: std::fmt::Display,
{
    if !is_allowed_external_url(&url, &EXTERNAL_OPEN_SCHEMES) {
        tracing::warn!("[WINDOW_OPEN] Denied window.open for disallowed URL: {url}");
        return None;
    }
    Some(async move {
        if let Err(error) = open_external(url.clone()).await {
            tracing::warn!("[WINDOW_OPEN] shell.openExternal failed for {url} {error}");
        }
    })
}

/// How many windows the page of one pane may have open.
pub const MAX_LIVE_POPUPS_PER_PANE: usize = 4;

const DEFAULT_POPUP_SIZE: (f64, f64) = (520.0, 680.0);
const MIN_POPUP_SIZE: (f64, f64) = (360.0, 400.0);
const MAX_POPUP_SIZE: (f64, f64) = (1400.0, 1000.0);
const MAX_TITLE_SEGMENT_LENGTH: usize = 80;

/// The last part of a path, as text for a title. A page picks it, so it loses what could change how the title reads.
fn last_path_segment_for_title(path: &str) -> Option<String> {
    static UNSEEN: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").ok());

    let raw = path.rsplit('/').find(|segment| !segment.is_empty())?;
    let decoded = js::decode_uri_component(raw).unwrap_or_else(|| raw.to_owned());
    let seen = UNSEEN.as_ref()?.replace_all(&decoded, "");
    let clean = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        return None;
    }
    if clean.chars().count() <= MAX_TITLE_SEGMENT_LENGTH {
        return Some(clean);
    }
    let start: String = clean.chars().take(MAX_TITLE_SEGMENT_LENGTH).collect();
    Some(format!("{start}..."))
}

/// `popupWindowTitleForUrl(rawUrl)`. The title says whose page it is. Only a page of this computer adds the last part
/// of its path, because anywhere else that could read as a second site.
#[must_use]
pub fn popup_window_title_for_url(raw_url: &str) -> String {
    let parsed = Url::parse(raw_url).ok();
    let page = parsed.as_ref().and_then(|url| Some((url, url.host_str()?)));
    let Some((url, host_name)) = page.filter(|(url, _)| matches!(url.scheme(), "http" | "https"))
    else {
        return t!("Unknown site");
    };
    let host = match url.port() {
        Some(port) => format!("{host_name}:{port}"),
        None => host_name.to_owned(),
    };
    if is_loopback_host(host_name) {
        return match last_path_segment_for_title(url.path()) {
            Some(segment) => format!("{host} - {segment}"),
            None => host,
        };
    }
    if url.scheme() == "https" {
        host
    } else {
        t!("Not secure - {host}", host = host)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PopupShortcut {
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Reload,
}

/// `popupShortcutForInput(input)`
#[must_use]
pub fn popup_shortcut_for_input(input: &super::PopupKey) -> Option<PopupShortcut> {
    if !input.is_key_down || input.is_composing {
        return None;
    }
    if input.key == "F5" {
        return Some(PopupShortcut::Reload);
    }
    if input.alt || !(input.control || input.meta) {
        return None;
    }
    match input.key.as_str() {
        "=" | "+" => Some(PopupShortcut::ZoomIn),
        "-" => Some(PopupShortcut::ZoomOut),
        "0" => Some(PopupShortcut::ZoomReset),
        "r" | "R" => Some(PopupShortcut::Reload),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PopupBounds {
    pub width: Number,
    pub height: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<Number>,
}

/// `popupBoundsFromFeatures(features, parentBounds)`: the size the page asked for, within limits, in the middle of the
/// window it came from. Where the page wants it is ignored, so it cannot cover something with it.
#[must_use]
pub fn popup_bounds_from_features(features: &str, parent: Option<Rect>) -> PopupBounds {
    static WIDTH: LazyLock<Option<Regex>> = LazyLock::new(|| feature("width"));
    static HEIGHT: LazyLock<Option<Regex>> = LazyLock::new(|| feature("height"));

    fn feature(name: &str) -> Option<Regex> {
        // JavaScript's `\s`, which has U+FEFF and not U+0085.
        const SPACES: &str = r"[\s\u{FEFF}--\u{85}]*";
        Regex::new(&format!(
            "(?i)(?:^|,){SPACES}{name}{SPACES}={SPACES}([0-9]+)"
        ))
        .ok()
    }
    let read = |pattern: &Option<Regex>| {
        let digits = pattern.as_ref()?.captures(features)?.get(1)?;
        let value: f64 = digits.as_str().parse().ok()?;
        value.is_finite().then_some(value)
    };
    let width = read(&WIDTH)
        .unwrap_or(DEFAULT_POPUP_SIZE.0)
        .clamp(MIN_POPUP_SIZE.0, MAX_POPUP_SIZE.0);
    let height = read(&HEIGHT)
        .unwrap_or(DEFAULT_POPUP_SIZE.1)
        .clamp(MIN_POPUP_SIZE.1, MAX_POPUP_SIZE.1);
    let middle = |start: f64, room: f64, size: f64| {
        Number::new(js::round(start.max(start + (room - size) / 2.0)))
    };
    PopupBounds {
        width: Number::new(width),
        height: Number::new(height),
        x: parent.map(|parent| middle(parent.x, parent.width, width)),
        y: parent.map(|parent| middle(parent.y, parent.height, height)),
    }
}

/// What a page asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowOpenDetails {
    pub url: String,
    /// The third argument of `window.open`.
    pub features: String,
    /// `background-tab` is a click with the middle button.
    pub disposition: String,
}

/// The app's window a pane is in. The pane's popup belongs to it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupParent {
    /// Which window, by the number of its page.
    pub web_contents_id: u32,
    pub bounds: Rect,
}

/// What a pane knows when its page asks for a window.
pub trait PaneOpenPolicy {
    /// `None` when there is no such window, or it is gone.
    fn parent_window(&self) -> Option<PopupParent>;

    /// Fewer than [`MAX_LIVE_POPUPS_PER_PANE`] are open or granted.
    fn has_popup_budget(&self) -> bool;

    fn is_agent_driving(&self) -> bool;

    /// Counts one, before its window exists. Two asked for at once then both count.
    fn popup_granted(&self);
}

/// The rights of the page in a popup: those of the pane it came from, and no pane of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "they are the switches of the browser engine"
)]
pub struct PopupWebPreferences {
    pub node_integration: bool,
    pub context_isolation: bool,
    pub sandbox: bool,
    /// Runs the pane's preload script in the frames of the page too, as the pane does.
    pub node_integration_in_sub_frames: bool,
    pub web_security: bool,
    pub webview_tag: bool,
    /// The zoom of this window is not that of every page of the same site.
    pub zoom_mode: &'static str,
}

/// The window to make. It uses the very session of the pane, never one made anew by name: the page behind it has to
/// find the pane's cookies. It closes with the page that opened it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PopupWindowOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    pub modal: bool,
    #[serde(flatten)]
    pub bounds: PopupBounds,
    pub min_width: Number,
    pub min_height: Number,
    pub frame: bool,
    pub auto_hide_menu_bar: bool,
    pub title: String,
    pub background_color: &'static str,
    pub web_preferences: PopupWebPreferences,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowOpenAnswer {
    Deny,
    Allow(Box<PopupWindowOptions>),
}

impl WindowOpenAnswer {
    /// `createWebviewWindowOpenHandler(policy)`: a page in a Browser pane, or in a popup of one, asked for a window.
    #[must_use]
    pub fn for_pane(details: &WindowOpenDetails, policy: &(impl PaneOpenPolicy + ?Sized)) -> Self {
        let url = &details.url;
        if !is_allowed_external_url(url, &EMBEDDED_BROWSER_SCHEMES) {
            tracing::warn!("[WINDOW_OPEN] Denied webview popup for disallowed URL: {url}");
            return Self::Deny;
        }
        if details.disposition == "background-tab" && policy.is_agent_driving() {
            tracing::warn!("[WINDOW_OPEN] Denied webview background tab during an agent drive");
            return Self::Deny;
        }
        if !policy.has_popup_budget() {
            tracing::warn!(
                "[WINDOW_OPEN] Denied webview popup, pane is at its live popup limit: {url}"
            );
            return Self::Deny;
        }
        let parent = policy.parent_window();
        policy.popup_granted();
        Self::Allow(Box::new(PopupWindowOptions {
            parent: parent.map(|parent| parent.web_contents_id),
            modal: false,
            bounds: popup_bounds_from_features(
                &details.features,
                parent.map(|parent| parent.bounds),
            ),
            min_width: Number::new(MIN_POPUP_SIZE.0),
            min_height: Number::new(MIN_POPUP_SIZE.1),
            frame: true,
            auto_hide_menu_bar: true,
            title: popup_window_title_for_url(url),
            background_color: "#ffffff",
            web_preferences: PopupWebPreferences {
                node_integration: false,
                context_isolation: true,
                sandbox: true,
                node_integration_in_sub_frames: true,
                web_security: true,
                webview_tag: false,
                zoom_mode: "isolated",
            },
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::PopupKey;
    use super::*;
    use futures_util::FutureExt as _;
    use kangentic_port_fixtures::load;
    use serde_json::{Value, json};
    use std::cell::RefCell;

    #[test]
    fn opens_a_link_of_the_app_in_the_users_browser() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "external-window-open") {
            let opened = RefCell::new(Vec::new());
            let work = open_external_window(case.argument(0), |url| {
                opened.borrow_mut().push(url);
                std::future::ready(Err::<(), _>("no browser"))
            });
            let before = opened.borrow().len();
            if let Some(work) = work {
                work.now_or_never().unwrap();
            }
            case.assert_returns(&json!({ "before": before, "opened": opened.take() }));
        }
    }

    #[test]
    fn titles_a_popup_by_whose_page_it_is() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "popup-title") {
            case.assert_returns(&popup_window_title_for_url(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn places_a_popup_and_reads_its_keys() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "popup-bounds") {
            let parent: Option<[f64; 4]> = case.argument(1);
            let parent = parent.map(|[x, y, width, height]| Rect {
                x,
                y,
                width,
                height,
            });
            case.assert_returns(&popup_bounds_from_features(
                &case.argument::<String>(0),
                parent,
            ));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "popup-shortcut") {
            case.assert_returns(&popup_shortcut_for_input(&PopupKey::from_recording(
                &case.argument(0),
            )));
        }
    }

    struct Pane {
        parent: bool,
        budget: bool,
        driving: bool,
        granted: RefCell<usize>,
    }

    impl PaneOpenPolicy for Pane {
        fn parent_window(&self) -> Option<PopupParent> {
            self.parent.then_some(PopupParent {
                web_contents_id: 3,
                bounds: Rect {
                    x: 100.0,
                    y: 50.0,
                    width: 1600.0,
                    height: 900.0,
                },
            })
        }

        fn has_popup_budget(&self) -> bool {
            self.budget
        }

        fn is_agent_driving(&self) -> bool {
            self.driving
        }

        fn popup_granted(&self) {
            *self.granted.borrow_mut() += 1;
        }
    }

    #[test]
    fn gives_the_page_of_a_pane_a_window() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "pane-window-open") {
            let details = WindowOpenDetails {
                url: case.argument(0),
                disposition: case.argument(1),
                features: "width=600,height=700".to_owned(),
            };
            let state: String = case.argument(2);
            let pane = Pane {
                // A window that is gone is no window, which the trait has no second answer for.
                parent: state != "no parent" && state != "parent gone",
                budget: state != "no budget",
                driving: state == "driving",
                granted: RefCell::new(0),
            };
            let options = match WindowOpenAnswer::for_pane(&details, &pane) {
                WindowOpenAnswer::Deny => Value::Null,
                WindowOpenAnswer::Allow(options) => json!(options),
            };
            case.assert_returns(
                &json!({ "options": options, "granted": pane.granted.into_inner() }),
            );
        }
    }

    #[test]
    fn an_address_that_does_not_open_is_written_to_the_log() {
        use futures_util::FutureExt as _;

        let (_listening, lines) = crate::testing::listen();
        let work = open_external_window("https://example.com/".to_owned(), |_| {
            std::future::ready(Err::<(), _>("no browser"))
        });
        work.unwrap().now_or_never().unwrap();
        let lines = lines.lock().unwrap();
        let told = "[WINDOW_OPEN] shell.openExternal failed for https://example.com/ no browser";
        assert!(lines.iter().any(|line| line == told), "{lines:?}");
    }
}
