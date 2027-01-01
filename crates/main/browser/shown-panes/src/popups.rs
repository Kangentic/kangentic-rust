//! The windows that the page of a Browser pane opens, such as the one to sign in with another site. Each is a window of
//! its own with a frame of the system, and one pane that fills it. They live on the desk.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::renderer_classification::{
    BROWSER_GUEST_RENDERER_NAME, RendererClassification,
};
use kangentic_browser_pane::{
    DownloadRequest, KeyPress, NavigationRequest, Pane, PaneClient, PaneEvent, PaneSetup,
    PermissionKind, PermissionRequest, Place as PanePlace, PopupRequest, Rect,
};
use kangentic_browser_pane_link::window_of_page;
use kangentic_browser_sessions::guest_page_script::guest_page_script;
use kangentic_browser_sessions::pane::guest_policy::GuestPolicy;
use kangentic_browser_sessions::registry::guest_stores::GuestId;
use kangentic_ipc_handlers::app::Background;
use kangentic_ipc_handlers::main_thread::MainThread;
use kangentic_ipc_session_handlers::system::shell::ExternalLinks as _;
use kangentic_ipc_session_handlers::system::windows::AppWindow as _;
use kangentic_program::displays::rect;
use kangentic_shared_domain::browser::ZoomDirection;
use kangentic_shared_types::BrowserPaneVisibility;
use kangentic_startup::quit::clean_up::StepError;
use kangentic_startup::windows::{
    HardenedPopup, MessageBox, MessageKind, PanePopups, PopupApp, PopupKey, PopupParent,
    PopupWindow, PopupWindowOptions, WindowOpenAnswer, WindowOpenDetails, guest_key,
    open_external_window, popup_shortcut_for_input,
};
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::shown::{ShownPanes, is_for_a_person};
use kangentic_window::desktop::Desktop;
use kangentic_window_link::{
    Happened, OpenedWindow, Place, PopupOver, ShownMessage, Standing, WindowAct, WindowCall,
};

/// A browser that hangs does not keep a window open.
const MOVES_WITHIN: Duration = Duration::from_millis(500);

/// One window that is open.
struct OpenPopup {
    rules: HardenedPopup,
    window: Rc<PopupOfDesk>,
    /// The pane it came from, itself or by another popup.
    guest: GuestId,
    of_pane: Rc<PanePopups>,
    /// The popup whose page opened it. None is the pane itself.
    opener: Option<u32>,
}

/// Where a popup comes from: its pane, what that pane may open, and the popup whose page asked, if one did.
type Origin = (GuestId, Rc<PanePopups>, Option<u32>);

pub struct Popups {
    desktop: Desktop,
    panes: Arc<ShownPanes>,
    policy: Arc<GuestPolicy>,
    classes: Rc<RendererClassification>,
    of_panes: RefCell<HashMap<GuestId, Rc<PanePopups>>>,
    /// By the numbers of their windows.
    open: RefCell<HashMap<u32, Rc<OpenPopup>>>,
    background: Rc<dyn Background>,
    me: Weak<Self>,
}

impl Popups {
    /// Must be called on the desk's thread.
    pub fn new(
        desktop: &Desktop,
        panes: Arc<ShownPanes>,
        policy: Arc<GuestPolicy>,
        background: Rc<dyn Background>,
    ) -> Rc<Self> {
        let popups = Rc::new_cyclic(|me| Self {
            desktop: desktop.clone(),
            panes,
            policy,
            classes: Rc::default(),
            of_panes: RefCell::default(),
            open: RefCell::default(),
            background,
            me: Weak::clone(me),
        });
        let heard = Rc::clone(&popups);
        desktop.on_happened(Rc::new(move |page, what| {
            if let Some(page) = page {
                heard.happened(page, what);
            }
        }));
        popups
    }

