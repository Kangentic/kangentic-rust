use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::FutureExt as _;
use kangentic_browser_sessions::registry::guest_stores::{ViewportMechanism, ViewportSize};
use kangentic_port_fixtures::load;
use serde::Deserialize;

use super::*;
use crate::testing::recorded_outputs;

const PAGE: GuestId = 9;

type Log = Arc<Mutex<Vec<Value>>>;

fn note(log: &Log, what: Value) {
    lock(log).push(what);
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[expect(clippy::struct_excessive_bools, reason = "they are the recording's")]
struct Settings {
    no_host: bool,
    viewer: bool,
    live_link: bool,
    driven: bool,
    controlled: bool,
}

struct Host {
    log: Log,
    is_gone: AtomicBool,
}

impl PaneHost for Host {
    fn is_destroyed(&self) -> bool {
        self.is_gone.load(Ordering::SeqCst)
    }

    fn send(&self, channel: &str, values: &[Value]) {
        let mut entry = vec![json!("send"), json!(1), json!(channel)];
        entry.extend(values.iter().cloned());
        note(&self.log, Value::Array(entry));
    }
}

/// The page, and all the app keeps of it.
struct Page {
    log: Log,
    settings: Settings,
    host: Arc<Host>,
    zoom: Mutex<f64>,
    is_gone: AtomicBool,
}

impl Page {
    fn host(&self) -> Option<Arc<dyn PaneHost>> {
        (!self.settings.no_host).then(|| self.host.clone() as Arc<dyn PaneHost>)
    }

    fn note(&self, what: Value) {
        note(&self.log, what);
    }
}

impl PaneGuest for Page {
    fn id(&self) -> GuestId {
        PAGE
    }

    fn host(&self) -> Option<Arc<dyn PaneHost>> {
        self.host()
    }

    fn now(&self) -> i64 {
        0
    }

    fn mark_browser_guest(&self) {
        self.note(json!(["markBrowserGuest", PAGE]));
    }

    fn mark_artifact_viewer(&self) {
        self.note(json!(["markArtifactViewer", PAGE]));
    }

    fn track_crash(&self) {
        self.note(json!("trackGuestCrash"));
    }

    fn is_under_agent_control(&self) -> bool {
        self.settings.controlled
    }

    fn arm_passkeys(&self) {
        self.note(json!(["armGuest", "created"]));
    }

    fn release_agent_control(&self) {
        self.note(json!("releaseAgentControl"));
    }

    fn is_agent_driving(&self) -> bool {
        self.settings.driven
    }

    fn is_live_link(&self) -> bool {
        self.settings.live_link
    }

    fn zoom_factor(&self) -> f64 {
        *lock(&self.zoom)
    }

    fn set_zoom_factor(&self, factor: f64) {
        *lock(&self.zoom) = factor;
        self.note(json!(["setZoomFactor", Number::new(factor)]));
    }

    fn reload(&self) {
        self.note(json!(["reload", PAGE]));
    }

    fn update_url(&self, url: &str) {
        self.note(json!(["registry.updateUrl", PAGE, url]));
    }

    fn retire_page_that_closed_itself(&self) {
        self.note(json!(["retirePageThatClosedItself", PAGE]));
    }

    fn forget(&self) {
        self.note(json!(["registry.unregister", PAGE]));
        self.note(json!(["forgetLiveLinkGuest", PAGE]));
    }
}

impl GuestNews for Page {
    fn is_destroyed(&self, _guest: GuestId) -> bool {
        self.is_gone.load(Ordering::SeqCst)
    }

    fn host(&self, _guest: GuestId) -> Option<Arc<dyn PaneHost>> {
        self.host()
    }

    fn announce_lane_drive(&self, guest: GuestId) {
        self.note(json!(["announceLaneDrive", guest]));
    }

    fn agent_input_reason(&self, _guest: GuestId, is_active: bool) -> Option<String> {
        is_active.then(|| "why".to_owned())
    }
}

struct Popups {
    log: Log,
    /// The box ends without an answer, as it does when its window is closed.
    box_fails: bool,
}

impl PopupApp for Popups {
    fn parent_window(&self) -> Option<PopupParent> {
        None
    }

    fn is_agent_driving(&self) -> bool {
        false
    }

    fn show_message(
        &self,
        _popup: &Rc<dyn PopupWindow>,
        message: MessageBox,
    ) -> LocalBoxFuture<'static, Result<usize, StepError>> {
        note(&self.log, json!(["showMessageBox", message]));
        Box::pin(std::future::ready(if self.box_fails {
            Err("the window is gone".into())
        } else {
            Ok(0)
        }))
    }

    fn open_external(&self, url: &str) -> LocalBoxFuture<'static, Result<(), StepError>> {
        note(&self.log, json!(["openExternal", url]));
        Box::pin(std::future::ready(Ok(())))
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        task.now_or_never().unwrap();
    }
}

