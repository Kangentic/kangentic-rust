//! What the Browser panes and the links of a task need of the rest of the page.

use std::cell::Cell;
use std::rc::Rc;

use kangentic_shared_domain::browser::browser_partition_for_owner;
use kangentic_shared_types::SessionStatus;
use kangentic_ui_app::browser_page::{BrowserElement, BrowserPage};
use kangentic_ui_app::terminal_page::SessionLine;
use kangentic_ui_app::{AppStores, TerminalPage};
use kangentic_ui_browser::app::{BrowserApp, BrowserParts};
use kangentic_ui_browser::capture_composite::PageCanvas;
use kangentic_ui_browser::pane_keyboard::PagePaneKeyboard;
use kangentic_ui_browser::webview_types::WebviewEvent;
use kangentic_ui_command_bar::command_terminal_page::CommandTerminalPage;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_hooks::dictation::use_dictation::DictationActions;
use kangentic_ui_hooks::use_link_opener;
use kangentic_ui_kit::link::Core;
use kangentic_ui_pop_out::read_descriptor::is_pop_out_window;
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::sessions::DetailOptions;
use kangentic_ui_stores_board::screen::ask;
use kangentic_ui_utils_board::browser::browser_navigation_registry::BrowserNavigationTargets;
use kangentic_ui_utils_text::links::task_link_browser::{TaskBrowserStores, TaskLinkBrowsers};
use kangentic_ui_window_manager::WindowsApp;
use kangentic_window_api::messages::browser::EnsureJar;
use wasm_bindgen_futures::spawn_local;

use crate::pane_messages::{ExpectPane, PaneTells};

#[cfg(feature = "element-panes")]
use crate::screen::element_panes::ElementPanes;
#[cfg(not(feature = "element-panes"))]
use crate::screen::page_panes::PagePanes;

#[cfg(feature = "element-panes")]
pub use crate::screen::element_panes::{ElementPane as AppPane, ElementPanes as AppPanes};
#[cfg(not(feature = "element-panes"))]
pub use crate::screen::page_panes::{PagePane as AppPane, PagePanes as AppPanes};

/// What a pane tells, as a Browser pane knows it. It hears nothing of the others.
pub fn webview_event(told: &PaneTells) -> Option<WebviewEvent> {
    Some(match told {
        PaneTells::DomReady => WebviewEvent::DomReady,
        PaneTells::DidNavigate => WebviewEvent::DidNavigate,
        PaneTells::DidNavigateInPage { .. } => WebviewEvent::DidNavigateInPage,
        PaneTells::DidStopLoading => WebviewEvent::DidStopLoading,
        PaneTells::RenderProcessGone { reason } => WebviewEvent::RenderProcessGone {
            reason: reason.clone(),
        },
        PaneTells::Close => WebviewEvent::Close,
        PaneTells::Destroyed => WebviewEvent::Destroyed,
        PaneTells::DidFailLoad { .. }
        | PaneTells::DidFrameNavigate { .. }
        | PaneTells::HistoryChanged
        | PaneTells::Focus
        | PaneTells::Blur
        | PaneTells::TabbedOut { .. } => return None,
    })
}

/// How this page opens the pages of others.
pub fn app_panes(windows: &WindowsApp) -> AppPanes {
    #[cfg(not(feature = "element-panes"))]
    return PagePanes {
        core: windows.core.clone(),
        pushes: Rc::clone(&windows.pushes),
    };
    #[cfg(feature = "element-panes")]
    {
        let _ = windows;
        ElementPanes
    }
}

/// How long a window has to be in front, in milliseconds. It has drawn itself by then, and one that a person only passes
/// on the way to another is behind again.
const IN_FRONT_AFTER_MS: f64 = 500.0;

