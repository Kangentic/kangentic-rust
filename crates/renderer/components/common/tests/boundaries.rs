//! What a failed component shows and tells the core: `ErrorBoundary.tsx` and `PanelErrorBoundary.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::{Mutation, Mutations, NoOpMutations};
use dioxus::prelude::*;
use dioxus_html::{
    PlatformEventData, SerializedHtmlEventConverter, SerializedMouseData, set_event_converter,
};
use futures_util::FutureExt;
use kangentic_core_link::Failure;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::failures::error_boundary::ErrorBoundary;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_common::failures::root_restart_failure::RootRestartFailure;
use kangentic_ui_common::messages::{Restart, SetFocused, send};
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_kit::use_core;
use serde_json::json;

#[derive(Default)]
struct Development {
    /// How often the window was told that no terminal of it has the focus.
    let_go: Rc<Cell<u32>>,
}

impl Outside for Development {
    fn can_restart_app(&self) -> bool {
        true
    }

    fn no_terminal_is_focused(&self) {
        self.let_go.set(self.let_go.get() + 1);
    }
}

/// The app as it ships, which has no call that restarts it for new code.
struct Shipped;

impl Outside for Shipped {}

#[component]
fn Fails(text: String) -> Element {
    Err(std::io::Error::other(text))?
}

/// Draws the page, and lets everything it started run.
fn shown(page: fn() -> Element) -> (String, Vec<(&'static str, serde_json::Value)>) {
    shown_in(|| Rc::new(Development::default()), page)
}

fn shown_in(
    outside: fn() -> Rc<dyn Outside>,
    page: fn() -> Element,
) -> (String, Vec<(&'static str, serde_json::Value)>) {
    let core = FakeCore::default();
    let given = core.clone();
    let mut dom = VirtualDom::new_with_props(
        move |page: fn() -> Element| {
            let core = given.clone();
            use_core_provider(move || Core::new(core));
            use_outside_provider(outside);
            page()
        },
        page,
    );
    dom.rebuild_in_place();
    for _ in 0..8 {
        dom.wait_for_work().now_or_never();
        dom.render_immediate(&mut NoOpMutations);
    }
    (dioxus_ssr::render(&dom), core.asked())
}

#[test]
fn there_is_no_restart_where_nothing_can_restart_the_app() {
    let page = || {
        rsx! {
            ErrorBoundary { Fails { text: "no such column" } }
        }
    };
    let (html, _) = shown_in(|| Rc::new(Shipped), page);
    assert!(html.contains("Try again"), "{html}");
    assert!(!html.contains("Restart"), "{html}");
    let (html, _) = shown(page);
    assert!(html.contains("root-error-restart"), "{html}");
}

#[test]
fn a_restart_that_failed_says_why() {
    let (html, _) = shown(|| {
        let error = CaughtError {
            name: Some("Error".to_owned()),
            message: "Error invoking remote method 'dev:restart': Error: Disk is full".to_owned(),
            ..CaughtError::default()
        };
        rsx! {
            RootRestartFailure { error }
        }
    });
    assert!(html.contains("root-error-restart-failure"), "{html}");
    assert!(html.contains("Disk is full"), "{html}");
}

#[test]
fn the_window_shows_what_went_wrong_and_reports_it() {
    let (html, asked) = shown(|| {
        rsx! {
            ErrorBoundary { Fails { text: "no such column" } }
        }
    });
    for text in [
        "Something went wrong",
        "no such column",
        "Reload",
        "Try again",
        "Restart",
    ] {
        assert!(html.contains(text), "{text} in {html}");
    }
    let expected = [
        ("session:setFocused", json!({ "sessionIds": [] })),
        (
            "analytics:trackRendererError",
            json!({ "message": "no such column", "context": { "boundary": "root" } }),
        ),
    ];
    assert_eq!(asked, expected);
}

#[test]
fn a_panel_names_itself_and_leaves_the_rest() {
    let (html, asked) = shown(|| {
        rsx! {
            ErrorBoundary {
                p { "The rest" }
                PanelErrorBoundary { panel: "Changes", label: "änderungen", Fails { text: "no such file" } }
            }
        }
    });
    for text in [
        "The rest",
        "Failed to load the änderungen",
        "no such file",
        "Retry",
    ] {
        assert!(html.contains(text), "{text} in {html}");
    }
    assert!(!html.contains("Something went wrong"));
    let context = json!({ "boundary": "panel", "panel": "Changes" });
    let expected = json!({ "message": "no such file", "context": context });
    assert_eq!(asked, [("analytics:trackRendererError", expected)]);
}

#[test]
fn a_panel_whose_code_did_not_load_offers_to_reload() {
    let (html, _) = shown(|| {
        rsx! {
            PanelErrorBoundary { Fails { text: "Failed to fetch dynamically imported module: /a.js" } }
        }
    });
    assert!(html.contains("Failed to load the panel"), "{html}");
    let button = html.split("panel-error-retry").nth(1).expect("a button");
    assert!(
        button.contains("Reload") && !button.contains("Retry"),
        "{button}"
    );
}

static IS_BROKEN: GlobalSignal<bool> = Signal::global(|| false);

/// A terminal of the window. It tells the core what it shows when it is mounted, as the layout does.
#[component]
fn Terminal() -> Element {
    let core = use_core();
    use_hook(|| {
        let session_ids = vec!["s1".to_owned()];
        send(&core, SetFocused { session_ids });
    });
    if IS_BROKEN() {
        Err(std::io::Error::other("no such column"))?;
    }
    rsx! {
        p { "A terminal" }
    }
}

/// Draws until nothing is left to do, and gives the elements that began to listen for a click.
fn settle(dom: &mut VirtualDom) -> Vec<dioxus::core::ElementId> {
    let mut drawn = Mutations::default();
    for _ in 0..8 {
        dom.wait_for_work().now_or_never();
        dom.render_immediate(&mut drawn);
    }
    let listeners = drawn.edits.iter().filter_map(|edit| match edit {
        Mutation::NewEventListener { name, id } if name == "click" => Some(*id),
        _ => None,
    });
    listeners.collect()
}

fn click(dom: &VirtualDom, button: dioxus::core::ElementId) {
    set_event_converter(Box::new(SerializedHtmlEventConverter));
    let data = PlatformEventData::new(Box::new(SerializedMouseData::default()));
    let event = Event::new(Rc::new(data) as Rc<dyn std::any::Any>, true);
    dom.runtime().handle_event("click", event, button);
}

/// Each try that fails is one report, and no try starts by itself. Once the data is good again, a try shows it.
#[test]
fn a_panel_reports_each_try_once_and_shows_its_content_once_it_works() {
    let core = FakeCore::default();
    let given = core.clone();
    let mut dom = VirtualDom::new_with_props(
        move |()| {
            let core = given.clone();
            use_core_provider(move || Core::new(core));
            use_outside_provider(|| Rc::new(Development::default()));
            rsx! {
                PanelErrorBoundary { panel: "Terminal", Terminal {} }
            }
        },
        (),
    );
    dom.rebuild_in_place();
    settle(&mut dom);
    dom.in_scope(ScopeId::ROOT, || *IS_BROKEN.write() = true);
    let mut retry = *settle(&mut dom).last().expect("a button");
    let reports = || {
        let asked = core.asked().into_iter();
        asked
            .filter(|(name, _)| *name == "analytics:trackRendererError")
            .count()
    };
    assert_eq!(reports(), 1);

    for tries in 2..=3 {
        click(&dom, retry);
        // The button that is drawn anew listens anew.
        retry = settle(&mut dom).last().copied().unwrap_or(retry);
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("no such column"), "{html}");
        assert_eq!(reports(), tries);
    }

    dom.in_scope(ScopeId::ROOT, || *IS_BROKEN.write() = false);
    click(&dom, retry);
    settle(&mut dom);
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("A terminal") && !html.contains("panel-error-boundary"),
        "{html}"
    );
    assert_eq!(reports(), 3);
}

