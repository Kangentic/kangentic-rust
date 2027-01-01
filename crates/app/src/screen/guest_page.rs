//! The pages in the artifacts: the viewer of saved pages and canvases, and a live link.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_artifacts::guest::{Guest, GuestEvent, GuestPage};
use kangentic_ui_browser::app::use_browser_app;
use kangentic_ui_browser::guest_capture::capture_guest_frame;
use kangentic_ui_browser::page_cover::CoverState;
use kangentic_ui_browser::page_place::{PagePictureView, PlaceInput, PlacedPage, use_page_place};
use kangentic_ui_browser::webview_element::{Attributes, drawn};
use kangentic_ui_browser::webview_types::{Webview, WebviewSetup};
use kangentic_ui_common::page::{ElementRef, mounted};
use kangentic_ui_utils_text::page::Timers;
use serde_json::Value;

use super::app::App;
use super::between::browser::{AppPane, app_panes};
use crate::pane_messages::PaneTells;

/// What a pane tells, as a view of the artifacts knows it. It hears nothing of the others.
fn guest_event(told: &PaneTells) -> Option<GuestEvent> {
    Some(match *told {
        PaneTells::DomReady => GuestEvent::DomReady,
        PaneTells::DidNavigate => GuestEvent::Navigated,
        PaneTells::DidNavigateInPage { is_main_frame } => {
            GuestEvent::NavigatedInPage { is_main_frame }
        }
        PaneTells::DidFrameNavigate { is_main_frame } => {
            GuestEvent::FrameNavigated { is_main_frame }
        }
        PaneTells::DidStopLoading => GuestEvent::StoppedLoading,
        PaneTells::DidFailLoad {
            code,
            is_main_frame,
        } => GuestEvent::LoadFailed {
            code,
            is_main_frame,
        },
        PaneTells::HistoryChanged
        | PaneTells::RenderProcessGone { .. }
        | PaneTells::Close
        | PaneTells::Focus
        | PaneTells::Blur
        | PaneTells::TabbedOut { .. }
        | PaneTells::Destroyed => return None,
    })
}

/// The page as the views hold it.
struct AppGuest {
    pane: Rc<AppPane>,
    timers: Rc<dyn Timers>,
    element: ElementRef,
}

impl Guest for AppGuest {
    fn id(&self) -> Option<i64> {
        self.pane.id()
    }

    fn focus(&self) {
        self.pane.focus_page();
    }

    fn is_own_window(&self) -> bool {
        self.pane.is_own_window()
    }

    fn run(&self, script: String) -> LocalBoxFuture<'static, Result<Value, CaughtError>> {
        self.pane.run_script(&script)
    }

    fn capture(&self) -> LocalBoxFuture<'static, Result<Option<String>, CaughtError>> {
        let (pane, timers) = (Rc::clone(&self.pane), Rc::clone(&self.timers));
        Box::pin(async move {
            let image = capture_guest_frame(&*pane, &timers).await?;
            Ok(image.map(|image| image.data_url))
        })
    }

    fn corner(&self) -> (f64, f64) {
        self.element.get().map_or((0.0, 0.0), |element| {
            let corner = element.get_bounding_client_rect();
            (corner.left(), corner.top())
        })
    }

    fn can_go_back(&self) -> bool {
        self.pane.can_go_back()
    }

    fn can_go_forward(&self) -> bool {
        self.pane.can_go_forward()
    }

    fn go_back(&self) {
        self.pane.go_back();
    }

    fn go_forward(&self) {
        self.pane.go_forward();
    }
}

#[component]
pub fn GuestPageView(page: GuestPage) -> Element {
    let app = use_context::<App>();
    let browser = use_browser_app();
    // As the element of the original, it opens once: a new address goes to a page that is drawn anew.
    let pane = use_hook(|| {
        let setup = WebviewSetup {
            src: page.src.clone(),
            partition: page.partition.clone(),
            allows_popups: page.popups,
            plugins: page.plugins,
            owner: None,
            loads_src: false,
        };
        // Only a live link has popups, and only its view asks what the frames do.
        app_panes(&app.windows).open_page(setup, page.popups)
    });
    let closes = Rc::clone(&pane);
    use_drop(move || closes.close());
    let element = use_hook(ElementRef::default);

    // Until there is a document the page would be a white box in a dark theme.
    let has_document = use_signal(|| false);
    let onevent = page.onevent;
    let hears = Rc::clone(&pane);
    use_hook(move || {
        let hearing = hears.hear_all(Rc::new(move |told| {
            if matches!(told, PaneTells::DomReady) {
                let mut has_document = has_document;
                has_document.set(true);
            }
            if let Some(event) = guest_event(told) {
                onevent.call(event);
            }
        }));
        Rc::new(hearing)
    });

    let picture = use_page_place(
        || PlacedPage {
            app: browser.clone(),
            webview: pane.clone(),
            container: element.clone(),
            bar: ElementRef::default(),
            drive_label: ElementRef::default(),
        },
        PlaceInput {
            cover: CoverState {
                is_there: has_document(),
                has_edge: page.shows_edge,
                ..CoverState::default()
            },
            is_driving: false,
            is_stopped: false,
            drive_reason: None,
        },
    );

    let onguest = page.onguest;
    let timers = Rc::clone(&browser.timers);
    let onattach = move |event: MountedEvent| {
        element.keep(&event);
        if let Some(element) = mounted(&event) {
            pane.attach(&element);
        }
        onguest.call(Rc::new(AppGuest {
            pane: Rc::clone(&pane),
            timers: Rc::clone(&timers),
            element: element.clone(),
        }));
    };
    let guest = drawn(Attributes {
        src: page.src,
        partition: page.partition,
        plugins: page.plugins,
        popups: page.popups,
        style: "position:absolute;inset:0;width:100%;height:100%".to_owned(),
        test_id: page.test_id,
        onattach: EventHandler::new(onattach),
    });
    rsx! {
        {guest}
        PagePictureView { picture }
    }
}