struct Popup;

impl PopupWindow for Popup {
    fn is_destroyed(&self) -> bool {
        false
    }

    fn web_contents_id(&self) -> u32 {
        20
    }

    fn url(&self) -> String {
        String::new()
    }

    fn set_title(&self, _title: &str) {}

    fn zoom_factor(&self) -> f64 {
        1.0
    }

    fn set_zoom_factor(&self, _factor: f64) {}

    fn reload(&self) {}
}

fn pointer(input: &Value) -> Option<PointerInput> {
    let button = match input["button"].as_str() {
        Some("back") => Some(SideButton::Back),
        Some("forward") => Some(SideButton::Forward),
        _ => None,
    };
    match input["type"].as_str().unwrap() {
        "mouseDown" => Some(PointerInput::Down(button)),
        "mouseUp" => Some(PointerInput::Up(button)),
        "mouseLeave" => Some(PointerInput::Leave),
        _ => None,
    }
}

fn viewport(size: &Value) -> ViewportOverride {
    let part = |name: &str| ViewportSize {
        width: size[name]["width"].as_f64().unwrap(),
        height: size[name]["height"].as_f64().unwrap(),
    };
    assert_eq!(size["mechanism"], "device-emulation");
    ViewportOverride {
        session_id: size["sessionId"].as_str().map(str::to_owned),
        mechanism: ViewportMechanism::DeviceEmulation,
        requested: part("requested"),
        measured: part("measured"),
        device_scale_factor: size["deviceScaleFactor"].as_f64().unwrap(),
        zoom_before: size["zoomBefore"].as_f64().unwrap(),
        applied_at: size["appliedAt"].as_str().unwrap().to_owned(),
    }
}

/// These belong to the browser engine here, or go with the page when it is made.
const DONE_ELSEWHERE: [&str; 3] = [
    "applyBrowserUserAgent",
    "setWindowOpenHandler",
    "installEmbeddedBrowserSessionPolicy",
];

/// Numbers written `1` in the recording are `1.0` here.
fn with_plain_numbers(notes: Vec<Value>) -> Value {
    serde_json::from_str::<Value>(
        &json!(notes)
            .to_string()
            .replace(".0}", "}")
            .replace(".0,", ","),
    )
    .unwrap()
}