    /// The page of a pane asks for a window. Dropping the request refuses it.
    pub fn asked(&self, guest: GuestId, request: PopupRequest) {
        if self.panes.get(guest).is_none() {
            return;
        }
        let of_pane = {
            let mut of_panes = self.of_panes.borrow_mut();
            let of_pane = of_panes.entry(guest).or_insert_with(|| {
                Rc::new(PanePopups::new(Rc::new(AppOfPopups {
                    desktop: self.desktop.clone(),
                    panes: Arc::clone(&self.panes),
                    guest,
                    background: Rc::clone(&self.background),
                })))
            });
            Rc::clone(of_pane)
        };
        self.open((guest, of_pane, None), request);
    }

    /// The page of a popup asks for one, as one site that signs in with the next does.
    fn asked_by_popup(&self, page: u32, request: PopupRequest) {
        if let Some(popup) = self.popup(page) {
            self.open(
                (popup.guest, Rc::clone(&popup.of_pane), Some(page)),
                request,
            );
        }
    }

    /// The page of a hidden pane asks for a window. The user's own browser gets the address.
    pub fn open_outside(&self, url: String) {
        let desktop = self.desktop.clone();
        let opening = open_external_window(url, |url| async move { desktop.open(&url).await });
        if let Some(opening) = opening {
            self.background.spawn(Box::pin(opening));
        }
    }

    /// The windows of a pane close with it.
    pub fn pane_closed(&self, guest: GuestId) {
        self.of_panes.borrow_mut().remove(&guest);
        let open = self.open.borrow();
        let its = open.iter().filter(|(_, popup)| popup.guest == guest);
        let its: Vec<_> = its.map(|(page, _)| *page).collect();
        drop(open);
        for page in its {
            self.close(page);
        }
    }

    fn popup(&self, page: u32) -> Option<Rc<OpenPopup>> {
        self.open.borrow().get(&page).cloned()
    }

    fn open(&self, origin: Origin, request: PopupRequest) {
        let (guest, of_pane, _) = &origin;
        let details = WindowOpenDetails {
            url: request.url.clone(),
            features: request
                .size
                .map(|(width, height)| format!("width={width},height={height}"))
                .unwrap_or_default(),
            // A middle click of an agent is refused before this.
            disposition: String::new(),
        };
        let options = match WindowOpenAnswer::for_pane(&details, &**of_pane) {
            WindowOpenAnswer::Allow(options) => *options,
            WindowOpenAnswer::Deny => return,
        };
        let Some(this) = self.me.upgrade() else {
            return;
        };
        let page = self.desktop.next_page();
        let over = self.panes.get(*guest).and_then(|pane| pane.window());
        let (opened, place) = window_from(page, options, PopupOver { page: over });
        let (tell, there) = oneshot::channel();
        self.desktop
            .link
            .open_window_and(opened, place, move |is_there| {
                // Fails only while the core ends.
                let _ = tell.send(is_there);
            });
        self.background.spawn(Box::pin(async move {
            if there.await == Ok(true) {
                this.fill(page, origin, request).await;
            } else {
                origin.1.popup_failed();
            }
        }));
    }

