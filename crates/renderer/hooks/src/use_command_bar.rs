//! Opening and closing the Command Terminal panel.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::use_context;
use kangentic_i18n::t;
use kangentic_shared_domain::command_terminal::MAX_COMMAND_TERMINALS;
use kangentic_shared_types::{PopOutDescriptor, PopOutProjectParams, Project};
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::updater::UpdaterState;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::{Shared, Store};
use kangentic_ui_stores_board::sessions::{
    CommandTerminalPromptLaunch, select_live_command_terminal_slots,
};
use kangentic_ui_utils_text::page::{TimerId, Timers};

use crate::reactive::use_store;
use crate::use_cross_project_page::AppPages;
use crate::use_keybinding::{KeybindingOptions, use_keybinding};
use crate::window::{Answer, HooksWindow};

/// A wait longer than this shows on the buttons that open the panel.
const OPEN_WAIT_INDICATOR_DELAY_MS: f64 = 150.0;

/// Opens the panel on a terminal, which a prompt that started in the background asks for by its session.
pub type OpenPanel = Box<dyn FnOnce(&str)>;

/// What the panel needs of the window around it. Each function is one call.
pub trait CommandBarWindow: HooksWindow {
    /// `sessions.waitForCommandTerminalRestore`: answers once the terminals of the last run are back.
    fn wait_for_command_terminal_restore(&self, project_id: &str) -> Answer<bool>;
    /// `popOut.focus`, whose answer nobody reads.
    fn focus_pop_out(&self, window: &PopOutDescriptor);
    /// `Configs::leave_settings`
    fn leave_settings(&self) -> bool;
    /// `Configs::save_command_terminal_open_project`
    fn save_command_terminal_open_project(&self, project_id: Option<&str>);
    /// `reconcileCommandTerminalWindows({ skipWhenEmpty: true })`: gives the panel the windows of this
    /// project's terminals, when it has any window at all.
    fn reconcile_command_terminal_windows(&self);
    /// `clearPanelEnterSkip`: the panel fades in the next time.
    fn clear_panel_enter_skip(&self);
    /// `Sessions::take_command_terminal_prompt_launch` for any project.
    fn take_prompt_launch(&self) -> Option<Shared<CommandTerminalPromptLaunch>>;
    /// Runs `ui-utils-board`'s `start_board_prompt_in_background`, and nobody waits for it.
    fn start_board_prompt_in_background(
        &self,
        project_id: &str,
        prompt_id: &str,
        open_panel: Option<OpenPanel>,
    );
    /// `ui-utils-board`'s `toast_no_terminal_for_board_prompt`
    fn toast_no_terminal_for_board_prompt(&self);
}

/// The stores the panel works on. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct CommandBarPage {
    pub window: Rc<dyn CommandBarWindow>,
    pub timers: Rc<dyn Timers>,
    pub sessions: Store<SessionState>,
    pub projects: Store<ProjectsState>,
    pub pages: AppPages,
}

/// What the component was last drawn with. [`CommandBar::after_draw`] acts on what is new in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandBarDrawn {
    is_open: bool,
    project_id: Option<String>,
    is_open_pending: bool,
    hide_nonce: u64,
}

impl CommandBarDrawn {
    #[must_use]
    pub fn read(sessions: &SessionState, projects: &ProjectsState) -> Self {
        Self {
            is_open: sessions.command_bar_visible,
            project_id: projects
                .current_project
                .as_ref()
                .map(|project| project.id.clone()),
            is_open_pending: sessions.pending_open_command_terminal,
            hide_nonce: sessions.command_bar_hide_nonce,
        }
    }
}

/// An open that waits for the terminals of the last run. Two are the same when they are the same one.
struct OpenWait {
    project_id: String,
}

struct Inner {
    page: CommandBarPage,
    waiting: RefCell<Option<Rc<OpenWait>>>,
    seen: RefCell<CommandBarDrawn>,
    seen_hide_nonce: Cell<u64>,
}

/// The panel of a window. A clone is the same one.
#[derive(Clone)]
pub struct CommandBar(Rc<Inner>);

fn window_of(project: &Project) -> PopOutDescriptor {
    PopOutDescriptor::CommandTerminal(PopOutProjectParams {
        project_id: project.id.clone(),
        project_name: project.name.clone(),
        focus_session_id: None,
    })
}

