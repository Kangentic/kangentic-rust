//! Opens pages in browser panes: the ones the app shows, and the hidden ones agents and pictures use.
//!
//! The original gives a hidden page a window of its own that draws offscreen. Here it is a hidden pane in one
//! of the app's windows. It draws all the same, but as fast as the browser likes: a pane has no frame rate to
//! set.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::guest_page_script::guest_page_script;
use kangentic_browser_cdp::{CommandError, Subscription, WindowState};
use kangentic_browser_pane::{
    CdpEvents, Pane, PaneError, PaneEvent, PaneSetup, PaneSystem, Place, PopupRequest,
    ProcessFailure, ProfileName, Rect, Reply, WindowHandle,
};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::lanes::hidden_pages::{
    FailedFrame, HiddenPage, HiddenPageReply, HiddenPageRequest, HiddenPageUse, HiddenPages,
};
use crate::pane::downloads::DownloadWindow;
use crate::pane::guest_policy::GuestPolicy;
use crate::pane::pane_page::{PageParts, PaneApp, PanePage};
use crate::registry::guest_stores::ViewportSize;
use crate::registry::guests::{GuestKind, GuestPage};
use crate::sync::{guarded, lock};

/// The browser profile of a cookie jar, by the jar's partition name.
///
/// # Errors
/// When the name is none of the app's jars.
pub(crate) fn profile_of(partition: &str) -> Result<ProfileName, CommandError> {
    let jar = partition.strip_prefix("persist:").unwrap_or(partition);
    ProfileName::from_jar(jar).map_err(|error| CommandError::new(error.to_string()))
}

/// A page the app shows.
pub struct PageRequest {
    /// The name of its cookie jar.
    pub jar: String,
    pub place: Place,
    pub app: Arc<dyn PaneApp>,
}

/// Opens every page of the app, and knows which cookie jars are in use.
pub struct PanePages {
    panes: Arc<dyn PaneSystem>,
    policy: Arc<GuestPolicy>,
    runtime: Handle,
    open: Mutex<Vec<(ProfileName, Weak<PanePage>)>>,
    /// The pages on their way to each jar. Each ends when its [`PageOnItsWay`] goes.
    on_their_way: Mutex<HashMap<ProfileName, Vec<watch::Receiver<()>>>>,
}

/// Says that a jar is about to have a page, until it is dropped. Its cookies are asked of that page then, and no hidden
/// page is opened for them.
pub struct PageOnItsWay(
    #[expect(dead_code, reason = "it ends the waiting when it is dropped")] watch::Sender<()>,
);

impl PanePages {
    #[must_use]
    pub fn new(panes: Arc<dyn PaneSystem>, policy: Arc<GuestPolicy>, runtime: Handle) -> Self {
        Self {
            panes,
            policy,
            runtime,
            open: Mutex::default(),
            on_their_way: Mutex::default(),
        }
    }

    /// Call it before the page of this jar is opened, and drop the answer when the page can be used.
    ///
    /// # Errors
    /// When the jar's name is unknown.
    pub fn page_is_coming(&self, jar: &str) -> Result<PageOnItsWay, CommandError> {
        let profile = profile_of(jar)?;
        let (over, waits) = watch::channel(());
        let mut on_their_way = lock(&self.on_their_way);
        // One whose sender is gone has come.
        on_their_way.retain(|_, pages| {
            pages.retain(|page| page.has_changed().is_ok());
            !pages.is_empty()
        });
        on_their_way.entry(profile).or_default().push(waits);
        Ok(PageOnItsWay(over))
    }

    /// Until none of the pages has to come that are on their way to this jar now.
    pub(crate) async fn page_has_come(&self, profile: &ProfileName) {
        let pages = lock(&self.on_their_way).get(profile).cloned();
        for mut page in pages.unwrap_or_default() {
            // It only ever ends.
            let _ = page.changed().await;
        }
    }

    pub(crate) fn panes(&self) -> &Arc<dyn PaneSystem> {
        &self.panes
    }

    pub(crate) const fn runtime(&self) -> &Handle {
        &self.runtime
    }