fn run(platform: Platform, recording: &str) {
    let cases = load(env!("CARGO_MANIFEST_DIR"), recording);
    for (case, output) in cases.iter().zip(recorded_outputs(recording)) {
        let given: Value = case.argument(0);
        if given["kind"] == "window" {
            // The rules of the app's own page: `pane_start_address` and `open_external_window`.
            continue;
        }
        let settings: Settings = serde_json::from_value(given).unwrap();
        let log = Log::default();
        let host = Arc::new(Host {
            log: log.clone(),
            is_gone: AtomicBool::new(false),
        });
        let page = Arc::new(Page {
            log: log.clone(),
            settings: settings.clone(),
            host: host.clone(),
            zoom: Mutex::new(1.0),
            is_gone: AtomicBool::new(false),
        });
        let taken = || std::mem::take(&mut *lock(&log));
        let rules = GuestRules::new(page.clone(), platform, settings.viewer);
        let popups = PanePopups::new(Rc::new(Popups {
            log: log.clone(),
            box_fails: false,
        }));
        let popup: Rc<dyn PopupWindow> = Rc::new(Popup);
        let mut seen = vec![with_plain_numbers(taken())];
        for action in case.argument::<Vec<Vec<Value>>>(1) {
            let first = action.get(1).cloned().unwrap_or_default();
            let second = action.get(2).cloned().unwrap_or_default();
            match (
                action[0].as_str().unwrap(),
                first.as_str().unwrap_or_default(),
            ) {
                ("page", "input-event") => {
                    if let Some(input) = pointer(&second) {
                        rules.pointer(input);
                    }
                }
                ("page", "before-input-event") => {
                    if rules.takes_key(&serde_json::from_value(second).unwrap()) {
                        // The original refuses the key before it does anything with it.
                        let mut notes = lock(&log);
                        let place = notes
                            .iter()
                            .filter(|note| **note == "releaseAgentControl")
                            .count();
                        notes.insert(place, json!("preventDefault"));
                    }
                }
                ("page", "zoom-changed") => rules.wheel_zoomed(if second == "in" {
                    ZoomDirection::In
                } else {
                    ZoomDirection::Out
                }),
                ("page", "did-navigate") => rules.navigated(second.as_str().unwrap()),
                ("page", "close") => rules.closed_itself(),
                ("page", "destroyed") => rules.destroyed(),
                ("navigate", address) => {
                    if !rules.may_navigate(address) {
                        note(&log, json!("preventDefault"));
                    }
                }
                ("host gone", _) => host.is_gone.store(true, Ordering::SeqCst),
                ("gone", _) => page.is_gone.store(true, Ordering::SeqCst),
                ("agent input", _) => agent_input_sender(page.clone())(PAGE, first == true),
                ("viewport", _) => {
                    let size = (!first.is_null()).then(|| viewport(&first));
                    viewport_override_sender(page.clone())(PAGE, size.as_ref());
                }
                ("budget", _) => note(&log, json!(["budget", popups.has_popup_budget()])),
                ("grant", _) => popups.popup_granted(),
                ("opened", _) => popups.popup_opened(&popup),
                ("popup closed", _) => popups.popup_closed(popup.web_contents_id()),
                ("refused", _) => popups.show_sign_in_refusal(
                    &popup,
                    EmbeddedSignInRefusal {
                        provider: "Google",
                        sign_in_url: first["signInUrl"].as_str().unwrap().to_owned(),
                    },
                ),
                other => panic!("the recording has a step {other:?}"),
            }
            seen.push(with_plain_numbers(taken()));
        }
        let mut expected: Vec<Vec<Value>> = serde_json::from_value(output).unwrap();
        for notes in &mut expected {
            notes.retain(|entry| {
                let name = entry.as_str().or_else(|| entry[0].as_str());
                !name.is_some_and(|name| DONE_ELSEWHERE.contains(&name))
            });
        }
        assert_eq!(
            json!(seen),
            json!(expected),
            "{:?}",
            case.argument::<Value>(0)
        );
    }
}

// runs-here: the page and its window are fakes, and `run` shares its name with a function the scan suspects
#[test]
fn treats_a_page_as_the_original() {
    run(Platform::Linux, "pane-page-linux");
    run(Platform::MacOs, "pane-page-darwin");
}

#[test]
fn a_box_whose_popup_is_closed_opens_no_browser() {
    let log = Log::default();
    let popups = PanePopups::new(Rc::new(Popups {
        log: log.clone(),
        box_fails: true,
    }));
    let popup: Rc<dyn PopupWindow> = Rc::new(Popup);
    popups.show_sign_in_refusal(
        &popup,
        EmbeddedSignInRefusal {
            provider: "Google",
            sign_in_url: "https://accounts.example.com/signin".to_owned(),
        },
    );
    let done = lock(&log);
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0][0], "showMessageBox");
}

#[test]
fn opens_only_web_pages_in_a_pane() {
    let mut checked = 0;
    let cases = load(env!("CARGO_MANIFEST_DIR"), "pane-page-linux");
    for (case, output) in cases.iter().zip(recorded_outputs("pane-page-linux")) {
        if case.argument::<Value>(0)["kind"] != "window" {
            continue;
        }
        for (index, action) in case.argument::<Vec<Vec<Value>>>(1).iter().enumerate() {
            let address = action[2]["src"].as_str().unwrap();
            assert_eq!(output[index + 1][0][2]["src"], pane_start_address(address));
            checked += 1;
        }
    }
    assert_eq!(checked, 5);
}