/// Holds a page ready for this owner's pane while its window is in front. The core brings the project's sign-ins to
/// the pane's jar and makes the page, and closes it again some seconds after the answer of this is dropped.
pub fn expect_browser(windows: &WindowsApp, owner_key: &str, project_id: &str) -> Subscription {
    let asked = EnsureJar {
        task_id: owner_key.to_owned(),
        project_id: Some(project_id.to_owned()),
    };
    let partition = browser_partition_for_owner(Some(project_id), Some(owner_key));
    let tell = {
        let core = windows.core.clone();
        move |is_expected| {
            let partition = partition.clone();
            let expect = ExpectPane {
                partition,
                is_expected,
            };
            // A pane whose page is not ready gets it when it opens.
            drop(ask(&core, spawn_local, expect));
        }
    };
    let is_told = Rc::new(Cell::new(false));
    let expect = {
        let (core, tell, is_told) = (windows.core.clone(), tell.clone(), Rc::clone(&is_told));
        move || {
            is_told.set(true);
            tell(true);
            drop(ask(&core, spawn_local, asked));
        }
    };
    let timer = windows
        .timers
        .set_timeout(IN_FRONT_AFTER_MS, Box::new(expect));
    let timers = Rc::clone(&windows.timers);
    Subscription::new(move || {
        timers.clear_timeout(timer);
        if is_told.get() {
            tell(false);
        }
    })
}

/// The browser of a task, as a link finds it that knows only the task.
struct Panes(AppStores);

impl TaskBrowserStores for Panes {
    fn is_pop_out_window(&self) -> bool {
        is_pop_out_window(&*self.0.window.parts.pop_out)
    }

    fn is_browser_enabled(&self) -> bool {
        self.0
            .configs
            .get()
            .config
            .browser
            .as_ref()
            .and_then(|browser| browser.enabled)
            != Some(false)
    }

    fn has_open_project(&self) -> bool {
        self.0.project_id().is_some()
    }

    fn running_session_project_id(&self, task_id: &str) -> Option<String> {
        let sessions = self.0.replica.get();
        let session = sessions.session_by_task_id.get(task_id)?;
        (session.status == SessionStatus::Running).then(|| session.project_id.clone())
    }

    fn is_popped_out(&self, instance_key: &str) -> bool {
        self.0
            .pop_outs
            .get()
            .open_instance_keys
            .contains(instance_key)
    }

    fn set_detail_task_id(&self, task_id: &str) {
        self.0
            .replica
            .set_detail_task_id(Some(task_id), DetailOptions::default());
    }
}

/// How the links of a task open.
pub fn links_of_tasks(
    core: Core,
    stores: &AppStores,
    command: &CommandTerminalPage,
    is_mac: bool,
) -> use_link_opener::Links {
    let parts = &stores.window.parts;
    use_link_opener::Links {
        browsers: TaskLinkBrowsers::new(
            Rc::new(Panes(stores.clone())),
            Rc::new(command.clone()),
            Rc::clone(&parts.timers),
            Rc::clone(&parts.spawn),
            Rc::clone(&parts.failures),
        ),
        config: stores.configs.store().clone(),
        sessions: stores.replica.store().clone(),
        pop_outs: stores.pop_outs.store().clone(),
        projects: stores.projects.store().clone(),
        open_external: Rc::new(move |url| open_external(&core, url.to_owned())),
        is_mac,
    }
}

pub fn browser_app(
    stores: &AppStores,
    windows: &WindowsApp,
    terminals: &TerminalPage,
    targets: BrowserNavigationTargets,
    dictation: DictationActions<BrowserPage>,
    platform: &str,
) -> BrowserApp {
    let line: Rc<dyn SessionLine> = Rc::clone(&terminals.line);
    let ids = stores.window.clone();
    BrowserApp::new(BrowserParts {
        core: windows.core.clone(),
        pushes: Rc::clone(&windows.pushes),
        timers: Rc::clone(&windows.timers),
        window: stores.window.clone(),
        sessions: stores.sessions.clone(),
        drives: stores.agent_drive.clone(),
        toasts: stores.toasts.clone(),
        closing: Rc::clone(&windows.closing),
        targets,
        keyboard: Rc::new(PagePaneKeyboard {
            page: BrowserPage,
            dictation,
            to_element: BrowserElement,
        }),
        last_focused: Rc::clone(&terminals.last_focused),
        write_to_session: Box::new(move |session_id, data| line.write(session_id, data)),
        webviews: Rc::new(app_panes(windows)),
        canvas: Rc::new(PageCanvas),
        create_id: Box::new(move || ids.new_id()),
        is_windows: platform == "win32",
        is_pop_out: is_pop_out_window(&*stores.window.parts.pop_out),
    })
}
