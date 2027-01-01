use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::poll_fn;
use kangentic_i18n::t;
use kangentic_shared_domain::browser::browser_partition_for_owner;
use kangentic_shared_types::Number;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::layout::centered_spinner::CenteredSpinner;
use kangentic_ui_common::page::{self, Timeout, use_element_ref};
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_utils_board::browser::browser_navigation_registry::BrowserNavigationTarget;

use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::artifacts::view::designer_sign::DesignerEdge;
use crate::guest::{Guest, GuestEvent, GuestPage};
use crate::messages::{EnsureJar, MarkLiveLinkGuest};
use crate::page_state::escape_owned_elsewhere;

/// How long the page waits for the task's sign-ins before it loads without them.
const JAR_SYNC_CAP_MS: i32 = 3000;
/// How long a page that never stops loading stays covered.
const LOAD_COVER_CAP_MS: i32 = 3000;
/// A key's name, which no language changes.
const ESCAPE_KEY_LABEL: &str = "Esc";

/// Runs once the live page is gone, and maybe after everything around it. So it may ask the stores and must not
/// touch a signal.
#[derive(Clone)]
pub struct OnLivePageClosed(Rc<dyn Fn()>);

impl OnLivePageClosed {
    pub fn new(call: impl Fn() + 'static) -> Self {
        Self(Rc::new(call))
    }
}

impl PartialEq for OnLivePageClosed {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The page of a live link.
struct LivePage {
    app: ArtifactsApp,
    screens: Screens,
    guest: RefCell<Option<Rc<dyn Guest>>>,
    guest_id: Cell<Option<i64>>,
    /// Its first address has loaded, so the next one is a move.
    arrived: Cell<bool>,
    /// The person can see it, so what it does now is their doing.
    uncovered: Cell<bool>,
    moved: Cell<bool>,
    onleave: EventHandler<bool>,
}

impl LivePage {
    fn guest(&self) -> Option<Rc<dyn Guest>> {
        self.guest.borrow().clone()
    }

    /// Comes from the page's own components and from outside of them.
    fn leave(&self) {
        let _screens = self.screens.enter();
        self.onleave.call(self.moved.get());
    }

    fn ready(&self, may_take_focus: Option<Callback<(), bool>>) {
        let Some(guest) = self.guest() else {
            return;
        };
        let Some(id) = guest.id().filter(|id| self.guest_id.get() != Some(*id)) else {
            return;
        };
        let is_first_load = self.guest_id.replace(Some(id)).is_none();
        let marked = self.app.ask(MarkLiveLinkGuest {
            web_contents_id: Number::from(id),
        });
        let app = self.app.clone();
        drop(self.app.start(async move {
            if let Err(error) = marked.await {
                app.ids
                    .report_failure("local-artifacts", "mark-live-link-guest", &error);
            }
        }));
        if is_first_load && may_take_focus.is_none_or(|may_take_focus| may_take_focus.call(())) {
            guest.focus();
        }
    }
}

impl BrowserNavigationTarget for LivePage {
    fn is_active(&self) -> bool {
        false
    }

    fn web_contents_id(&self) -> Option<i64> {
        self.guest_id.get()
    }

    fn can_go_back(&self) -> bool {
        true
    }

    fn can_go_forward(&self) -> bool {
        self.guest().is_some_and(|guest| guest.can_go_forward())
    }

    fn go_back(&self) {
        match self.guest().filter(|guest| guest.can_go_back()) {
            Some(guest) => guest.go_back(),
            None => self.leave(),
        }
    }

