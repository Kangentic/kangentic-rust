//! What is around the board on the stage: `../original/layout.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use js_sys::Date;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigAutomation};
use kangentic_ui_board::browser_page::BrowserFrames;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_conversation::announcements::announcements_page::AnnouncementsPage;
use kangentic_ui_conversation::layout::app_layout::AppLayout;
use kangentic_ui_conversation::layout::app_rail::AppRail;
use kangentic_ui_conversation::layout::dev_restart_controller::DevRestartController;
use kangentic_ui_conversation::layout::status_bar::StatusBar;
use kangentic_ui_conversation::layout::surface_boundary::{SurfaceBoundary, SurfaceName};
use kangentic_ui_conversation::layout::title_bar::TitleBar;
use kangentic_ui_conversation::layout::toast_container::ToastContainer;
use kangentic_ui_conversation::layout::welcome_screen::WelcomeScreen;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_board::page::Clock;
use serde_json::{Map, Value, json};

use crate::stage::{Answers, Says, after, given};
use shared::dialogs::FakeApp;
use shared::{Build, FakeLayout, Page};

#[expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "the app of the tests, where data that does not read stops the page"
)]
#[path = "../../tests/shared/mod.rs"]
mod shared;

type Props = Map<String, Value>;

struct PageClock;

impl Clock for PageClock {
    #[expect(clippy::cast_possible_truncation, reason = "a time in milliseconds")]
    fn now(&self) -> i64 {
        Date::now() as i64
    }
}

/// The app of one walk.
#[derive(Clone)]
pub struct Layout(FakeLayout);

impl PartialEq for Layout {
    fn eq(&self, other: &Self) -> bool {
        self.0.app == other.0.app
    }
}

impl Layout {
    /// Call it where the screens run.
    pub fn new(props: &Props, state: &Value) -> Self {
        let screens = Screens::here();
        let page = Page {
            timers: Rc::new(PageTimers::default()),
            frames: Rc::new(BrowserFrames::here()),
            clock: Rc::new(PageClock),
            input: Rc::new(BrowserInput),
        };
        // The page of the original is a development build too.
        let build = Build {
            is_mac: false,
            is_dev: true,
            preview_task_title: given(props, "previewTaskTitle"),
        };
        let dialogs = FakeApp::new(Box::new(move |work| screens.spawn(work)));
        let layout = FakeLayout::new(dialogs, &page, build);
        layout.elsewhere.now.set(Date::now());
        layout.elsewhere.answer(|answers| {
            answers.mascot_frames = given(props, "mascotFrames");
        });
        layout.fill(state);
        Self(layout)
    }

    pub fn fill(&self, state: &Value) {
        self.0.fill(state);
    }

    pub fn answer(&self, answers: &Answers) {
        let window = &self.0.dialogs.window;
        for (name, given) in answers {
            window.waits.borrow_mut().remove(name);
            if let Some(milliseconds) = given.after {
                let wait: shared::dialogs::Wait = Rc::new(move || Box::pin(after(milliseconds)));
                window.waits.borrow_mut().insert(name.clone(), wait);
            }
            match &given.says {
                Says::Ok { ok } => window.answer(name, ok.clone()),
                Says::Error { error } => window.fail(name, error),
            }
        }
    }

    /// What was asked since the last call, without what only the fake app tells of.
    pub fn asked(&self) -> Vec<Value> {
        let mut asked = self.0.dialogs.asked();
        asked.retain(|line| line[0] != "setRequester" && line[0] != "dropRequester");
        asked
    }

    /// Is heard among what was asked.
    fn tell(&self, what: &str) {
        let asked = &self.0.dialogs.window.asked;
        asked.borrow_mut().push(("told", json!([what])));
    }

    pub fn shown_toasts(&self) -> Vec<Value> {
        self.0.dialogs.shown_toasts()
    }

    /// The settings and the pages that are open: `pagesOpen` of the original's stage.
    pub fn pages_open(&self) -> Vec<&'static str> {
        let app = &self.0.app;
        let pages = [
            ("settings", app.configs.get().settings_open),
            ("usage", app.usage.get().stats_open),
            ("monitor", app.monitor.get().monitor_open),
            ("graph", app.knowledge_graph.get().graph_open),
            ("workflows", app.workflows_page.get().page_open),
            ("news", app.announcements.get().page_open),
            ("updates", app.updater.get().page_open),
        ];
        let open = pages.into_iter().filter(|(_, is_open)| *is_open);
        open.map(|(name, _)| name).collect()
    }

    pub fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.0.app.configs.get().agent_list.to_vec()
    }

    pub fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.0.app.configs.get().global_config.automation.clone()
    }
}

#[component]
fn Overlay() -> Element {
    let gate = use_outside().overlay_gate();
    let entry = use_hook(|| Rc::new(gate.create_overlay_entry()));
    use_effect_on((), {
        let entry = Rc::clone(&entry);
        move |()| entry.open()
    });
    use_drop(move || entry.close());
    VNode::empty()
}

#[component]
fn Part(breaks: bool) -> Element {
    if breaks {
        return Err(std::io::Error::other("It broke"))?;
    }
    rsx! {
        span { "data-testid": "part", "Here" }
    }
}

const fn surface_of(name: &str) -> SurfaceName {
    match name.as_bytes() {
        b"sidebar" => SurfaceName::Sidebar,
        b"title-bar" => SurfaceName::TitleBar,
        b"board" => SurfaceName::Board,
        b"settings" => SurfaceName::Settings,
        _ => SurfaceName::Search,
    }
}

#[component]
pub fn ShownLayout(layout: Layout, draw: String, walked: Props) -> Element {
    layout.0.provide();
    let is = |name: &str| given::<bool>(&walked, name);
    let is_or =
        |name: &str, otherwise: bool| given::<Option<bool>>(&walked, name).unwrap_or(otherwise);
    let tells = |name: &'static str| {
        let layout = layout.clone();
        move |()| layout.tell(name)
    };
    match draw.as_str() {
        "rail" => rsx! {
            AppRail {
                projects_open: is("projectsOpen"),
                projects_available: is_or("projectsAvailable", true),
                search_open: is("searchOpen"),
                command_terminal_open: is("commandTerminalOpen"),
                ontoggleprojects: tells("projects"),
                onopensearch: tells("search"),
                ontogglecommandterminal: tells("terminal"),
            }
        },
        "title" => rsx! {
            TitleBar { show_project_context: is_or("showProjectContext", true) }
        },
        "status" => rsx! {
            StatusBar {}
        },
        "toasts" => {
            let under = tells("under");
            rsx! {
                button { "data-testid": "under", onclick: move |_| under(()), "Under" }
                if is("overlay") {
                    Overlay {}
                }
                if !is("gone") {
                    ToastContainer { bottom_offset_px: given::<Option<u32>>(&walked, "bottomOffsetPx").unwrap_or(40) }
                }
            }
        }
        "news" => rsx! {
            AnnouncementsPage {}
        },
        "welcome" => rsx! {
            WelcomeScreen {}
        },
        // No walk draws this. It is compared with the whole window of the web demo.
        "window" => rsx! {
            AppLayout {}
        },
        "restart" => rsx! {
            if !is("gone") {
                DevRestartController {}
            }
        },
        "surface" => rsx! {
            SurfaceBoundary {
                surface: surface_of(&given::<String>(&walked, "surface")),
                ondismiss: tells("dismissed"),
                Part { breaks: is("breaks") }
            }
        },
        other => rsx! {
            {json!({ "there is no": other }).to_string()}
        },
    }
}