    /// A blank page. Its cookie jar has to have the project's sign-ins before it loads anything.
    ///
    /// # Errors
    /// When the jar's name is unknown or the browser refuses.
    pub async fn open(&self, request: PageRequest) -> Result<Arc<PanePage>, CommandError> {
        self.open_as(GuestKind::Pane, request).await
    }

    async fn open_as(
        &self,
        kind: GuestKind,
        request: PageRequest,
    ) -> Result<Arc<PanePage>, CommandError> {
        let profile = profile_of(&request.jar)?;
        let policy = Arc::clone(&self.policy);
        let parts = PageParts::new(kind, request.app, policy, self.runtime.clone());
        let setup = PaneSetup {
            place: request.place,
            client: parts.client(),
            // This browser's own names no Electron to take out.
            user_agent: None,
            start_scripts: vec![guest_page_script()],
            shows_dialogs: false,
        };
        let pane = self.panes.create(&profile, setup).await;
        let pane = pane.map_err(|error: PaneError| CommandError::new(error.to_string()))?;
        let page = Arc::new(parts.with_pane(pane));
        let mut open = lock(&self.open);
        open.retain(|(_, page)| page.strong_count() > 0);
        open.push((profile, Arc::downgrade(&page)));
        Ok(page)
    }

    /// The pane of a page that uses this jar now and can answer.
    pub(crate) fn pane_in(&self, profile: &ProfileName) -> Option<Arc<dyn Pane>> {
        use kangentic_browser_cdp::Surface;
        let pages: Vec<_> = lock(&self.open)
            .iter()
            .filter(|(jar, _)| jar == profile)
            .filter_map(|(_, page)| page.upgrade())
            .collect();
        let live = pages
            .into_iter()
            .find(|page| !page.is_destroyed() && !page.is_crashed());
        live.map(|page| Arc::clone(page.pane()))
    }
}

/// A window of the app that hidden panes can sit in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HiddenPlace {
    pub window: WindowHandle,
    /// Its display's.
    pub scale_factor: f64,
}

/// What hidden pages need of the app.
pub trait HiddenPageHost: Send + Sync {
    /// The app's main window, from a value the app keeps. `None` once it is gone.
    fn place(&self) -> Option<HiddenPlace>;

    /// An agent's hidden page wants a new window. The original hands its address to the computer's own
    /// browser, by the rule for the app's windows. Runs on the window's thread.
    fn popup(&self, request: PopupRequest);

    /// `render-process-gone` of the page that shows `url`.
    fn page_failed(&self, failure: &ProcessFailure, url: &str);
}

/// The app around a page nobody sees.
struct HiddenApp {
    host: Arc<dyn HiddenPageHost>,
    is_picture_only: bool,
    runtime: Handle,
    /// Not there yet while the page is made. It is blank then.
    page: OnceLock<Weak<PanePage>>,
}

impl PaneApp for HiddenApp {
    /// `window.close()` closes the page's own window in the original, and a pane only says so.
    fn event(&self, event: &PaneEvent) {
        let page = self.page.get().cloned();
        if let PaneEvent::ProcessFailed(failure) = event {
            let page = page.as_ref().and_then(Weak::upgrade);
            let url = page.map(|page| page.pane().state().url).unwrap_or_default();
            return self.host.page_failed(failure, &url);
        }
        if *event != PaneEvent::CloseRequested {
            return;
        }
        if let Some(page) = page {
            // Not inside the browser's own call.
            self.runtime.spawn(async move {
                if let Some(page) = page.upgrade() {
                    page.close();
                }
            });
        }
    }

    fn popup(&self, request: PopupRequest) {
        if !self.is_picture_only {
            self.host.popup(request);
        }
    }

    fn window(&self) -> Option<WindowState> {
        Some(WindowState {
            minimized: false,
            visible: false,
        })
    }

    /// The original tells the page's own window, which shows nothing.
    fn download_window(&self) -> Option<Arc<dyn DownloadWindow>> {
        None
    }
}

const fn scale_of(purpose: HiddenPageUse, place: &HiddenPlace) -> f64 {
    if purpose.is_at_display_scale() {
        place.scale_factor
    } else {
        1.0
    }
}