    fn go_forward(&self) {
        if let Some(guest) = self.guest() {
            guest.go_forward();
        }
    }
}

/// Lets the work that is ready now go first. The original waits with `setTimeout(call, 0)`, which also lets the
/// browser handle what it has waiting. Here only what this drawing took away has to be gone.
async fn after_the_rest() {
    let mut has_waited = false;
    poll_fn(|context| {
        if std::mem::replace(&mut has_waited, true) {
            return std::task::Poll::Ready(());
        }
        context.waker().wake_by_ref();
        std::task::Poll::Pending
    })
    .await;
}

/// The page a link leads to, live and with the task's own sign-ins, over the saved copy.
#[component]
pub fn LiveLinkPage(
    project_id: String,
    task_id: String,
    url: String,
    leave_tip: String,
    /// Whether the page may take the keyboard when it has loaded. Without one it does.
    may_take_focus: Option<Callback<(), bool>>,
    /// Told whether the person moved the page from where it opened.
    onleave: EventHandler<bool>,
    onclosed: OnLivePageClosed,
    /// Whether the Designer works. This page covers the canvas and the edge on it, so it draws one of its own.
    designer_sign: Option<bool>,
) -> Element {
    let app = use_artifacts_app();
    let container = use_element_ref();
    let live = use_hook(|| {
        Rc::new(LivePage {
            app: app.clone(),
            screens: Screens::here(),
            guest: RefCell::default(),
            guest_id: Cell::default(),
            arrived: Cell::default(),
            uncovered: Cell::default(),
            moved: Cell::default(),
            onleave,
        })
    });
    let partition = use_hook(|| browser_partition_for_owner(Some(&project_id), Some(&task_id)));
    let mut jar_synced = use_signal(|| false);
    let mut loaded = use_signal(|| false);
    use_effect_on((project_id, task_id), {
        let app = app.clone();
        move |(project_id, task_id)| {
            let life = Life::default();
            let mut mark_synced = {
                let life = life.clone();
                move || {
                    if !life.is_over() && !*jar_synced.peek() {
                        jar_synced.set(true);
                    }
                }
            };
            let mark_late = mark_synced.clone();
            let timeout = Timeout::new(JAR_SYNC_CAP_MS, mark_late);
            let ensured = app.ask(EnsureJar {
                task_id: task_id.clone(),
                project_id: project_id.clone(),
            });
            drop(app.start(async move {
                // The core has reported a failure, and the page loads all the same.
                let _ = ensured.await;
                mark_synced();
            }));
            (timeout, life.end_on_drop())
        }
    });
    let closes = use_hook(|| Rc::new(RefCell::new(onclosed.clone())));
    closes.replace(onclosed);
    use_drop({
        let app = app.clone();
        move || {
            drop(app.start(async move {
                after_the_rest().await;
                let OnLivePageClosed(call) = closes.borrow().clone();
                call();
            }));
        }
    });
    let mut uncover = {
        let live = Rc::clone(&live);
        move || {
            live.uncovered.set(true);
            if !*loaded.peek() {
                loaded.set(true);
            }
        }
    };
    use_effect_on(jar_synced(), {
        let uncover = uncover.clone();
        move |jar_synced| jar_synced.then(|| Timeout::new(LOAD_COVER_CAP_MS, uncover))
    });
    use_effect_on((), {
        let live = Rc::clone(&live);
        move |()| {
            let target: Rc<dyn BrowserNavigationTarget> = live.clone();
            let registration = live.app.navigation_targets.register(target);
            let escaped = Rc::clone(&live);
            let hearing = live
                .app
                .elsewhere
                .on_live_link_escape(Box::new(move |guest| {
                    if escaped.guest_id.get().map(Number::from) == Some(guest) {
                        escaped.leave();
                    }
                }));
            (registration, hearing)
        }
    });
    page::use_document_capture(true, "keydown", {
        let live = Rc::clone(&live);
        move |event| {
            if !page::is_key(&event, "Escape") || escape_owned_elsewhere(&event) {
                return;
            }
            event.prevent_default();
            event.stop_immediate_propagation();
            live.leave();
        }
    });
    page::use_document_capture(true, "pointerdown", {
        let (live, container) = (Rc::clone(&live), container.clone());
        move |event| {
            if !container.contains(page::target_node(&event).as_ref()) {
                live.leave();
            }
        }
    });
    let onguest = use_callback({
        let live = Rc::clone(&live);
        move |guest: Rc<dyn Guest>| {
            live.guest.replace(Some(guest));
        }
    });
    let onevent = use_callback({
        let live = Rc::clone(&live);
        move |event: GuestEvent| match event {
            GuestEvent::DomReady => live.ready(may_take_focus),
            GuestEvent::Navigated => {
                if live.arrived.replace(true) {
                    live.moved.set(true);
                }
            }
            GuestEvent::NavigatedInPage { is_main_frame } => {
                if live.uncovered.get() && is_main_frame != Some(false) {
                    live.moved.set(true);
                }
            }
            GuestEvent::FrameNavigated { is_main_frame } => {
                if live.uncovered.get() && is_main_frame == Some(false) {
                    live.moved.set(true);
                }
            }
            GuestEvent::StoppedLoading => uncover(),
            GuestEvent::LoadFailed { .. } => {}
        }
    });
    let drawn = jar_synced().then(|| {
        app.elsewhere.guest_page(GuestPage {
            src: url,
            partition,
            plugins: false,
            popups: true,
            shows_edge: designer_sign == Some(true),
            test_id: "artifact-live-link-webview",
            onguest,
            onevent,
        })
    });
    rsx! {
        div {
            onmounted: move |event| container.keep(&event),
            class: "absolute inset-0 z-30 flex flex-col bg-surface",
            "data-testid": "artifact-live-link",
            div { class: "flex h-9 flex-shrink-0 items-center justify-end border-b border-edge px-2",
                Tooltip {
                    label: leave_tip,
                    draw: move |tip: Vec<Attribute>| {
                        let live = Rc::clone(&live);
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| live.leave(),
                                class: "flex items-center gap-2 rounded-full bg-accent/15 px-2.5 py-1 text-xs font-medium text-accent hover:bg-accent/25",
                                "data-testid": "artifact-live-link-chip",
                                ..tip,
                                span { class: "h-1.5 w-1.5 rounded-full bg-current", "aria-hidden": "true" }
                                {t!("Live")}
                                kbd { class: "rounded border border-current/40 px-1 font-sans text-[11px] leading-4 opacity-80", {ESCAPE_KEY_LABEL} }
                            }
                        }
                    },
                }
            }
            div { class: "relative min-h-0 flex-1 bg-white",
                {drawn}
                if !loaded() {
                    CenteredSpinner { test_id: "artifact-live-link-loading", class: "absolute inset-0 bg-surface" }
                }
                if let Some(working) = designer_sign {
                    DesignerEdge { working }
                }
            }
        }
    }
}
