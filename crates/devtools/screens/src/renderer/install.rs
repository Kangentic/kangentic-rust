//! Puts on `window` what the inspection server reads in a page.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_ui_common::page;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::{
    MountedTerminal, RendererTraceEvent, TerminalGridReport, TerminalGridRows, TerminalGrids,
    TerminalRect, TerminalTrace,
};
use kangentic_ui_utils_text::terminal::scroll_latency_probe::{
    ArmedWindow, RendererRoundTripReading, ScrollLatencyProbe,
};
use kangentic_ui_utils_text::terminal::terminal_webgl::{TerminalRendererStatus, WebglAttachments};
use serde_json::json;
use wasm_bindgen::JsValue;

use super::lag_recorder::iso;
use super::state_mirror::{ActiveElement, PageScroll, StateMirror};
use crate::app::{DevtoolsApp, use_devtools_app};
use crate::page_globals::{PageGlobals, answer};

/// The terminals of the page, as the inspection server asks about them.
pub trait InspectedTerminals {
    /// `readTerminalGrids`
    fn grids(&self) -> Vec<TerminalGridReport>;
    /// `readTerminalGridRows`
    fn grid_rows(&self, session_id: &str) -> Vec<TerminalGridRows>;
    /// `readTerminalRendererTrace`
    fn trace(&self) -> Vec<RendererTraceEvent>;
    /// `readSessionTerminalRect`
    fn rect(&self, session_id: &str) -> Option<TerminalRect>;
    /// `focusSessionTerminalForDevtools`
    fn focus(&self, session_id: &str) -> bool;
    /// `getTerminalRendererReport`
    fn renderers(&self) -> IndexMap<String, TerminalRendererStatus>;
    /// `armScrollLatencyProbe`
    fn arm_latency_probe(&self, duration_ms: f64) -> ArmedWindow;
    /// `readScrollLatencyProbe`
    fn read_latency_probe(&self, time_origin: f64) -> RendererRoundTripReading;
}

/// The terminals of one page, from the parts that know them.
pub struct PageTerminals<Terminal> {
    pub grids: Rc<TerminalGrids<Terminal>>,
    pub trace: Rc<TerminalTrace>,
    pub webgl: WebglAttachments,
    pub probe: Rc<ScrollLatencyProbe>,
}

impl<Terminal: MountedTerminal + 'static> InspectedTerminals for PageTerminals<Terminal> {
    fn grids(&self) -> Vec<TerminalGridReport> {
        self.grids.read_terminal_grids()
    }

    fn grid_rows(&self, session_id: &str) -> Vec<TerminalGridRows> {
        self.grids.read_terminal_grid_rows(session_id)
    }

    fn trace(&self) -> Vec<RendererTraceEvent> {
        self.trace.read()
    }

    fn rect(&self, session_id: &str) -> Option<TerminalRect> {
        self.grids.read_session_terminal_rect(session_id)
    }

    fn focus(&self, session_id: &str) -> bool {
        self.grids.focus_session_terminal_for_devtools(session_id)
    }

    fn renderers(&self) -> IndexMap<String, TerminalRendererStatus> {
        self.webgl.report()
    }

    fn arm_latency_probe(&self, duration_ms: f64) -> ArmedWindow {
        self.probe.arm(duration_ms)
    }

    fn read_latency_probe(&self, time_origin: f64) -> RendererRoundTripReading {
        self.probe.read(time_origin)
    }
}

/// Notes each toast that comes, until what comes back is dropped.
pub fn note_toasts(mirror: &Rc<StateMirror>, now: impl Fn() -> f64 + 'static) -> Subscription {
    let ids = |state: &kangentic_ui_stores::toasts::ToastsState| -> HashSet<String> {
        state.toasts.iter().map(|toast| toast.id.clone()).collect()
    };
    let store = &mirror.stores.toast;
    let known = RefCell::new(ids(&store.get()));
    let mirror = Rc::clone(mirror);
    store.subscribe(move |state, _| {
        let before = known.replace(ids(state));
        for toast in state
            .toasts
            .iter()
            .filter(|toast| !before.contains(&toast.id))
        {
            mirror.push_toast_entry(json!({
                "ts": iso(now()),
                "id": toast.id,
                "message": toast.message,
                "variant": toast.variant,
            }));
        }
    })
}

