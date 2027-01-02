//! What Chromium says about a page, turned into events for the app and into questions to it.

use std::cell::Cell;
use std::rc::Rc;

use cef::*;
use kangentic_browser_pane::{
    CertificateAnswer, DialogKind, KeyPress, NavigationError, PaneEvent, PermissionKind,
    PermissionRequest, ProcessFailure, ProcessFailureReason, ProcessKind, certificate_answer,
};

use super::page::{self, tell, with};
use super::{asks, owned, path_text, say, text};
use crate::link::{Answer, PaneId, PopupStart, Question, TitleArea, ToApp};
use crate::loads::navigation_error;
use crate::rights::prompt_kinds;

wrap_client! {
    pub(super) struct PageClient {
        pane: PaneId,
    }

    impl Client {
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(NoMenu::new())
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Display::new(self.pane))
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(Downloads::new(self.pane))
        }
        /// A page of a pane has no title bar and tells the app of no file.
        fn drag_handler(&self) -> Option<DragHandler> {
            page::is_own(self.pane).then(|| Drags::new(self.pane))
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(Focus::new(self.pane))
        }
        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(Keys::new(self.pane))
        }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(Dialogs::new(self.pane))
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(LifeSpan::new(self.pane))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Loading::new(self.pane))
        }
        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(Permissions::new(self.pane))
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requests::new(self.pane))
        }
        fn on_process_message_received(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> i32 {
            let Some(message) = message else { return 0 };
            match owned(&message.name()).as_str() {
                super::own::CALLED => {
                    super::own::called(self.pane, frame, message);
                    return 1;
                }
                // Fingers that pinch a touchpad come to a page as a wheel with Ctrl too, and nobody holds the key then.
                #[cfg(not(target_os = "macos"))]
                super::renderer::WHEEL_ZOOMED => {
                    let turned = message.argument_list().map_or(0.0, |list| list.double(0));
                    if super::system::holds_control() {
                        let zooms = page::zooms(self.pane, turned);
                        for _ in 0..zooms.unsigned_abs() {
                            tell(self.pane, PaneEvent::WheelZoomed { is_in: zooms > 0 });
                        }
                    }
                    return 1;
                }
                super::renderer::DOM_READY => {}
                _ => return 0,
            }
            // The blank document a pane starts with says it too, and its word can come late.
            if with(self.pane, |page| page.loads.has_page()) == Some(true) {
                tell(self.pane, PaneEvent::DomReady);
            }
            1
        }
    }
}

wrap_navigation_entry_visitor! {
    // Looks whether the first page of the history is a blank one and the second is the one shown.
    pub(super) struct FirstEntries {
        is_after_blank: Rc<Cell<bool>>,
    }

    impl NavigationEntryVisitor {
        fn visit(&self, entry: Option<&mut NavigationEntry>, current: i32, index: i32, _total: i32) -> i32 {
            if index == 0 {
                return i32::from(entry.is_some_and(|entry| owned(&entry.url()) == "about:blank"));
            }
            self.is_after_blank.set(current != 0);
            0
        }
    }
}

wrap_dev_tools_message_observer! {
    pub(super) struct DevTools {
        pane: PaneId,
    }

    impl DevToolsMessageObserver {
        fn on_dev_tools_message(&self, _browser: Option<&mut Browser>, message: Option<&[u8]>) -> i32 {
            page::devtools(self.pane, message.unwrap_or_default());
            1
        }
    }
}

wrap_drag_handler! {
    struct Drags {
        pane: PaneId,
    }

    impl DragHandler {
        fn on_drag_enter(
            &self,
            _browser: Option<&mut Browser>,
            drag_data: Option<&mut DragData>,
            _mask: DragOperationsMask,
        ) -> i32 {
            let mut paths = CefStringList::new();
            if let Some(data) = drag_data {
                data.file_paths(Some(&mut paths));
            }
            // Without a file too, so that nothing dropped now gets the path of an earlier one.
            let files = paths.into_iter().map(Into::into).collect();
            say(ToApp::Dragged { pane: self.pane, files });
            0
        }

        fn on_draggable_regions_changed(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            regions: Option<&[DraggableRegion]>,
        ) {
            if frame.is_none_or(|frame| frame.is_main() == 0) {
                return;
            }
            let areas = regions.unwrap_or_default().iter().map(|region| TitleArea {
                moves: region.draggable != 0,
                x: region.bounds.x,
                y: region.bounds.y,
                width: region.bounds.width,
                height: region.bounds.height,
            });
            let scale = display_get_primary().map_or(1.0, |display| display.device_scale_factor());
            say(ToApp::TitleBar { pane: self.pane, areas: areas.collect(), scale: scale.into() });
        }
    }
}