impl CommandBar {
    #[must_use]
    pub fn new(page: CommandBarPage) -> Self {
        let seen = CommandBarDrawn::read(&page.sessions.get(), &page.projects.get());
        Self(Rc::new(Inner {
            waiting: RefCell::default(),
            seen_hide_nonce: Cell::new(seen.hide_nonce),
            seen: RefCell::new(seen),
            page,
        }))
    }

    fn page(&self) -> &CommandBarPage {
        &self.0.page
    }

    fn change(&self, change: impl FnOnce(&mut SessionState)) {
        self.page().sessions.set(change);
    }

    fn current_project(&self) -> Option<Shared<Project>> {
        self.page().projects.get().current_project.clone()
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.page().sessions.get().command_bar_visible
    }

    fn is_waiting_for(&self, request: &Rc<OpenWait>) -> bool {
        let waiting = self.0.waiting.borrow();
        waiting
            .as_ref()
            .is_some_and(|waiting| Rc::ptr_eq(waiting, request))
    }

    fn end_open_wait(&self) {
        self.0.waiting.replace(None);
        self.change(|state| state.command_bar_opening = false);
    }

    /// Starts in the background every prompt that waited for a panel which does not come.
    fn reclaim_prompt_launches(&self) {
        let window = &self.page().window;
        while let Some(launch) = window.take_prompt_launch() {
            window.start_board_prompt_in_background(&launch.project_id, &launch.prompt_id, None);
        }
    }

    fn drop_waiting_open(&self) {
        self.end_open_wait();
        self.page().window.clear_panel_enter_skip();
        self.reclaim_prompt_launches();
    }

    fn clear_reveal(&self, session_id: &str) {
        self.change(|state| state.clear_command_terminal_reveal(session_id));
    }

    /// Does what follows from a drawing: the effects of the original, in their order.
    pub fn after_draw(&self, drawn: &CommandBarDrawn) {
        let seen = self.0.seen.replace(drawn.clone());
        if drawn.project_id != seen.project_id {
            self.drop_waiting_open();
            let reveal = self.page().sessions.get().command_terminal_reveal.clone();
            if let Some(reveal) = reveal
                && Some(&reveal.project_id) != drawn.project_id.as_ref()
            {
                self.clear_reveal(&reveal.session_id);
            }
            self.change(|state| state.command_bar_visible = false);
        }
        if drawn.is_open != seen.is_open {
            let project = self.current_project().filter(|_| drawn.is_open);
            let project_id = project.as_ref().map(|project| project.id.as_str());
            self.page()
                .window
                .save_command_terminal_open_project(project_id);
            let is_waiting = self.0.waiting.borrow().is_some();
            if !drawn.is_open && !is_waiting {
                self.reclaim_prompt_launches();
            }
        }
        if drawn.is_open_pending && drawn.project_id.is_some() {
            self.change(|state| state.pending_open_command_terminal = false);
            self.open(None);
        }
        if self.0.seen_hide_nonce.replace(drawn.hide_nonce) != drawn.hide_nonce {
            self.close();
        }
    }

    /// Shows the panel, once the terminals of the last run are back. `prompt_session_id` names the terminal of
    /// a prompt that started in the background.
    pub fn open(&self, prompt_session_id: Option<&str>) {
        let page = self.page();
        let Some(project) = self.current_project() else {
            page.window.add_toast(NewToast::timed(
                ToastVariant::Warning,
                t!("No project open"),
                t!("Open a project first."),
            ));
            return;
        };
        let detached = window_of(&project);
        if page.pages.pop_outs.get().is_open(&detached) {
            if let Some(session_id) = prompt_session_id {
                self.clear_reveal(session_id);
            }
            page.window.clear_panel_enter_skip();
            page.window.focus_pop_out(&detached);
            return;
        }
        let waits_for = self
            .0
            .waiting
            .borrow()
            .as_ref()
            .map(|waiting| waiting.project_id.clone());
        if waits_for.as_ref() == Some(&project.id) {
            return;
        }
        let request = Rc::new(OpenWait {
            project_id: project.id.clone(),
        });
        self.0.waiting.replace(Some(Rc::clone(&request)));
        let (this, waits) = (self.clone(), Rc::clone(&request));
        let show_waiting = Box::new(move || {
            if this.is_waiting_for(&waits) {
                this.change(|state| state.command_bar_opening = true);
            }
        });
        let timer = page
            .timers
            .set_timeout(OPEN_WAIT_INDICATOR_DELAY_MS, show_waiting);
        let restored = page.window.wait_for_command_terminal_restore(&project.id);
        let (this, prompt_session_id) = (self.clone(), prompt_session_id.map(str::to_owned));
        page.window.spawn(Box::pin(async move {
            // A wait that failed says nothing of the terminals, so the panel opens all the same.
            let _ = restored.await;
            this.show_panel(&request, timer, &detached, prompt_session_id.as_deref());
        }));
    }

