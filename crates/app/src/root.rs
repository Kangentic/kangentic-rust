//! The root of the screens. `ui-app` puts the app here. Until then it shows that the window answers.

use dioxus::prelude::*;
use kangentic_core_link::Update;
use kangentic_ui_kit::link::{Core, FakeCore, WindowLink, use_core_provider};
use kangentic_ui_kit::{Styles, use_core};

use crate::messages::{About, AskAbout, InFront};

/// A followed state is a `GlobalSignal`, because a component's own state is lost when its code is patched.
static IN_FRONT: GlobalSignal<Option<bool>> = Signal::global(|| None);

#[component]
pub fn Root() -> Element {
    // In a plain browser nothing answers, and each request says so.
    use_core_provider(|| match WindowLink::new() {
        Some(window) => Core::new(window),
        None => Core::new(FakeCore::default()),
    });
    rsx! {
        Styles {}
        FirstScreen {}
    }
}

#[component]
fn FirstScreen() -> Element {
    let core = use_core();
    let _following = use_hook(|| {
        std::rc::Rc::new(core.follow::<InFront>(|update| {
            *IN_FRONT.write() = Some(match update {
                Update::Whole { state, .. } => state,
                Update::Change { change, .. } => change,
            });
        }))
    });
    let about = use_resource(move || {
        let core = core.clone();
        async move { core.request(&AskAbout {}).await }
    });
    let place = match IN_FRONT() {
        Some(true) => "This window is in front.",
        Some(false) => "Another window is in front.",
        None => "No window.",
    };
    rsx! {
        main { class: "p-6 space-y-1 text-sm text-fg-muted",
            match &*about.read() {
                Some(Ok(About { name, version, data_folder })) => rsx! {
                    h1 { class: "text-base font-medium text-fg", "{name} {version}" }
                    p { "Its data is in {data_folder}" }
                },
                Some(Err(failure)) => rsx! {
                    p { class: "text-danger", "{failure}" }
                },
                None => rsx! {},
            }
            p { {place} }
        }
    }
}