wrap_context_menu_handler! {
    struct NoMenu;

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            if let Some(model) = model {
                model.clear();
            }
        }
    }
}

wrap_life_span_handler! {
    struct LifeSpan {
        pane: PaneId,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            user_gesture: i32,
            popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            let size = popup_features.and_then(|features| {
                let is_set = features.width_set != 0 && features.height_set != 0;
                let length = |length| u32::try_from(length).ok();
                is_set.then_some((length(features.width)?, length(features.height)?))
            });
            let question = Question::Popup {
                url: text(target_url),
                is_user_initiated: user_gesture != 0,
                size,
            };
            let Answer::Popup { pane, window, width, height, start } = asks::now(self.pane, question) else {
                return 1;
            };
            // The app kept it, and says only later what it starts with. Its first page is this one, so until then it
            // has what the page that opened it has.
            let start = start.or_else(|| with(self.pane, |page| PopupStart {
                user_agent: page.user_agent.clone(),
                start_scripts: page.start_scripts.clone(),
            }));
            let PopupStart { user_agent, start_scripts } = start.unwrap_or_default();
            // Its window can be gone again, and then so is the popup for the app.
            let Some(info) = page::window_info(window, width, height) else {
                return 1;
            };
            if let Some(extra_info) = extra_info {
                *extra_info = page::for_renderer(&start_scripts, None);
            }
            if let Some(window_info) = window_info {
                *window_info = info;
            }
            if let Some(client) = client {
                *client = Some(PageClient::new(pane));
            }
            page::add_popup(pane, start_scripts, user_agent);
            0
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                page::created(self.pane, browser.clone());
            }
        }

        fn do_close(&self, _browser: Option<&mut Browser>) -> i32 {
            i32::from(!page::may_close(self.pane))
        }

        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            page::gone(self.pane);
        }
    }
}