    fn show_panel(
        &self,
        request: &Rc<OpenWait>,
        timer: TimerId,
        detached: &PopOutDescriptor,
        prompt_session_id: Option<&str>,
    ) {
        let page = self.page();
        page.timers.clear_timeout(timer);
        if !self.is_waiting_for(request) {
            return;
        }
        let is_for_prompt = prompt_session_id.is_some() || {
            let sessions = page.sessions.get();
            let mut launches = sessions.command_terminal_prompt_launches.iter();
            launches.any(|launch| launch.project_id == request.project_id)
        };
        let is_project_open = self
            .current_project()
            .is_some_and(|project| project.id == request.project_id);
        if !is_project_open
            || page.pages.pop_outs.get().is_open(detached)
            || (is_for_prompt && page.pages.is_cross_project_page_showing())
        {
            if let Some(session_id) = prompt_session_id {
                self.clear_reveal(session_id);
            }
            self.drop_waiting_open();
            return;
        }
        self.end_open_wait();
        page.pages.close_cross_project_pages();
        page.pages.updater.set(UpdaterState::close_page);
        page.window.leave_settings();
        if !self.is_open() {
            page.window.reconcile_command_terminal_windows();
        }
        self.change(|state| state.command_bar_visible = true);
    }

    pub fn close(&self) {
        self.drop_waiting_open();
        let reveal = self.page().sessions.get().command_terminal_reveal.clone();
        if let Some(reveal) = reveal {
            self.clear_reveal(&reveal.session_id);
        }
        self.change(|state| state.command_bar_visible = false);
    }

    /// The shortcut. It does nothing on a page that spans projects, and a panel that was open under the
    /// settings stays open when they go.
    pub fn toggle(&self) {
        let page = self.page();
        if page.pages.is_cross_project_page_showing() {
            return;
        }
        let was_open = self.is_open();
        if page.window.leave_settings() && was_open {
            return;
        }
        if was_open {
            self.close();
        } else {
            self.open(None);
        }
    }

    /// Runs a saved prompt in a new terminal, and shows it.
    pub fn launch_board_prompt(&self, project_id: &str, prompt_id: &str) {
        let page = self.page();
        let Some(project) = self
            .current_project()
            .filter(|project| project.id == project_id)
        else {
            return;
        };
        let sessions = page.sessions.get();
        let launches = sessions.command_terminal_prompt_launches.iter();
        let waiting = launches
            .filter(|launch| launch.project_id == project_id)
            .count();
        let live = select_live_command_terminal_slots(&sessions.sessions, Some(project_id)).len();
        if live + waiting >= usize::from(MAX_COMMAND_TERMINALS) {
            page.window.toast_no_terminal_for_board_prompt();
            return;
        }
        let detached = window_of(&project);
        if page.pages.pop_outs.get().is_open(&detached) {
            page.window.focus_pop_out(&detached);
            let this = self.clone();
            let open_panel: OpenPanel = Box::new(move |session_id| this.open(Some(session_id)));
            page.window
                .start_board_prompt_in_background(project_id, prompt_id, Some(open_panel));
            return;
        }
        self.change(|state| state.request_command_terminal_prompt_launch(project_id, prompt_id));
        self.open(None);
    }
}

/// The Command Terminal panel of this window: `useCommandBar`. One component calls it, the layout around every
/// page.
#[must_use]
pub fn use_command_bar() -> CommandBar {
    let page = use_context::<CommandBarPage>();
    let bar = use_hook(|| CommandBar::new(page));
    let page = bar.page();
    let project_id = use_store(&page.projects, |projects| {
        projects
            .current_project
            .as_ref()
            .map(|project| project.id.clone())
    });
    let drawn = use_store(&page.sessions, move |sessions| CommandBarDrawn {
        is_open: sessions.command_bar_visible,
        project_id: project_id.clone(),
        is_open_pending: sessions.pending_open_command_terminal,
        hide_nonce: sessions.command_bar_hide_nonce,
    });
    let draws = bar.clone();
    use_effect_each_drawing(move || draws.after_draw(&drawn));
    let toggles = bar.clone();
    use_keybinding(
        "commandBar.toggle",
        move |_| toggles.toggle(),
        KeybindingOptions::default(),
    );
    bar
}
