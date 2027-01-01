//! What stands in for the parts that other crates port: the terminal with what is around it, and a task's window.
//! `../original/stand-ins.tsx` draws the same.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_types::{Session, SessionStatus};
use kangentic_ui_common::page::{self, ElementRef};
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::screen::{SESSIONS, Screens, use_effect_on, use_shown};
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::registration::Registration;
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDirection, FindResults, TerminalBufferReach, TerminalFind,
};
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use kangentic_ui_window_manager::{TaskDetailRenderInput, use_windows_app};
use kangentic_ui_workflows::open::{
    TerminalFileDrop, TerminalHandle, TerminalOptions, TerminalRefit, WorkflowsOthers,
};
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::app::main_process::MainProcess;

pub struct Others {
    pub main: Rc<MainProcess>,
    pub finds: TerminalFindRegistry,
}

/// Its first live or paused session, else the last that ended.
fn agent_session(sessions: &[Shared<Session>], workflow_id: &str) -> Option<Shared<Session>> {
    let mut own = sessions.iter().filter(|session| {
        session
            .workflow_id
            .iter()
            .flatten()
            .any(|id| id == workflow_id)
    });
    let live = own
        .clone()
        .find(|session| session.status != SessionStatus::Exited);
    live.or_else(|| own.next_back()).cloned()
}

/// Nothing searches in a stand-in.
struct NoFind;

impl TerminalFind for NoFind {
    fn find(&self, _: &str, _: FindDirection) {}

    fn clear(&self) {}

    fn focus_terminal(&self) {}

    fn read_reach(&self) -> TerminalBufferReach {
        TerminalBufferReach::default()
    }

    fn open_history(&self) -> LocalBoxFuture<'static, bool> {
        std::future::ready(false).boxed_local()
    }

    fn close_history(&self) {}

    fn on_results(&self, _: Box<dyn Fn(FindResults)>) -> Registration {
        Registration::default()
    }

    fn on_buffer_change(&self, _: Box<dyn Fn()>) -> Registration {
        Registration::default()
    }
}

fn screen_of(pane: &ElementRef) -> Option<HtmlElement> {
    let screen = pane.get()?.first_element_child()?;
    screen.dyn_into().ok()
}

/// Puts a box with what the terminal was built with in its pane.
fn build(pane: &ElementRef, given: &str) -> Option<()> {
    let screen = page::document()?.create_element("div").ok()?;
    screen.set_attribute("tabindex", "0").ok()?;
    screen
        .set_attribute("data-testid", "stand-in-terminal")
        .ok()?;
    screen.set_text_content(Some(given));
    let pane = pane.get()?;
    pane.set_text_content(None);
    pane.append_child(&screen).ok()?;
    Some(())
}

type Init = Rc<dyn Fn()>;

impl WorkflowsOthers for Others {
    fn agent_session(
        &self,
        sessions: &[Shared<Session>],
        workflow_id: &str,
    ) -> Option<Shared<Session>> {
        agent_session(sessions, workflow_id)
    }

    fn use_workflow_agent_working(&self, workflow_id: Option<&str>) -> bool {
        use_shown(
            &SESSIONS,
            workflow_id.map(str::to_owned),
            |state, workflow_id| {
                let session = workflow_id
                    .as_ref()
                    .and_then(|workflow_id| agent_session(&state.sessions, workflow_id));
                session.is_some_and(|session| {
                    let activity = state.session_activity.get(&session.id).copied();
                    session.status == SessionStatus::Running && is_active(activity)
                })
            },
        )
    }