    /// The window is there and hidden. Its page opens in it, and then it shows.
    async fn fill(
        self: Rc<Self>,
        page: u32,
        (guest, of_pane, opener): Origin,
        request: PopupRequest,
    ) {
        let link = &self.desktop.link;
        let url = request.url.clone();
        let setup = PaneSetup {
            place: PanePlace {
                window: window_of_page(Some(page)),
                bounds: whole(link.standing(Some(page)).unwrap_or_default()),
                is_shown: true,
            },
            client: Arc::new(PopupClient {
                popups: MainThread::of(&self, &*self.background),
                policy: Arc::clone(&self.policy),
                panes: Arc::clone(&self.panes),
                guest,
                page,
            }),
            user_agent: None,
            start_scripts: vec![guest_page_script()],
            // The original turns the box off for the page of a pane only, whose dialogs the agent's driver answers.
            shows_dialogs: true,
        };
        let window = match request.open(setup).await {
            Ok(pane) => Rc::new(PopupOfDesk {
                desktop: self.desktop.clone(),
                page,
                pane,
            }),
            Err(error) => {
                tracing::warn!("[BROWSER_POPUP] the page of a popup did not open: {error}");
                of_pane.popup_failed();
                self.destroy(page);
                return;
            }
        };
        let rules = HardenedPopup::new(
            Rc::clone(&window) as Rc<dyn PopupWindow>,
            url,
            Rc::clone(&of_pane) as Rc<dyn kangentic_startup::windows::PopupPane>,
            Rc::clone(&self.classes),
        );
        let Some(rules) = rules else {
            // Its window was closed before there was a page.
            of_pane.popup_failed();
            self.take_down(window).await;
            return;
        };
        let is_wanted = self.panes.get(guest).is_some()
            && opener.is_none_or(|opener| self.popup(opener).is_some());
        if !is_wanted {
            of_pane.popup_closed(page);
            self.take_down(window).await;
            return;
        }
        tracing::info!("[BROWSER_POPUP] pane webContents={guest} opened a popup");
        let popup = Rc::new(OpenPopup {
            rules,
            window: Rc::clone(&window),
            guest,
            of_pane,
            opener,
        });
        self.open.borrow_mut().insert(page, Rc::clone(&popup));
        // It can have an address by now, and nobody heard that.
        popup.rules.navigated();
        self.keyboard_goes_to_page(page);
        let act = WindowAct::Show;
        link.tell(WindowCall::OnWindow {
            page: Some(page),
            act,
        });
        // The person can have changed its size while the page was made.
        window.fill();
    }

    /// The window gets the keyboard from the system, and its page gets it from the window.
    fn keyboard_goes_to_page(&self, page: u32) {
        let this = Weak::clone(&self.me);
        let once = Box::new(move || {
            let Some(this) = this.upgrade() else { return };
            if let Some(popup) = this.popup(page) {
                drop(popup.window.pane.focus());
                this.keyboard_goes_to_page(page);
            }
        });
        self.desktop.window_showing(page).once_focused(once);
    }

    fn happened(&self, page: u32, what: Happened) {
        let Some(popup) = self.popup(page) else {
            return;
        };
        match what {
            Happened::Resized => popup.window.fill(),
            Happened::Moved => drop(popup.window.pane.window_moved()),
            Happened::Closed => self.close(page),
            Happened::StartedLoading | Happened::Hears | Happened::Blurred => {}
        }
    }

    fn event(&self, page: u32, event: &PaneEvent) {
        let Some(popup) = self.popup(page) else {
            return;
        };
        match event {
            PaneEvent::TitleChanged { .. } => popup.rules.title_updated(),
            PaneEvent::NavigationCommitted { .. } => popup.rules.navigated(),
            PaneEvent::AddressChanged { .. } => popup.rules.navigated_in_page(),
            PaneEvent::CloseRequested | PaneEvent::Closed => self.close(page),
            PaneEvent::WheelZoomed { is_in: true } => popup.rules.wheel_zoomed(ZoomDirection::In),
            PaneEvent::WheelZoomed { is_in: false } => popup.rules.wheel_zoomed(ZoomDirection::Out),
            // Nothing else is in the window, so the focus goes around in the page.
            PaneEvent::TabbedOut { backward } => drop(popup.window.pane.tab_into(*backward)),
            PaneEvent::ProcessFailed(failure) => {
                let url = popup.window.pane.state().url;
                self.desktop
                    .pushes
                    .page_failed(BROWSER_GUEST_RENDERER_NAME, failure, &url);
            }
            _ => {}
        }
    }

    fn key(&self, page: u32, key: &PopupKey) {
        if let Some(popup) = self.popup(page) {
            // The page did not get it either way.
            let _ = popup.rules.takes_key(key);
        }
    }