// runs-here: it only names a key.
#[test]
fn the_cmd_key_of_a_pane_reaches_the_shortcuts() {
    let key = guest_key(&KeyPress {
        virtual_key: 0x52,
        control: false,
        shift: false,
        alt: false,
        meta: true,
        is_repeat: false,
    });
    assert!(key.meta && !key.control);
    assert!(AppShortcuts.matches_combo(&key, "Mod+R", true));
    assert!(!AppShortcuts.matches_combo(&key, "Mod+R", false));
}

fn press(virtual_key: u32, control: bool, shift: bool) -> GuestKeyInput {
    guest_key(&KeyPress {
        virtual_key,
        control,
        shift,
        alt: false,
        meta: false,
        is_repeat: false,
    })
}

/// The names a terminal knows, which `encode_terminal_key` turns into what the key writes there.
#[test]
fn names_the_keys_of_a_terminal() {
    let keys = [
        (0x08, "Backspace", "\u{7f}"),
        (0x09, "Tab", "\t"),
        (0x0D, "Enter", "\r"),
        (0x1B, "Escape", "\u{1b}"),
        (0x21, "PageUp", "\u{1b}[5~"),
        (0x22, "PageDown", "\u{1b}[6~"),
        (0x23, "End", "\u{1b}[F"),
        (0x24, "Home", "\u{1b}[H"),
        (0x25, "ArrowLeft", "\u{1b}[D"),
        (0x26, "ArrowUp", "\u{1b}[A"),
        (0x27, "ArrowRight", "\u{1b}[C"),
        (0x28, "ArrowDown", "\u{1b}[B"),
        (0x2E, "Delete", "\u{1b}[3~"),
    ];
    for (virtual_key, name, written) in keys {
        let key = press(virtual_key, false, false).key;
        assert_eq!(key, name);
        let (control, alt, meta) = (false, false, false);
        let sequence = encode_terminal_key(&TerminalKey {
            key,
            control,
            alt,
            meta,
        });
        assert_eq!(sequence.as_deref(), Some(written), "{name}");
    }
}

#[test]
fn knows_the_shortcuts_of_a_windows_page() {
    let log = Log::default();
    let page = Arc::new(Page {
        log: log.clone(),
        settings: Settings::default(),
        host: Arc::new(Host {
            log: log.clone(),
            is_gone: AtomicBool::new(false),
        }),
        zoom: Mutex::new(1.0),
        is_gone: AtomicBool::new(false),
    });
    let rules = GuestRules::new(page, Platform::Windows, false);
    let done = |input: &GuestKeyInput| {
        lock(&log).clear();
        let is_taken = rules.takes_key(input);
        (is_taken, lock(&log).last().cloned().unwrap())
    };
    let inspect = json!(["send", 1, "browser:paneShortcut", PAGE, "browser.inspect"]);
    assert_eq!(done(&press(0x43, true, true)), (true, inspect));
    assert_eq!(
        done(&press(0x52, true, false)),
        (true, json!(["reload", PAGE]))
    );
    assert_eq!(
        done(&press(0x74, false, false)),
        (true, json!(["reload", PAGE]))
    );
    // Ctrl+C, and a key that has no name here.
    assert_eq!(
        done(&press(0x43, true, false)),
        (false, json!("releaseAgentControl"))
    );
    assert_eq!(
        done(&press(0x70, false, false)),
        (false, json!("releaseAgentControl"))
    );
    assert_eq!(press(0x1B, false, false).key, "Escape");

    lock(&log).clear();
    rules.pane_event(&PaneEvent::Focused);
    rules.pane_event(&PaneEvent::ZoomChanged { factor: 1.5 });
    rules.pane_event(&PaneEvent::CloseRequested);
    let expected = [
        json!("releaseAgentControl"),
        json!(["send", 1, "browser:zoomChanged", 1.5, PAGE]),
        json!(["retirePageThatClosedItself", PAGE]),
    ];
    assert_eq!(*lock(&log), expected);
}