    fn use_terminal(&self, options: TerminalOptions) -> TerminalHandle {
        let main = self.main.clone();
        let given = json!([
            options.session_id,
            options.font_family,
            options.font_size,
            options.line_height,
            options.cursor_style,
            options.colors,
            options.shell_name,
            options.paste_image.map(|agent| agent.name),
        ])
        .to_string();
        let kept = use_hook(|| Rc::new(RefCell::new(None::<(String, Init)>)));
        let mut kept = kept.borrow_mut();
        let init = match &*kept {
            Some((built_with, init)) if *built_with == given => init.clone(),
            _ => {
                let (main, pane, text) = (main.clone(), options.pane.clone(), given.clone());
                let init: Init = Rc::new(move || {
                    main.tell("told", json!(["terminal", "init"]));
                    let _ = build(&pane, &text);
                });
                *kept = Some((given, init.clone()));
                init
            }
        };
        let tells = |what: &'static str| -> Rc<dyn Fn()> {
            let main = main.clone();
            Rc::new(move || main.tell("told", json!(["terminal", what])))
        };
        let (told, pane, pasted) = (tells("focus"), options.pane, main.clone());
        TerminalHandle {
            init,
            fit: tells("fit"),
            flush_resize: tells("flush"),
            focus: Rc::new(move || {
                told();
                if let Some(screen) = screen_of(&pane) {
                    page::focus(&screen);
                }
            }),
            paste: Rc::new(move |text| {
                pasted.tell("told", json!(["terminal", "paste", text]));
                true
            }),
            find: Rc::new(NoFind),
        }
    }

    fn use_terminal_refit(&self, refit: TerminalRefit) {
        let main = self.main.clone();
        use_effect_on(refit.immediate_panel_resize, move |immediate| {
            main.tell(
                "told",
                json!(["refit", refit.pane.get().is_some(), immediate]),
            );
        });
    }

    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        pane: Option<&HtmlElement>,
    ) -> bool {
        let site = match site {
            ArrivalFocusSite::DeferredInit => "deferred-init",
            _ => "another",
        };
        self.main.tell(
            "told",
            json!(["may-focus", session_id, site, pane.is_some()]),
        );
        true
    }

    fn file_drop_overlay(&self, file_drop: TerminalFileDrop) -> Element {
        let agent = file_drop.paste_image.map(|agent| agent.name);
        let given = json!([file_drop.session_id, file_drop.shell_name, agent]);
        let (paste, focus) = (file_drop.paste, file_drop.focus);
        rsx! {
            div {
                "data-testid": "stand-in-drop",
                "data-given": "{given}",
                style: "position: absolute; bottom: 0px; right: 0px;",
                onclick: move |_| {
                    paste("dropped");
                    focus();
                },
                "Drop"
            }
        }
    }

    fn terminal_find_bar(
        &self,
        _: Rc<dyn TerminalFind>,
        session_id: &str,
        _: &ElementRef,
    ) -> Element {
        rsx! {
            FindBar { finds: Finds(self.finds.clone()), session_id }
        }
    }

    fn monitor_detail_content(&self, input: TaskDetailRenderInput) -> Element {
        let given: Value = json!([
            input.anchor,
            input.title,
            input.is_focused,
            input.is_maximized,
            input.initial_edit,
        ]);
        rsx! {
            Closer { window_id: input.window_id.clone(), request_close: input.request_close }
            div { "data-testid": "stand-in-detail", "data-given": "{given}",
                div {
                    "data-testid": "stand-in-title-bar",
                    onpointerdown: move |event| input.title_bar_pointer_down.call(event),
                    "Title"
                }
                button {
                    r#type: "button",
                    "data-testid": "stand-in-close",
                    onclick: move |_| input.request_close.call(()),
                    "Close"
                }
            }
        }
    }
}

/// Lets a press beside the window close it, as the real content of a task's window does.
#[component]
fn Closer(window_id: String, request_close: Callback) -> Element {
    let closers = use_windows_app().layers.closers.clone();
    let screens = Screens::here();
    use_effect_with(window_id, move |window_id| {
        let screens = screens.clone();
        closers.register(window_id, move || {
            let _screens = screens.enter();
            request_close.call(());
        });
        let (closers, window_id) = (closers.clone(), window_id.clone());
        Some(Subscription::new(move || closers.unregister(&window_id)))
    });
    VNode::empty()
}

/// There is one registry in the page.
#[derive(Clone)]
struct Finds(TerminalFindRegistry);

impl PartialEq for Finds {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn FindBar(finds: Finds, session_id: String) -> Element {
    let is_open = use_signal(|| false);
    let registry = finds.0.clone();
    use_effect_with(session_id.clone(), move |session_id| {
        let place = registry.register(session_id, move || {
            let mut is_open = is_open;
            let open = *is_open.peek();
            is_open.set(!open);
        });
        Some(Subscription::new(move || drop(place)))
    });
    use_effect_on((session_id, is_open()), move |(session_id, is_open)| {
        finds.0.set_open(session_id, *is_open);
    });
    rsx! {
        if is_open() {
            div {
                "data-testid": "stand-in-find",
                style: "position: absolute; top: 0px; right: 0px;",
                "Find"
            }
        }
    }
}
