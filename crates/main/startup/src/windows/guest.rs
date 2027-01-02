//! What the app does with the page of a Browser pane (`web-contents-created` of `index.ts`): its keys, the side buttons
//! of the mouse, its zoom, where it may go, the windows it opens, and what its pane hears.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_browser_pane::{KeyPress, PaneEvent};
use kangentic_browser_sessions::drive::agent_input::AgentInputSender;
use kangentic_browser_sessions::pane::sign_in_refusal::EmbeddedSignInRefusal;
use kangentic_browser_sessions::pane::terminal_keys::{TerminalKey, encode_terminal_key};
use kangentic_browser_sessions::registry::guest_stores::{
    GuestId, ViewportOverride, ViewportOverrideSender,
};
use kangentic_i18n::t;
use kangentic_shared_content::keybindings::combo_match::{ComboKeyState, key_state_matches_combo};
use kangentic_shared_content::keybindings::registry::effective_combo;
use kangentic_shared_domain::browser::{
    EXTERNAL_OPEN_SCHEMES, GuestKeyInput, Shortcuts, ZoomDirection, guest_shortcut_for,
    is_allowed_external_url, wheel_zoom_target,
};
use kangentic_shared_types::{Number, StringEnum, ipc};
use serde_json::{Value, json};
use url::Url;

use super::message_box::{MessageBox, MessageKind};
use super::open_policy::{MAX_LIVE_POPUPS_PER_PANE, PaneOpenPolicy, PopupParent};
use super::popup::{PopupPane, PopupWindow};
use crate::lock;
use crate::quit::clean_up::StepError;

/// The app's window around a pane.
pub trait PaneHost: Send + Sync {
    fn is_destroyed(&self) -> bool;
    fn send(&self, channel: &str, values: &[Value]);
}

/// The page of one pane, and what the app keeps about it.
pub trait PaneGuest: Send + Sync {
    fn id(&self) -> GuestId;

    /// The window its pane is in.
    fn host(&self) -> Option<Arc<dyn PaneHost>>;

    /// `Date.now()`
    fn now(&self) -> i64;

    /// `markBrowserGuestWebContents`
    fn mark_browser_guest(&self);

    /// `markArtifactViewerWebContents`
    fn mark_artifact_viewer(&self);

    /// `trackGuestCrash`
    fn track_crash(&self);

    /// `isUnderAgentControl(session)`
    fn is_under_agent_control(&self) -> bool;

    /// `armGuest(contents, 'created')`. It starts with the call, and nobody waits for it.
    fn arm_passkeys(&self);

    /// `releaseAgentControl`
    fn release_agent_control(&self);

    /// `isAgentDriving`
    fn is_agent_driving(&self) -> bool;

    /// `isLiveLinkGuest`
    fn is_live_link(&self) -> bool;

    fn zoom_factor(&self) -> f64;
    fn set_zoom_factor(&self, factor: f64);
    fn reload(&self);

    /// `browserPaneRegistry.updateUrlByWebContentsId`
    fn update_url(&self, url: &str);

    /// `retirePageThatClosedItself`. It is called inside the event of the page, so the work goes on after it.
    fn retire_page_that_closed_itself(&self);

    /// The page is gone: `unregisterByWebContentsId` and `forgetLiveLinkGuest`.
    fn forget(&self);
}

/// The two buttons on the side of a mouse, which go back and forward in a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideButton {
    Back,
    Forward,
}

impl SideButton {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Back => "back",
            Self::Forward => "forward",
        }
    }
}

/// What a mouse does in the page. Another button is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerInput {
    Down(Option<SideButton>),
    Up(Option<SideButton>),
    /// It left the page. A button that comes up outside is not told.
    Leave,
}