    /// The windows that its page opened close with it.
    fn close(&self, page: u32) {
        let popup = self.open.borrow_mut().remove(&page);
        let Some(popup) = popup else { return };
        popup.of_pane.popup_closed(page);
        let this = self.me.upgrade();
        let window = Rc::clone(&popup.window);
        self.background.spawn(Box::pin(async move {
            let Some(this) = this else { return };
            this.take_down(window).await;
        }));
        let open = self.open.borrow();
        let its = open.iter().filter(|(_, popup)| popup.opener == Some(page));
        let its: Vec<_> = its.map(|(page, _)| *page).collect();
        drop(open);
        for page in its {
            self.close(page);
        }
    }

    /// The page goes to the main window first, out of sight. When the window of a page goes while the box for a certificate
    /// is open in it, Chromium on Linux takes 5 s to end later on, and else 0.3 s.
    async fn take_down(&self, window: Rc<PopupOfDesk>) {
        // The window's program has moved the page already when a person closed the window (`last_word.rs`).
        if !window.is_destroyed() {
            let place = PanePlace {
                window: window_of_page(None),
                bounds: Rect::default(),
                is_shown: false,
            };
            // One that does not come goes with its window.
            let _ = timeout(MOVES_WITHIN, window.pane.move_to(place)).await;
        }
        drop(window.pane.close());
        self.destroy(window.page);
    }

    fn destroy(&self, page: u32) {
        let link = &self.desktop.link;
        if link.standing(Some(page)).is_some() {
            let act = WindowAct::Destroy;
            link.tell(WindowCall::OnWindow {
                page: Some(page),
                act,
            });
            link.destroyed(page);
        }
    }
}

fn window_from(page: u32, options: PopupWindowOptions, over: PopupOver) -> (OpenedWindow, Place) {
    let bounds = options.bounds;
    let position = bounds.x.zip(bounds.y).map(|(x, y)| (x.get(), y.get()));
    let size = (bounds.width.get(), bounds.height.get());
    let (x, y) = position.unwrap_or_default();
    let opened = OpenedWindow {
        page,
        title: options.title,
        position,
        size,
        min_size: (options.min_width.get(), options.min_height.get()),
        background: options.background_color.to_owned(),
        arguments: Vec::new(),
        popup: Some(over),
    };
    let (width, height) = size;
    (
        opened,
        Place {
            x,
            y,
            width,
            height,
        },
    )
}

/// The whole of a window, in the pixels of the glass.
fn whole(standing: Standing) -> Rect {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a size on a screen, and `as` stops at the ends"
    )]
    let pixels = |length: f64| (length * standing.scale).round() as i32;
    let (width, height) = standing.content;
    Rect::new(0, 0, pixels(width), pixels(height))
}

/// `BrowserWindow` of a popup.
struct PopupOfDesk {
    desktop: Desktop,
    page: u32,
    pane: Arc<dyn Pane>,
}

impl PopupOfDesk {
    fn fill(&self) {
        if let Some(standing) = self.desktop.link.standing(Some(self.page)) {
            drop(self.pane.place(whole(standing)));
        }
    }
}

impl PopupWindow for PopupOfDesk {
    fn is_destroyed(&self) -> bool {
        self.desktop.link.standing(Some(self.page)).is_none()
    }

    fn web_contents_id(&self) -> u32 {
        self.page
    }

    fn url(&self) -> String {
        self.pane.state().url
    }

    fn set_title(&self, title: &str) {
        let (page, title) = (self.page, title.to_owned());
        self.desktop.link.tell(WindowCall::SetTitle { page, title });
    }

    fn zoom_factor(&self) -> f64 {
        self.pane.state().zoom
    }

    fn set_zoom_factor(&self, factor: f64) {
        drop(self.pane.set_zoom(factor));
    }

    fn reload(&self) {
        drop(self.pane.reload());
    }
}