fn quiet_page() -> (Arc<Page>, Log) {
    let log = Log::default();
    let host = Arc::new(Host {
        log: log.clone(),
        is_gone: AtomicBool::new(false),
    });
    let page = Arc::new(Page {
        log: log.clone(),
        settings: Settings::default(),
        host,
        zoom: Mutex::new(1.0),
        is_gone: AtomicBool::new(false),
    });
    (page, log)
}

#[test]
fn a_release_of_the_main_mouse_button_tells_nothing() {
    let (page, log) = quiet_page();
    let rules = GuestRules::new(page, Platform::Windows, false);
    lock(&log).clear();
    rules.pointer(PointerInput::Up(None));
    assert!(lock(&log).is_empty());
}

/// What a pane tells of where it goes and of its end.
#[test]
fn a_pane_that_navigates_or_closes_is_written_down() {
    let (page, log) = quiet_page();
    let rules = GuestRules::new(page, Platform::Windows, false);
    lock(&log).clear();
    rules.pane_event(&PaneEvent::NavigationCommitted {
        url: "https://example.com/".to_owned(),
        is_error_page: false,
    });
    rules.pane_event(&PaneEvent::Closed);
    let done = lock(&log);
    let moved = json!(["registry.updateUrl", PAGE, "https://example.com/"]);
    assert!(done.contains(&moved), "{done:?}");
    assert!(done.contains(&json!(["registry.unregister", PAGE])));
}

/// The browser only says that somebody turned the wheel with Ctrl held.
#[test]
fn a_step_of_the_wheel_zooms_the_page_of_a_pane() {
    let (page, log) = quiet_page();
    let rules = GuestRules::new(page, Platform::Windows, false);
    for (is_in, factor) in [(true, 1.1), (false, 1.0)] {
        lock(&log).clear();
        rules.pane_event(&PaneEvent::WheelZoomed { is_in });
        let told = json!(["send", 1, "browser:zoomChanged", Number::new(factor), PAGE]);
        assert!(lock(&log).contains(&told), "{:?}", lock(&log));
    }
}

#[test]
fn a_size_for_a_page_that_is_gone_is_told_to_no_pane() {
    let (page, log) = quiet_page();
    page.is_gone.store(true, Ordering::SeqCst);
    viewport_override_sender(page)(PAGE, None);
    assert!(lock(&log).is_empty());
}

/// Opens nothing, and says that an agent drives its pane.
struct Refuses(Log);

impl PopupApp for Refuses {
    fn parent_window(&self) -> Option<PopupParent> {
        None
    }

    fn is_agent_driving(&self) -> bool {
        true
    }

    fn show_message(
        &self,
        _popup: &Rc<dyn PopupWindow>,
        _message: MessageBox,
    ) -> LocalBoxFuture<'static, Result<usize, StepError>> {
        Box::pin(std::future::ready(Ok(OPEN_IN_BROWSER)))
    }

    fn open_external(&self, url: &str) -> LocalBoxFuture<'static, Result<(), StepError>> {
        note(&self.0, json!(["openExternal", url]));
        Box::pin(std::future::ready(Err("no browser".into())))
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        task.now_or_never().unwrap();
    }
}

#[test]
fn a_popup_of_a_pane_that_an_agent_drives_is_known_as_one() {
    let popups = PanePopups::new(Rc::new(Refuses(Log::default())));
    assert!(popups.is_agent_driving());
}

#[test]
fn a_sign_in_page_that_does_not_open_is_written_to_the_log() {
    let (_listening, lines) = crate::testing::listen();
    let log = Log::default();
    let popups = PanePopups::new(Rc::new(Refuses(log.clone())));
    let popup: Rc<dyn PopupWindow> = Rc::new(Popup);
    popups.show_sign_in_refusal(
        &popup,
        EmbeddedSignInRefusal {
            provider: "Google",
            sign_in_url: "https://accounts.example.com/signin".to_owned(),
        },
    );
    assert_eq!(lock(&log).len(), 1);
    let lines = lines.lock().unwrap();
    let told = "[WINDOW_OPEN] shell.openExternal failed for https://accounts.example.com/signin \
                no browser";
    assert!(lines.iter().any(|line| line == told), "{lines:?}");
}