wrap_request_handler! {
    struct Requests {
        pane: PaneId,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: i32,
            is_redirect: i32,
        ) -> i32 {
            let (Some(frame), Some(request)) = (frame, request) else { return 0 };
            let is_closing = with(self.pane, |page| page.is_closing) == Some(true);
            if frame.is_main() == 0 || is_closing || page::is_blank(self.pane) {
                return 0;
            }
            let (url, is_redirect) = (owned(&request.url()), is_redirect != 0);
            // The app's own page stays at its address, and nobody has to be asked for that.
            let is_allowed = if page::is_own(self.pane) {
                page::is_at_home(self.pane, &url)
            } else {
                let question = Question::Navigation {
                    url: url.clone(),
                    is_user_initiated: user_gesture != 0,
                    is_redirect,
                };
                asks::now(self.pane, question) == Answer::Yes
            };
            if is_allowed {
                if let Some(event) = with(self.pane, |page| page.loads.start(&url, is_redirect)) {
                    tell(self.pane, event);
                }
                return 0;
            }
            with(self.pane, |page| page.loads.refuse(&url, is_redirect));
            1
        }

        fn on_open_urlfrom_tab(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            user_gesture: i32,
        ) -> i32 {
            let question = Question::Link {
                url: text(target_url),
                is_user_initiated: user_gesture != 0,
            };
            asks::later(self.pane, question, |_| {});
            1
        }

        /// Electron answers no when the app does not ask for the event, and then shows the server's own page.
        fn auth_credentials(
            &self,
            _browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            _is_proxy: i32,
            _host: Option<&CefString>,
            _port: i32,
            _realm: Option<&CefString>,
            _scheme: Option<&CefString>,
            callback: Option<&mut AuthCallback>,
        ) -> i32 {
            if let Some(callback) = callback {
                callback.cancel();
            }
            1
        }

        /// Chromium shows its box for a 0. On macOS a page has no window that could hold the box.
        fn on_select_client_certificate(
            &self,
            _browser: Option<&mut Browser>,
            _is_proxy: i32,
            host: Option<&CefString>,
            port: i32,
            certificates: Option<&[Option<X509Certificate>]>,
            callback: Option<&mut SelectClientCertificateCallback>,
        ) -> i32 {
            let has_fitting = certificates.is_some_and(|all| all.iter().flatten().next().is_some());
            let answer = certificate_answer(has_fitting, || {
                let PermissionRequest { url, kind } =
                    PermissionRequest::certificate_box(&text(host), port);
                !cfg!(target_os = "macos")
                    && asks::now(self.pane, Question::Permission { url, kind }) == Answer::Yes
            });
            if answer == CertificateAnswer::Ask {
                with(self.pane, |page| page.had_box = true);
                return 0;
            }
            if let Some(callback) = callback {
                callback.select(None);
            }
            1
        }

        fn on_render_process_unresponsive(
            &self,
            _browser: Option<&mut Browser>,
            callback: Option<&mut UnresponsiveProcessCallback>,
        ) -> i32 {
            tell(self.pane, page_failed(ProcessFailureReason::Unresponsive, None));
            if let Some(callback) = callback {
                callback.wait();
            }
            1
        }

        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            status: TerminationStatus,
            error_code: i32,
            _error_string: Option<&CefString>,
        ) {
            page::crashed(self.pane);
            page::clearing_crashed(self.pane);
            page::blank_loaded(self.pane);
            with(self.pane, |page| page.loads.crash());
            let reason = if status == TerminationStatus::PROCESS_WAS_KILLED {
                ProcessFailureReason::Terminated
            } else if status == TerminationStatus::PROCESS_CRASHED {
                ProcessFailureReason::Crashed
            } else if status == TerminationStatus::PROCESS_OOM {
                ProcessFailureReason::OutOfMemory
            } else if status == TerminationStatus::LAUNCH_FAILED {
                ProcessFailureReason::LaunchFailed
            } else {
                ProcessFailureReason::Unexpected
            };
            tell(self.pane, page_failed(reason, Some(error_code)));
        }
    }
}

const fn page_failed(reason: ProcessFailureReason, exit_code: Option<i32>) -> PaneEvent {
    PaneEvent::ProcessFailed(ProcessFailure {
        kind: ProcessKind::Page,
        reason,
        exit_code,
    })
}

wrap_load_handler! {
    struct Loading {
        pane: PaneId,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: i32,
            can_go_back: i32,
            can_go_forward: i32,
        ) {
            if page::is_blank(self.pane) {
                if is_loading == 0 {
                    page::blank_loaded(self.pane);
                }
                return;
            }
            let can_go_back = can_go_back != 0 && !page::is_after_blank(self.pane);
            let history = (can_go_back, can_go_forward != 0);
            let is_new = with(self.pane, |page| std::mem::replace(&mut page.history, history) != history);
            if is_new == Some(true) {
                let (can_go_back, can_go_forward) = history;
                tell(self.pane, PaneEvent::HistoryChanged { can_go_back, can_go_forward });
            }
            if is_loading == 0
                && let Some(event) = with(self.pane, |page| page.loads.idle()).flatten()
            {
                tell(self.pane, event);
            }
        }

        fn on_load_start(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _transition_type: TransitionType,
        ) {
            if let Some(frame) = frame && frame.is_main() != 0 && !page::is_blank(self.pane) {
                page::is_back(self.pane);
                page::left(self.pane);
                page::forget_answered(self.pane);
                let url = owned(&frame.url());
                if let Some(event) = with(self.pane, |page| page.loads.commit(&url)) {
                    tell(self.pane, event);
                }
                page::apply_zoom(self.pane);
            }
        }

        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _http_status_code: i32) {
            if frame.is_some_and(|frame| frame.is_main() != 0)
                && let Some(event) = with(self.pane, |page| page.loads.end()).flatten()
            {
                tell(self.pane, event);
            }
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            _error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            if frame.is_none_or(|frame| frame.is_main() == 0) {
                return;
            }
            #[cfg(windows)]
            page::begins(self.pane);
            let error: NavigationError = navigation_error(sys::cef_errorcode_t::from(error_code) as i32);
            let events = with(self.pane, |page| page.loads.fail(&text(failed_url), error));
            for event in events.unwrap_or_default() {
                tell(self.pane, event);
            }
        }
    }
}