/// The bounds of a hidden page of this size at the corner of its window.
#[must_use]
pub fn pixels(size: ViewportSize, scale: f64) -> Rect {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a size on a screen, and `as` stops at the ends"
    )]
    let pixel = |css: f64| (css * scale).round() as i32;
    Rect::new(0, 0, pixel(size.width), pixel(size.height))
}

/// Opens hidden pages. [`PaneHiddenPages`] is what the lanes take.
pub struct PaneHiddenPages {
    pages: Arc<PanePages>,
    host: Arc<dyn HiddenPageHost>,
}

impl PaneHiddenPages {
    #[must_use]
    pub const fn new(pages: Arc<PanePages>, host: Arc<dyn HiddenPageHost>) -> Self {
        Self { pages, host }
    }
}

impl HiddenPages for PaneHiddenPages {
    fn open(&self, request: HiddenPageRequest) -> HiddenPageReply {
        let (pages, host) = (Arc::clone(&self.pages), Arc::clone(&self.host));
        Box::pin(async move {
            let place = host.place();
            let place =
                place.ok_or_else(|| CommandError::new("the app has no window for the page"))?;
            let is_picture_only = request.purpose.is_picture_only();
            let scale = scale_of(request.purpose, &place);
            let app = Arc::new(HiddenApp {
                host: Arc::clone(&host),
                is_picture_only,
                runtime: pages.runtime().clone(),
                page: OnceLock::new(),
            });
            let page = pages
                .open_as(
                    GuestKind::HiddenWindow,
                    PageRequest {
                        jar: request.jar,
                        place: Place {
                            window: place.window,
                            bounds: pixels(request.size, scale),
                            is_shown: false,
                        },
                        app: Arc::clone(&app) as Arc<dyn PaneApp>,
                    },
                )
                .await?;
            // Set once, here.
            let _ = app.page.set(Arc::downgrade(&page));
            if is_picture_only {
                drop(page.pane().set_muted(true));
            }
            let hidden = HiddenPane {
                page,
                purpose: request.purpose,
                host,
                scale: Mutex::new(scale),
                size: Mutex::new(request.size),
                runtime: pages.runtime().clone(),
            };
            hidden.lay_out(request.size);
            Ok(Arc::new(hidden) as Arc<dyn HiddenPage>)
        })
    }
}

struct HiddenPane {
    page: Arc<PanePage>,
    purpose: HiddenPageUse,
    host: Arc<dyn HiddenPageHost>,
    /// The last one known. The app's window can go to another display.
    scale: Mutex<f64>,
    size: Mutex<ViewportSize>,
    runtime: Handle,
}

impl HiddenPane {
    /// A picture is drawn at a scale of 1, whatever the display has.
    fn lay_out(&self, size: ViewportSize) {
        if self.purpose.is_at_display_scale() {
            return;
        }
        let Rect { width, height, .. } = pixels(size, 1.0);
        let metrics =
            json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false });
        drop(
            self.page
                .pane()
                .send(None, "Emulation.setDeviceMetricsOverride", metrics),
        );
    }
}

impl HiddenPage for HiddenPane {
    fn page(&self) -> Arc<dyn GuestPage> {
        Arc::clone(&self.page) as Arc<dyn GuestPage>
    }

    fn size(&self) -> ViewportSize {
        *lock(&self.size)
    }

    fn resize(&self, size: ViewportSize) {
        *lock(&self.size) = size;
        let place = self.host.place();
        let scale = {
            let mut scale = lock(&self.scale);
            if let Some(place) = place {
                *scale = scale_of(self.purpose, &place);
            }
            *scale
        };
        drop(self.page.pane().place(pixels(size, scale)));
        self.lay_out(size);
    }

    fn close(&self) {
        self.page.close();
    }