fn page_scroll() -> PageScroll {
    let body = page::document().and_then(|document| document.body());
    PageScroll {
        active_scroll_y: page::window()
            .and_then(|window| window.scroll_y().ok())
            .unwrap_or_default(),
        page_height: body.map(|body| body.scroll_height()),
    }
}

fn active_element() -> ActiveElement {
    let Some(element) = page::focused() else {
        return ActiveElement::default();
    };
    let body = page::document().and_then(|document| document.body());
    let is_body = body.is_some_and(|body| *body == element);
    let test_id = element.get_attribute("data-testid");
    ActiveElement::describe(
        element.tag_name(),
        &element.id(),
        test_id.as_deref(),
        is_body,
    )
}

fn text(value: &JsValue) -> String {
    value.as_string().unwrap_or_default()
}

/// What `DevtoolsBootstrap` started. Dropping it ends all of it.
struct Installed {
    app: DevtoolsApp,
    _toasts: Subscription,
    _globals: PageGlobals,
}

impl Installed {
    fn new(app: &DevtoolsApp) -> Option<Self> {
        let mut globals = PageGlobals::new()?;
        // A terminal that takes the focus tells its screen, and the server's call comes from outside.
        let screens = Rc::new(Screens::here());

        let mirror = Rc::clone(&app.mirror);
        globals.call("__kangenticPreviewSnapshot", move |_, _| {
            let ts = iso(js_sys::Date::now());
            let snapshot = mirror.build_preview_snapshot(ts, page_scroll(), active_element());
            answer(&snapshot.map_err(|error| wasm_bindgen::JsError::new(&error.to_string()))?)
        });
        let mirror = Rc::clone(&app.mirror);
        globals.call("__kangenticPreviewStoreState", move |name, path| {
            answer(
                &mirror
                    .stores
                    .read(&text(&name), path.as_string().as_deref()),
            )
        });

        let terminals = Rc::clone(&app.terminals);
        globals.call("__kangenticTerminalGrids", move |_, _| {
            answer(&terminals.grids())
        });
        let terminals = Rc::clone(&app.terminals);
        globals.call("__kangenticTerminalGridRows", move |session_id, _| {
            answer(&terminals.grid_rows(&text(&session_id)))
        });
        let terminals = Rc::clone(&app.terminals);
        globals.call("__kangenticTerminalTrace", move |_, _| {
            answer(&terminals.trace())
        });
        let [arms, reads, finds, focuses] = std::array::from_fn(|_| Rc::clone(&app.terminals));
        let lag_page = Rc::clone(&app.page);
        globals.methods(
            "__kangenticScrollLatency",
            [
                (
                    "arm",
                    Box::new(move |duration_ms, _| {
                        answer(&arms.arm_latency_probe(duration_ms.as_f64().unwrap_or(f64::NAN)))
                    }),
                ),
                (
                    "read",
                    Box::new(move |_, _| answer(&reads.read_latency_probe(lag_page.time_origin()))),
                ),
                (
                    "terminalRect",
                    Box::new(move |session_id, _| answer(&finds.rect(&text(&session_id)))),
                ),
                (
                    "focusTerminal",
                    Box::new(move |session_id, _| {
                        let _screens = screens.enter();
                        Ok(focuses.focus(&text(&session_id)).into())
                    }),
                ),
            ],
        );

        app.lag.start();
        let lag = app.lag.clone();
        globals.call("__kangenticLagReport", move |_, _| answer(&lag.report()));
        let lag = app.lag.clone();
        globals.call("__kangenticTakeLagRecords", move |_, _| {
            answer(&lag.take_records())
        });
        let terminals = Rc::clone(&app.terminals);
        globals.call("__kangenticTerminalRenderers", move |_, _| {
            answer(&terminals.renderers())
        });

        let page = Rc::clone(&app.page);
        Some(Self {
            app: app.clone(),
            _toasts: note_toasts(&app.mirror, move || page.now()),
            _globals: globals,
        })
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        self.app.lag.stop();
    }
}

/// Lets the inspection server read this page while it is mounted. It draws nothing.
#[component]
pub fn DevtoolsBootstrap() -> Element {
    let app = use_devtools_app();
    let installed = use_hook(|| Rc::new(RefCell::new(None)));
    let ends = Rc::clone(&installed);
    use_effect(move || {
        // The old one takes its functions away first, or it would take the new ones.
        drop(installed.take());
        installed.replace(Installed::new(&app));
    });
    use_drop(move || drop(ends.take()));
    rsx! {}
}