wrap_display_handler! {
    struct Display {
        pane: PaneId,
    }

    impl DisplayHandler {
        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.is_some_and(|frame| frame.is_main() != 0)
                && let Some(event) = with(self.pane, |page| page.loads.address(&text(url))).flatten()
            {
                tell(self.pane, event);
            }
        }

        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            let title = text(title);
            // The one of the document a pane starts with, which nobody asked for.
            let is_first = title == "about:blank" && with(self.pane, |page| !page.loads.has_page()) == Some(true);
            if !is_first {
                tell(self.pane, PaneEvent::TitleChanged { title });
            }
        }

        /// The app reads the console through DevTools. Chromium would write it to a log.
        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            _level: LogSeverity,
            _message: Option<&CefString>,
            _source: Option<&CefString>,
            _line: i32,
        ) -> i32 {
            1
        }
    }
}

wrap_focus_handler! {
    struct Focus {
        pane: PaneId,
    }

    impl FocusHandler {
        fn on_take_focus(&self, _browser: Option<&mut Browser>, next: i32) {
            tell(self.pane, PaneEvent::TabbedOut { backward: next == 0 });
        }

        /// A page that loads does not take the keyboard. Only the user and the app give it.
        fn on_set_focus(&self, browser: Option<&mut Browser>, source: FocusSource) -> i32 {
            #[cfg(target_os = "linux")]
            if source != FocusSource::NAVIGATION
                && page::is_own(self.pane)
                && let Some(host) = browser.and_then(|browser| browser.host())
            {
                super::system::give_keyboard(self.pane, host.window_handle());
            }
            #[cfg(not(target_os = "linux"))]
            let _ = browser;
            i32::from(source == FocusSource::NAVIGATION)
        }
    }
}

/// Chromium's flags for the keys that are held (`cef_event_flags_t`).
const SHIFT: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
const COMMAND: u32 = 1 << 7;
const IS_REPEAT: u32 = 1 << 13;

/// The handler of a pane's keys. What differs is the type of the system's own message, and how to see that a key comes
/// from no keyboard but from an agent, through DevTools.
macro_rules! keys_handler {
    ($message:ty, $is_an_agents:expr) => {
        wrap_keyboard_handler! {
            struct Keys {
                pane: PaneId,
            }

            impl KeyboardHandler {
                fn on_pre_key_event(
                    &self,
                    _browser: Option<&mut Browser>,
                    event: Option<&KeyEvent>,
                    os_event: $message,
                    _is_keyboard_shortcut: Option<&mut i32>,
                ) -> i32 {
                    event.map_or(0, |event| i32::from(is_taken(self.pane, event, $is_an_agents(event, os_event))))
                }
            }
        }
    };
}

#[cfg(windows)]
keys_handler!(Option<&mut sys::MSG>, |event, _| has_no_number(event));
#[cfg(target_os = "linux")]
keys_handler!(Option<&mut sys::XEvent>, |event, _| has_no_number(event));
// The A key has the number 0 there.
#[cfg(target_os = "macos")]
keys_handler!(*mut u8, |_: &KeyEvent, message| {
    super::system::is_from_nowhere(message)
});

/// The number of an agent's key is the one its sender gives, and the driver gives none. A real key has one.
#[cfg(not(target_os = "macos"))]
fn has_no_number(event: &KeyEvent) -> bool {
    event.native_key_code == 0
}

fn is_taken(pane: PaneId, event: &KeyEvent, is_an_agents: bool) -> bool {
    // An agent's key is the page's.
    let is_the_apps = page::is_own(pane);
    if event.type_ != KeyEventType::RAWKEYDOWN || is_an_agents || is_the_apps {
        return false;
    }
    let key = KeyPress {
        virtual_key: event.windows_key_code.cast_unsigned(),
        control: event.modifiers & CONTROL != 0,
        shift: event.modifiers & SHIFT != 0,
        alt: event.modifiers & ALT != 0,
        meta: event.modifiers & COMMAND != 0,
        is_repeat: event.modifiers & IS_REPEAT != 0,
    };
    can_be_shortcut(&key) && asks::now(pane, Question::Key(key)) == Answer::Yes
}