/// What the page of a popup asks. Nothing here waits for the desk.
struct PopupClient {
    popups: MainThread<Popups>,
    policy: Arc<GuestPolicy>,
    panes: Arc<ShownPanes>,
    /// The pane it came from.
    guest: GuestId,
    page: u32,
}

impl PaneClient for PopupClient {
    fn event(&self, event: PaneEvent) {
        let page = self.page;
        self.popups.tell(move |popups| popups.event(page, &event));
    }

    fn navigation(&self, request: &NavigationRequest) -> bool {
        let is_allowed = request.is_web_page();
        if !is_allowed {
            tracing::warn!(
                "[WINDOW_OPEN] Blocked popup navigation to disallowed URL: {}",
                request.url
            );
        }
        is_allowed
    }

    fn popup(&self, request: PopupRequest) {
        let page = self.page;
        self.popups
            .tell(move |popups| popups.asked_by_popup(page, request));
    }

    fn permission(&self, request: &PermissionRequest) -> bool {
        if request.kind == PermissionKind::CertificateBox {
            // The window is on the screen for as long as its page lives.
            let showing = Some(BrowserPaneVisibility::Showing);
            let has_pane = self.panes.get(self.guest).is_some();
            return is_for_a_person(has_pane, showing, self.panes.is_an_agents(self.guest));
        }
        self.policy.allows(request.kind)
    }

    /// The original shows the progress on the popup's own window, which nobody else hears of.
    fn download(&self, request: &DownloadRequest) -> Option<PathBuf> {
        let download = self.policy.download(&request.file_name, None)?;
        Some(download.path().to_owned())
    }

    fn key(&self, key: &KeyPress) -> bool {
        let pressed = guest_key(key);
        let pressed = PopupKey {
            is_key_down: true,
            key: pressed.key,
            control: pressed.control,
            meta: pressed.meta,
            alt: pressed.alt,
            is_composing: pressed.is_composing,
        };
        let is_own = popup_shortcut_for_input(&pressed).is_some();
        if is_own {
            let page = self.page;
            self.popups.tell(move |popups| popups.key(page, &pressed));
        }
        is_own
    }
}

/// The app around the windows of one pane.
struct AppOfPopups {
    desktop: Desktop,
    panes: Arc<ShownPanes>,
    guest: GuestId,
    background: Rc<dyn Background>,
}

impl PopupApp for AppOfPopups {
    fn parent_window(&self) -> Option<PopupParent> {
        let window = self.panes.get(self.guest)?.window();
        let standing = self.desktop.link.standing(window)?;
        Some(PopupParent {
            web_contents_id: window.unwrap_or_else(|| self.desktop.main_page_id()),
            bounds: rect(standing.bounds),
        })
    }

    fn is_agent_driving(&self) -> bool {
        self.panes.is_driven(self.guest)
    }

    fn show_message(
        &self,
        popup: &Rc<dyn PopupWindow>,
        message: MessageBox,
    ) -> LocalBoxFuture<'static, Result<usize, StepError>> {
        let shown = ShownMessage {
            page: Some(popup.web_contents_id()),
            is_error: message.kind == MessageKind::Error,
            title: message.title,
            message: message.message,
            detail: message.detail,
            buttons: message.buttons,
            plain_buttons: false,
            default_button: message.default_button,
            cancel_button: message.cancel_button,
        };
        let answer = self
            .desktop
            .link
            .ask::<usize>(WindowCall::ShowMessage(shown));
        Box::pin(async move { Ok(answer.await?) })
    }

    fn open_external(&self, url: &str) -> LocalBoxFuture<'static, Result<(), StepError>> {
        let opened = self.desktop.open(url);
        Box::pin(async move { opened.await.map_err(|error| error.to_string().into()) })
    }

    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        self.background.spawn(task);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_popup_fills_the_glass_of_its_window() {
        let standing = Standing {
            content: (520.0, 640.5),
            scale: 1.25,
            ..Standing::default()
        };
        assert_eq!(whole(standing), Rect::new(0, 0, 650, 801));
    }
}
