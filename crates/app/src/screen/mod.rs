//! The first app's own small screens: one board and one window over it. None of them is the port of a screen, and
//! `join-board` puts those in their place.

#[cfg(target_family = "wasm")]
mod board;
#[cfg(target_family = "wasm")]
mod drag;
#[cfg(target_family = "wasm")]
mod help;
mod store;
#[cfg(target_family = "wasm")]
mod task_window;
#[cfg(target_family = "wasm")]
mod terminal;

#[cfg(target_family = "wasm")]
pub use self::page::*;

#[cfg(target_family = "wasm")]
mod page {
    use std::rc::Rc;

    use dioxus::core::Runtime;
    use dioxus::prelude::*;
    use kangentic_core_link::Failure;
    use kangentic_i18n::{Message, t};
    use kangentic_ui_kit::use_core;

    use super::board::Board;
    use super::help::watch_focus;
    use super::store::Store;
    use super::task_window::TaskWindow;
    use crate::messages::{self, AskBuild};

    // A followed state is a `GlobalSignal`, because a component's own state is lost when its code is patched.
    pub static BOARD: GlobalSignal<Store> = Signal::global(Store::default);
    pub static OPEN: GlobalSignal<Option<Opened>> = Signal::global(|| None);
    static FAILED: GlobalSignal<Option<(Message, String)>> = Signal::global(|| None);

    #[derive(Debug, Clone, PartialEq)]
    pub enum Opened {
        New { column: String },
        Task(String),
    }

    /// Says what did not happen until somebody closes it.
    pub fn tell_failure(title: Message, failure: &Failure) {
        *FAILED.write() = Some((title, failure.message.clone()));
    }

    #[component]
    pub fn FirstScreen() -> Element {
        let core = use_core();
        use_hook(watch_focus);
        let _following = use_hook(|| {
            // An update comes from outside the screens, so it has to bring their runtime.
            let runtime = Runtime::current();
            let hear = move |update| runtime.in_scope(ScopeId::ROOT, || BOARD.write().hear(update));
            Rc::new(core.follow::<messages::Board>(hear))
        });
        // A state that is followed says nothing when there is no core. An answer does.
        let is_there = use_resource(move || {
            let core = core.clone();
            async move { core.request(&AskBuild {}).await }
        });
        let no_core = match &*is_there.read() {
            Some(Err(failure)) => Some(failure.message.clone()),
            _ => None,
        };
        let project = use_memo(|| BOARD.read().project().map(|project| project.name.clone()));
        let trouble = use_memo(|| BOARD.read().trouble().map(str::to_owned));
        let is_loaded = use_memo(|| BOARD.read().is_loaded());
        rsx! {
            main { class: "fixed inset-0 bg-surface text-fg flex flex-col",
                header { class: "px-4 pt-3 flex-shrink-0 text-sm font-semibold text-fg select-none",
                    {project().unwrap_or_default()}
                }
                if let Some(why) = trouble().or(no_core.filter(|_| !is_loaded())) {
                    p { class: "p-4 text-sm text-danger", "data-testid": "trouble", {why} }
                }
                if project().is_some() {
                    Board {}
                }
                TaskWindow {}
                Failed {}
            }
        }
    }

    #[component]
    fn Failed() -> Element {
        let Some((title, why)) = FAILED() else {
            return rsx! {};
        };
        rsx! {
            div {
                class: "fixed bottom-4 right-4 z-[60] w-[380px] p-3 rounded-lg border border-edge bg-surface-raised shadow-xl",
                role: "alert",
                "data-testid": "failure",
                p { class: "text-sm font-medium text-fg", {title.show()} }
                p { class: "mt-0.5 text-xs text-fg-muted break-words", {why} }
                button {
                    r#type: "button",
                    class: "mt-2 text-xs text-fg-muted hover:text-fg-secondary",
                    onclick: |_| *FAILED.write() = None,
                    {t!("Close")}
                }
            }
        }
    }
}