/// Whether the app wants to hear of a key. One that only types goes to the page unasked, and so do Backspace, Tab and
/// Enter. So typing waits for nobody.
fn can_be_shortcut(key: &KeyPress) -> bool {
    let types = matches!(
        key.virtual_key,
        0x08 | 0x09 | 0x0D | 0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2
    );
    key.control || key.alt || key.meta || !types
}

wrap_jsdialog_handler! {
    struct Dialogs {
        pane: PaneId,
    }

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut i32>,
        ) -> i32 {
            // On macOS a page has no window that could hold the box, so the app is asked there.
            let is_for_the_person = !cfg!(target_os = "macos")
                && with(self.pane, |page| {
                    page.had_box |= page.shows_boxes;
                    page.shows_boxes
                }) == Some(true);
            if is_for_the_person {
                return 0;
            }
            let kind = if dialog_type == JsdialogType::ALERT {
                DialogKind::Alert
            } else if dialog_type == JsdialogType::PROMPT {
                DialogKind::Prompt
            } else {
                DialogKind::Confirm
            };
            let question = Question::Dialog {
                url: text(origin_url),
                kind,
                message: text(message_text),
                default_text: text(default_prompt_text),
            };
            answer_dialog(self.pane, question, callback)
        }

        fn on_before_unload_dialog(
            &self,
            browser: Option<&mut Browser>,
            message_text: Option<&CefString>,
            _is_reload: i32,
            callback: Option<&mut JsdialogCallback>,
        ) -> i32 {
            if let Some(callback) = callback.as_ref()
                && with(self.pane, |page| page.is_closing) == Some(true)
            {
                callback.cont(1, None);
                return 1;
            }
            let page = browser.and_then(|browser| browser.main_frame());
            let question = Question::Dialog {
                url: page.map(|page| owned(&page.url())).unwrap_or_default(),
                kind: DialogKind::BeforeUnload,
                message: text(message_text),
                default_text: String::new(),
            };
            answer_dialog(self.pane, question, callback)
        }
    }
}

fn answer_dialog(pane: PaneId, question: Question, callback: Option<&mut JsdialogCallback>) -> i32 {
    let Some(callback) = callback.cloned() else {
        return 0;
    };
    asks::later(pane, question, move |answer| match answer {
        Answer::Text(typed) => callback.cont(1, Some(&typed.as_str().into())),
        _ => callback.cont(0, None),
    });
    1
}

/// Where Chromium remembers its answer to each of them.
const REMEMBERED: [(u32, ContentSettingTypes); 13] = [
    (1 << 2, ContentSettingTypes::MEDIASTREAM_CAMERA),
    (1 << 4, ContentSettingTypes::CLIPBOARD_READ_WRITE),
    (1 << 7, ContentSettingTypes::LOCAL_FONTS),
    (1 << 8, ContentSettingTypes::GEOLOCATION),
    (1 << 11, ContentSettingTypes::IDLE_DETECTION),
    (1 << 12, ContentSettingTypes::MEDIASTREAM_MIC),
    (1 << 13, ContentSettingTypes::MIDI_SYSEX),
    (1 << 14, ContentSettingTypes::AUTOMATIC_DOWNLOADS),
    (1 << 15, ContentSettingTypes::NOTIFICATIONS),
    (1 << 23, ContentSettingTypes::WINDOW_MANAGEMENT),
    (1 << 26, ContentSettingTypes::LOCAL_NETWORK),
    (1 << 27, ContentSettingTypes::LOOPBACK_NETWORK),
    (1 << 28, ContentSettingTypes::SENSORS),
];

pub(super) fn remembered(requested: u32) -> impl Iterator<Item = ContentSettingTypes> {
    REMEMBERED
        .into_iter()
        .filter(move |(bit, _)| requested & bit != 0)
        .map(|(_, kind)| kind)
}

/// Chromium's bits for sound and pictures (`cef_media_access_permission_types_t`).
const MICROPHONE: u32 = 1;
const CAMERA: u32 = 2;