    fn on_frame_failed(
        &self,
        listener: Box<dyn Fn(FailedFrame<'_>) + Send + Sync>,
    ) -> Subscription {
        self.page.keep_frames_from_driver();
        let pane = Arc::clone(self.page.pane());
        // All of it is in line before the page's first load.
        let events = pane.events(&[
            "Network.requestWillBeSent",
            "Network.loadingFailed",
            "Target.attachedToTarget",
        ]);
        listen_in(&*pane, None);
        let tree = pane.send(None, "Page.getFrameTree", json!({}));
        let watching = self.runtime.spawn(async move {
            let Ok(tree) = tree.await else { return };
            let main_frame = tree["frameTree"]["frame"]["id"]
                .as_str()
                .unwrap_or_default();
            watch_frames(&*pane, events, main_frame, &*listener).await;
        });
        Subscription::new(AbortOnDrop(watching.abort_handle()))
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Has the browser tell of the requests of a page or of one of its frames. A frame that is sandboxed or from
/// another site speaks for itself, and waits until it is listened to.
fn listen_in(pane: &dyn Pane, session: Option<&str>) {
    let attach = json!({
        "autoAttach": true,
        "waitForDebuggerOnStart": true,
        "flatten": true,
        "filter": [{ "type": "iframe" }],
    });
    // These fail only for a page or a frame that is gone, and nobody waits for what it would have told.
    drop(pane.send(session, "Network.enable", json!({})));
    drop(pane.send(session, "Target.setAutoAttach", attach));
    if session.is_some() {
        // It fails only for a frame that is gone.
        drop(pane.send(session, "Runtime.runIfWaitingForDebugger", json!({})));
    }
}

/// The address of the browser's own error page, as a page's requests name it.
const ERROR_PAGE: &str = "chrome-error://";

/// The addresses that the frames of a tree should have shown, where they show the browser's own error page.
fn missed_addresses(tree: &Value) -> Vec<String> {
    let missed = tree["frame"]["unreachableUrl"].as_str();
    let children = tree["childFrames"].as_array().into_iter().flatten();
    missed
        .map(str::to_owned)
        .into_iter()
        .chain(children.flat_map(missed_addresses))
        .collect()
}

/// Calls `listener` for each document that did not load in a frame of the page.
///
/// A frame that the rules of its own page forbid asks for nothing, so no request of it fails. The tree of frames
/// names its address. It is read when the browser's error page gets a target of its own, and when the error page
/// asks for its pictures, because in a sandboxed frame it stays in that frame's target. One that a server refused
/// can be told more than once.
async fn watch_frames(
    pane: &dyn Pane,
    events: Reply<CdpEvents>,
    main_frame: &str,
    listener: &(dyn Fn(FailedFrame<'_>) + Send + Sync),
) {
    let Ok(mut events) = events.await else { return };
    let mut asked: HashMap<String, String> = HashMap::new();
    let mut error_pages = HashSet::new();
    let mut trees: JoinSet<Result<Value, PaneError>> = JoinSet::new();
    let tell = |url: &str, error: &str| {
        guarded("[browser-pane] a frame listener", || {
            listener(FailedFrame { url, error });
        });
    };
    loop {
        let event = tokio::select! {
            event = events.recv() => event,
            Some(tree) = trees.join_next() => {
                if let Ok(Ok(tree)) = tree {
                    for url in missed_addresses(&tree["frameTree"]) {
                        tell(&url, "net::ERR_FAILED");
                    }
                }
                continue;
            }
        };
        let Some(event) = event else { return };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let request = text(&event.params["requestId"]);
        if &*event.method == "Target.attachedToTarget" {
            let session = event.params["sessionId"].as_str();
            listen_in(pane, session);
            trees.spawn(pane.send(session, "Page.getFrameTree", json!({})));
        } else if &*event.method == "Network.loadingFailed" {
            if let Some(url) = asked.remove(&request) {
                tell(&url, &text(&event.params["errorText"]));
            }
        } else if text(&event.params["documentURL"]).starts_with(ERROR_PAGE) {
            if error_pages.insert(text(&event.params["loaderId"])) {
                let session = event.session.as_deref();
                trees.spawn(pane.send(session, "Page.getFrameTree", json!({})));
            }
        } else if event.params["type"] == "Document" && event.params["frameId"] != main_frame {
            asked.insert(request, text(&event.params["request"]["url"]));
        }
    }
}