/// The case of `tests/ui/root-boundary-releases-focus.spec.ts`. It breaks the window with a value that the port's
/// types have not. The window itself also has to forget which terminals had the focus, or none of them is painted again
/// after a try.
#[test]
fn try_again_mounts_the_window_anew_and_its_terminals_tell_the_core() {
    let core = FakeCore::default();
    let (given, let_go) = (core.clone(), Rc::<Cell<u32>>::default());
    let told = Rc::clone(&let_go);
    let mut dom = VirtualDom::new_with_props(
        move |()| {
            let (core, let_go) = (given.clone(), Rc::clone(&told));
            use_core_provider(move || Core::new(core));
            use_outside_provider(move || Rc::new(Development { let_go }));
            rsx! {
                ErrorBoundary { Terminal {} }
            }
        },
        (),
    );
    dom.rebuild_in_place();
    settle(&mut dom);
    let focused = || {
        let asked = core.asked().into_iter();
        let focused = asked.filter(|(name, _)| *name == "session:setFocused");
        focused
            .map(|(_, sent)| sent["sessionIds"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(focused(), [json!(["s1"])]);
    assert_eq!(let_go.get(), 0);

    dom.in_scope(ScopeId::ROOT, || *IS_BROKEN.write() = true);
    let buttons = settle(&mut dom);
    assert!(dioxus_ssr::render(&dom).contains("Something went wrong"));
    assert_eq!(focused(), [json!(["s1"]), json!([])]);
    assert_eq!(let_go.get(), 1);

    dom.in_scope(ScopeId::ROOT, || *IS_BROKEN.write() = false);
    let [_reload, try_again, _restart] = buttons[..] else {
        panic!("three buttons, not {buttons:?}");
    };
    click(&dom, try_again);
    settle(&mut dom);
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("A terminal") && !html.contains("Something went wrong"),
        "{html}"
    );
    assert_eq!(focused(), [json!(["s1"]), json!([]), json!(["s1"])]);
}

/// Else nobody gets away from this screen when the code of the window is newer than what runs beside it.
#[test]
fn restart_on_the_error_screen_restarts_and_says_why_it_failed() {
    let core = FakeCore::default();
    let given = core.clone();
    let mut dom = VirtualDom::new_with_props(
        move |()| {
            let core = given.clone();
            use_core_provider(move || Core::new(core));
            use_outside_provider(|| Rc::new(Development::default()));
            rsx! {
                ErrorBoundary { Fails { text: "no such column" } }
            }
        },
        (),
    );
    dom.rebuild_in_place();
    let buttons = settle(&mut dom);
    let [_reload, _try_again, restart] = buttons[..] else {
        panic!("three buttons, not {buttons:?}");
    };
    let restarts = || {
        let asked = core.asked().into_iter();
        asked.filter(|(name, _)| *name == "app:restart").count()
    };
    assert_eq!(restarts(), 0);

    core.answer::<Restart>(|_| Err(Failure::new("Error", "Disk is full")));
    click(&dom, restart);
    settle(&mut dom);
    let html = dioxus_ssr::render(&dom);
    let failure = html.split("root-error-restart-failure").nth(1);
    assert!(failure.unwrap().contains("Disk is full"), "{html}");
    assert_eq!(restarts(), 1);

    core.answer::<Restart>(|_| Ok(()));
    click(&dom, restart);
    settle(&mut dom);
    let html = dioxus_ssr::render(&dom);
    assert!(!html.contains("root-error-restart-failure"), "{html}");
    assert_eq!(restarts(), 2);
}