wrap_permission_handler! {
    struct Permissions {
        pane: PaneId,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            // The screen is denied without a question, as the original does.
            if requested_permissions & !(MICROPHONE | CAMERA) != 0 {
                callback.cancel();
                return 1;
            }
            let kinds = [(MICROPHONE, PermissionKind::Microphone), (CAMERA, PermissionKind::Camera)];
            let kinds = kinds.iter().filter(|(bit, _)| requested_permissions & bit != 0);
            let questions = questions(requesting_origin, kinds.map(|(_, kind)| *kind));
            asks::all(self.pane, questions, move |is_allowed| {
                if is_allowed {
                    callback.cont(requested_permissions);
                } else {
                    callback.cancel();
                }
            });
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            _prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            let Some(callback) = callback.cloned() else { return 0 };
            let questions = questions(requesting_origin, prompt_kinds(requested_permissions));
            let (pane, origin) = (self.pane, text(requesting_origin));
            asks::all(pane, questions, move |is_allowed| {
                callback.cont(if is_allowed {
                    PermissionRequestResult::ACCEPT
                } else {
                    PermissionRequestResult::DENY
                });
                page::answered(pane, origin, requested_permissions);
            });
            1
        }
    }
}

fn questions(
    origin: Option<&CefString>,
    kinds: impl IntoIterator<Item = PermissionKind>,
) -> Vec<Question> {
    let url = text(origin);
    let question = |kind| Question::Permission {
        url: url.clone(),
        kind,
    };
    kinds.into_iter().map(question).collect()
}

wrap_download_handler! {
    struct Downloads {
        pane: PaneId,
    }

    impl DownloadHandler {
        /// Chromium takes a missing answer for a no.
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> i32 {
            1
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            let (Some(item), Some(callback)) = (download_item, callback.cloned()) else { return 0 };
            let question = Question::Download {
                url: owned(&item.url()),
                file_name: text(suggested_name),
                mime_type: owned(&item.mime_type()),
                total: known_size(item.total_bytes()),
            };
            let (pane, id) = (self.pane, item.id());
            asks::later(pane, question, move |answer| {
                // Dropping the callback cancels the download, also one whose pane closed meanwhile.
                let Answer::SaveTo(path) = answer else { return };
                let target = path_text(&crate::plain_path(&path));
                let download = page::Download { path, running: None };
                let is_open = with(pane, |page| {
                    if !page.is_closing {
                        page.downloads.insert(id, download);
                    }
                    !page.is_closing
                });
                if is_open == Some(true) {
                    callback.cont(Some(&target), 0);
                }
            });
            1
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else { return };
            let id = item.id();
            let has_ended =
                item.is_complete() != 0 || item.is_canceled() != 0 || item.is_interrupted() != 0;
            if with(self.pane, |page| page.is_closing) == Some(true) {
                // It started just before the pane closed, which could not cancel it yet.
                if let Some(callback) = callback && !has_ended {
                    callback.cancel();
                }
                return;
            }
            let path = with(self.pane, |page| {
                let download = page.downloads.get_mut(&id)?;
                download.running = callback.cloned();
                Some(download.path.clone())
            });
            let Some(path) = path.flatten() else { return };
            if has_ended {
                with(self.pane, |page| page.downloads.remove(&id));
                let completed = item.is_complete() != 0;
                return tell(self.pane, PaneEvent::DownloadFinished { path, completed });
            }
            tell(self.pane, PaneEvent::DownloadProgress {
                path,
                received: u64::try_from(item.received_bytes()).unwrap_or_default(),
                total: known_size(item.total_bytes()),
            });
        }
    }
}

fn known_size(size: i64) -> Option<u64> {
    u64::try_from(size).ok().filter(|size| *size > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_that_types_is_no_shortcut_without_a_held_key() {
        let press = |virtual_key, control, shift| KeyPress {
            virtual_key,
            control,
            shift,
            alt: false,
            meta: false,
            is_repeat: false,
        };
        // A letter, also with Shift, then the same with Control, and F5.
        assert!(!can_be_shortcut(&press(0x41, false, false)));
        assert!(!can_be_shortcut(&press(0x41, false, true)));
        assert!(can_be_shortcut(&press(0x41, true, false)));
        assert!(can_be_shortcut(&press(0x74, false, false)));
    }

    #[test]
    fn a_download_that_says_no_size_has_no_size() {
        assert_eq!([-1, 0, 7].map(known_size), [None, None, Some(7)]);
    }
}