fn is_web_address(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// The address a new pane opens, by the rule of `will-attach-webview`. Anything but a web page is an empty one.
#[must_use]
pub fn pane_start_address(address: &str) -> &str {
    if is_web_address(address) {
        address
    } else {
        "about:blank"
    }
}

/// The app's shortcuts. A page gets only those that nobody can change, so no setting is read.
struct AppShortcuts;

impl Shortcuts for AppShortcuts {
    fn effective_combo(&self, id: &str) -> String {
        effective_combo(id, None).to_owned()
    }

    fn matches_combo(&self, input: &GuestKeyInput, combo: &str, is_mac: bool) -> bool {
        let state = ComboKeyState {
            key: input.key.clone(),
            code: input.code.clone(),
            ctrl_key: input.control,
            meta_key: input.meta,
            alt_key: input.alt,
            shift_key: input.shift,
        };
        key_state_matches_combo(&state, combo, is_mac)
    }
}

/// A key of a pane's page, in the words of the original. The browser tells of keys that write no character and
/// of those with Ctrl or Alt held. One that none of the rules knows has no name here.
#[must_use]
pub fn guest_key(press: &KeyPress) -> GuestKeyInput {
    let letter = u8::try_from(press.virtual_key)
        .ok()
        .filter(u8::is_ascii_uppercase)
        .map(char::from);
    let same = |name: &str| (name.to_owned(), name.to_owned());
    let (key, code) = match (press.virtual_key, letter) {
        // With Ctrl or Alt held.
        (0x08, _) => same("Backspace"),
        (0x09, _) => same("Tab"),
        (0x0D, _) => same("Enter"),
        (0x1B, _) => same("Escape"),
        // A terminal knows these, and the browser tells of them because they write no character.
        (0x21, _) => same("PageUp"),
        (0x22, _) => same("PageDown"),
        (0x23, _) => same("End"),
        (0x24, _) => same("Home"),
        (0x25, _) => same("ArrowLeft"),
        (0x26, _) => same("ArrowUp"),
        (0x27, _) => same("ArrowRight"),
        (0x28, _) => same("ArrowDown"),
        (0x2E, _) => same("Delete"),
        (0x74, _) => same("F5"),
        (_, Some(letter)) if press.shift => (letter.to_string(), format!("Key{letter}")),
        (_, Some(letter)) => (
            letter.to_ascii_lowercase().to_string(),
            format!("Key{letter}"),
        ),
        _ => (String::new(), String::new()),
    };
    GuestKeyInput {
        kind: "keyDown".to_owned(),
        key,
        code,
        control: press.control,
        meta: press.meta,
        shift: press.shift,
        alt: press.alt,
        is_composing: false,
    }
}

#[derive(Default)]
struct HeldButtons {
    /// In the order they went down.
    held: Vec<SideButton>,
    /// The window that heard of one last, which hears of its end too.
    told: Option<Arc<dyn PaneHost>>,
}

/// The rules of one page, for as long as it is there.
pub struct GuestRules {
    guest: Arc<dyn PaneGuest>,
    platform: Platform,
    /// It shows a saved artifact, not a web page.
    is_artifact_viewer: bool,
    buttons: Mutex<HeldButtons>,
}

impl GuestRules {
    /// The page was made. This comes before its first load.
    #[must_use]
    pub fn new(guest: Arc<dyn PaneGuest>, platform: Platform, is_artifact_viewer: bool) -> Self {
        guest.mark_browser_guest();
        guest.track_crash();
        if is_artifact_viewer {
            guest.mark_artifact_viewer();
        }
        if guest.is_under_agent_control() {
            guest.arm_passkeys();
        }
        Self {
            guest,
            platform,
            is_artifact_viewer,
            buttons: Mutex::default(),
        }
    }

    fn tell_host(&self, channel: &str, values: &[Value]) {
        if let Some(host) = self.guest.host().filter(|host| !host.is_destroyed()) {
            host.send(channel, values);
        }
    }

    fn button_message(&self, button: SideButton, phase: &str) -> [Value; 1] {
        [json!({
            "webContentsId": self.guest.id(),
            "button": button.as_str(),
            "phase": phase,
            "at": self.guest.now(),
        })]
    }

    fn tell_button(&self, button: SideButton, phase: &str) {
        let Some(host) = self.guest.host().filter(|host| !host.is_destroyed()) else {
            return;
        };
        lock(&self.buttons).told = Some(host.clone());
        host.send(
            ipc::BROWSER_GUEST_MOUSE_BUTTON,
            &self.button_message(button, phase),
        );
    }

    /// `input-event`
    pub fn pointer(&self, input: PointerInput) {
        match input {
            PointerInput::Down(button) => {
                self.guest.release_agent_control();
                if let Some(button) = button {
                    let mut buttons = lock(&self.buttons);
                    if !buttons.held.contains(&button) {
                        buttons.held.push(button);
                    }
                    drop(buttons);
                    self.tell_button(button, "down");
                }
            }
            PointerInput::Up(Some(button)) => {
                lock(&self.buttons).held.retain(|held| *held != button);
                self.tell_button(button, "up");
            }
            PointerInput::Up(None) => {}
            PointerInput::Leave => {
                let held = std::mem::take(&mut lock(&self.buttons).held);
                for button in held {
                    self.tell_button(button, "up");
                }
            }
        }
    }

    /// `will-navigate`: whether the page may go there.
    #[must_use]
    pub fn may_navigate(&self, address: &str) -> bool {
        is_web_address(address)
    }

    /// `before-input-event`: whether the app took the key, so the page does not get it.
    pub fn takes_key(&self, input: &GuestKeyInput) -> bool {
        if input.kind != "keyDown" {
            return false;
        }
        let guest = &self.guest;
        if guest.is_agent_driving() {
            if input.is_composing {
                return false;
            }
            let typed = encode_terminal_key(&TerminalKey {
                key: input.key.clone(),
                control: input.control,
                alt: input.alt,
                meta: input.meta,
            });
            if let Some(typed) = typed {
                self.tell_host(
                    ipc::BROWSER_USER_KEY_DURING_DRIVE,
                    &[json!(guest.id()), json!(typed)],
                );
            }
            return true;
        }
        guest.release_agent_control();
        let is_live_link = guest.is_live_link();
        if is_live_link && input.key == "Escape" && !input.is_composing {
            self.tell_host(ipc::ARTIFACTS_LIVE_LINK_ESCAPE, &[json!(guest.id())]);
            return true;
        }
        if !self.is_artifact_viewer && !is_live_link {
            let is_mac = self.platform == Platform::MacOs;
            if let Some(shortcut) = guest_shortcut_for(input, is_mac, &AppShortcuts) {
                let shortcut = StringEnum::as_str(shortcut);
                self.tell_host(
                    ipc::BROWSER_PANE_SHORTCUT,
                    &[json!(guest.id()), json!(shortcut)],
                );
                return true;
            }
        }
        let is_reload = input.key == "F5"
            || ((input.control || input.meta) && matches!(input.key.as_str(), "r" | "R"));
        if is_reload {
            guest.reload();
        }
        is_reload
    }

    /// `zoom-changed`: Ctrl and the wheel, where the browser engine only asks.
    pub fn wheel_zoomed(&self, direction: ZoomDirection) {
        if self.is_artifact_viewer {
            return;
        }
        let factor = wheel_zoom_target(self.guest.zoom_factor(), direction);
        self.guest.set_zoom_factor(factor);
        self.zoomed(factor);
    }

    /// The page has another zoom now, and the bar over it shows that.
    fn zoomed(&self, factor: f64) {
        self.tell_host(
            ipc::BROWSER_ZOOM_CHANGED,
            &[json!(Number::new(factor)), json!(self.guest.id())],
        );
    }

    /// `did-navigate`
    pub fn navigated(&self, url: &str) {
        self.guest.update_url(url);
    }

    /// `close`: the page called `window.close()`.
    pub fn closed_itself(&self) {
        self.guest.retire_page_that_closed_itself();
    }

    /// `destroyed`
    pub fn destroyed(&self) {
        self.guest.forget();
        let buttons = std::mem::take(&mut *lock(&self.buttons));
        if let Some(host) = buttons.told.filter(|host| !host.is_destroyed()) {
            for button in buttons.held {
                host.send(
                    ipc::BROWSER_GUEST_MOUSE_BUTTON,
                    &self.button_message(button, "up"),
                );
            }
        }
    }

    /// The events of a pane's page. It tells each new zoom, whoever set it. A press is heard by a script in the page
    /// (`side_buttons.rs`), but not in a frame of another site. So the page is the user's again when it gets the
    /// keyboard too.
    pub fn pane_event(&self, event: &PaneEvent) {
        match event {
            PaneEvent::Focused => self.guest.release_agent_control(),
            PaneEvent::ZoomChanged { factor } if !self.is_artifact_viewer => self.zoomed(*factor),
            PaneEvent::WheelZoomed { is_in: true } => self.wheel_zoomed(ZoomDirection::In),
            PaneEvent::WheelZoomed { is_in: false } => self.wheel_zoomed(ZoomDirection::Out),
            PaneEvent::NavigationCommitted { url, .. } => self.navigated(url),
            PaneEvent::CloseRequested => self.closed_itself(),
            PaneEvent::Closed => self.destroyed(),
            _ => {}
        }
    }
}

/// What the app asks about the page a message is about.
pub trait GuestNews: Send + Sync {
    fn is_destroyed(&self, guest: GuestId) -> bool;

    /// The window its pane is in.
    fn host(&self, guest: GuestId) -> Option<Arc<dyn PaneHost>>;

    /// `announceLaneDrive`
    fn announce_lane_drive(&self, guest: GuestId);

    /// `agentInputReason`
    fn agent_input_reason(&self, guest: GuestId, is_active: bool) -> Option<String>;
}

/// `setAgentInputSender`: a pane hears that an agent begins to drive its page, or ended.
#[must_use]
pub fn agent_input_sender(news: Arc<dyn GuestNews>) -> AgentInputSender {
    Arc::new(move |guest, is_active| {
        if news.is_destroyed(guest) {
            return;
        }
        news.announce_lane_drive(guest);
        if let Some(host) = news.host(guest).filter(|host| !host.is_destroyed()) {
            let reason = news.agent_input_reason(guest, is_active);
            host.send(
                ipc::BROWSER_AGENT_INPUT,
                &[json!(guest), json!(is_active), json!(reason)],
            );
        }
    })
}

/// `setViewportOverrideSender`: a pane hears what size an agent gave its page.
#[must_use]
pub fn viewport_override_sender(news: Arc<dyn GuestNews>) -> ViewportOverrideSender {
    Arc::new(move |guest, size: Option<&ViewportOverride>| {
        if news.is_destroyed(guest) {
            return;
        }
        if let Some(host) = news.host(guest).filter(|host| !host.is_destroyed()) {
            // Whose session it was, and the zoom to go back to, are the app's own business.
            let shown = size.map(|size| {
                json!({
                    "mechanism": size.mechanism,
                    "requested": size.requested,
                    "measured": size.measured,
                    "deviceScaleFactor": Number::new(size.device_scale_factor),
                    "appliedAt": size.applied_at,
                })
            });
            host.send(
                ipc::BROWSER_VIEWPORT_OVERRIDE,
                &[json!(guest), json!(shown)],
            );
        }
    })
}

/// What the windows of a pane's page need from the app.
pub trait PopupApp {
    /// The window the pane is in.
    fn parent_window(&self) -> Option<PopupParent>;

    /// `isAgentDriving` for the pane's page.
    fn is_agent_driving(&self) -> bool;

    /// `dialog.showMessageBox(popup, message)`. The answer is the button.
    fn show_message(
        &self,
        popup: &Rc<dyn PopupWindow>,
        message: MessageBox,
    ) -> LocalBoxFuture<'static, Result<usize, StepError>>;

    /// `shell.openExternal(url)`
    fn open_external(&self, url: &str) -> LocalBoxFuture<'static, Result<(), StepError>>;

    fn spawn(&self, task: LocalBoxFuture<'static, ()>);
}

/// The windows that the page of one pane opened.
pub struct PanePopups {
    app: Rc<dyn PopupApp>,
    granted: Cell<usize>,
    open: RefCell<Vec<u32>>,
}

const OPEN_IN_BROWSER: usize = 0;
const CLOSE: usize = 1;

impl PanePopups {
    #[must_use]
    pub fn new(app: Rc<dyn PopupApp>) -> Self {
        Self {
            app,
            granted: Cell::new(0),
            open: RefCell::default(),
        }
    }

    /// A window that was granted and never opened. The original has none: its window is there at once.
    pub fn popup_failed(&self) {
        self.granted.set(self.granted.get().saturating_sub(1));
    }

    /// `closed` of a window that [`PopupPane::popup_opened`] was told of, by the number of its page.
    pub fn popup_closed(&self, web_contents_id: u32) {
        let mut open = self.open.borrow_mut();
        if let Some(place) = open.iter().position(|id| *id == web_contents_id) {
            open.remove(place);
            self.granted.set(self.granted.get().saturating_sub(1));
        }
    }
}

impl PaneOpenPolicy for PanePopups {
    fn parent_window(&self) -> Option<PopupParent> {
        self.app.parent_window()
    }

    fn has_popup_budget(&self) -> bool {
        self.granted.get() < MAX_LIVE_POPUPS_PER_PANE
    }

    fn is_agent_driving(&self) -> bool {
        self.app.is_agent_driving()
    }

    fn popup_granted(&self) {
        self.granted.set(self.granted.get() + 1);
    }
}

fn sign_in_refusal_message(provider: &str) -> MessageBox {
    MessageBox {
        kind: MessageKind::Warning,
        title: t!("{provider} returned a sign-in error", provider = provider),
        message: t!(
            "{provider} would not complete this sign-in.",
            provider = provider
        ),
        detail: t!(
            "{provider} blocks sign-in from apps that embed a browser, which is the usual cause here. You can open the sign-in page in your default browser, but signing in there does not sign you in inside this pane. To use the pane itself, sign in with a different method on that site.",
            provider = provider
        ),
        buttons: vec![t!("Open in default browser"), t!("Close")],
        default_button: Some(OPEN_IN_BROWSER),
        cancel_button: Some(CLOSE),
    }
}

impl PopupPane for PanePopups {
    fn popup_opened(&self, popup: &Rc<dyn PopupWindow>) {
        self.open.borrow_mut().push(popup.web_contents_id());
    }

    fn show_sign_in_refusal(&self, popup: &Rc<dyn PopupWindow>, refusal: EmbeddedSignInRefusal) {
        let app = self.app.clone();
        let answer = app.show_message(popup, sign_in_refusal_message(refusal.provider));
        let url = refusal.sign_in_url;
        self.app.spawn(Box::pin(async move {
            match answer.await {
                Err(error) => tracing::warn!("[WINDOW_OPEN] sign-in refusal dialog failed {error}"),
                Ok(OPEN_IN_BROWSER) if is_allowed_external_url(&url, &EXTERNAL_OPEN_SCHEMES) => {
                    if let Err(error) = app.open_external(&url).await {
                        tracing::warn!("[WINDOW_OPEN] shell.openExternal failed for {url} {error}");
                    }
                }
                Ok(_) => {}
            }
        }));
    }
}

#[cfg(test)]
mod tests;
