//! The stores of the page, made once and given to every screen.
//!
//! The app is in a `GlobalSignal`, because a live edit of any screen makes the root again: its context and hooks are
//! new, and the lists the stores hold have to stay.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_backlog::linear::LinearScreens;
use kangentic_ui_backlog::stores::BacklogStores;
use kangentic_ui_board::board_page::{BoardPage, BoardParts, use_board_page_provider};
use kangentic_ui_board::browser_page::{BrowserFocus, BrowserMicrotasks};
use kangentic_ui_common::outside::use_outside_provider;
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_dialogs::app::{DialogPieces, DialogsApp, DialogsParts, use_dialogs_app_provider};
use kangentic_ui_helpers_board::activity_reason_start::ReasonStarts;
use kangentic_ui_helpers_board::dnd_accessibility::{
    DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions, drag_moved_text, drag_started_text,
    sortable_role_description,
};
use kangentic_ui_helpers_board::git_branches::GitBranches;
use kangentic_ui_helpers_board::page::Clock;
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_helpers_text::project_probe::ProjectProbes;
use kangentic_ui_helpers_text::rebind_state::RebindCapture;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_hooks::use_add_project::AddProject;
use kangentic_ui_hooks::use_base_ref_kind::BaseRefs;
use kangentic_ui_hooks::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_hooks::use_leftover_recheck::LeftoverRecheckPage;
use kangentic_ui_kit::drag::{DragHelp, DragNews, Over, provide_drag_help};
use kangentic_ui_kit::link::{Core, use_core_provider};
use kangentic_ui_stores::backlog::Backlog;
use kangentic_ui_stores::config::{ConfigState, Configs};
use kangentic_ui_stores::leftover_processes::LeftoverProcesses;
use kangentic_ui_stores::pop_out::PopOuts;
use kangentic_ui_stores::pr_sign_in::PrSignIns;
use kangentic_ui_stores::projects::Projects;
use kangentic_ui_stores::sessions::{SessionNeighbors, SessionReplica};
use kangentic_ui_stores::ssh::SshHosts;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::updater::Updater;
use kangentic_ui_stores::workflows::Workflows;
use kangentic_ui_stores::workflows_page::WorkflowsPage;
use kangentic_ui_stores_board::screen::{BOARD, SESSIONS, show_store};
use kangentic_ui_stores_board::{Board, BoardState, Sessions, Store};
use kangentic_ui_task_detail::linear::linear_setup_dialog::LinearSetupDialog;
use kangentic_ui_task_detail::linear::linear_team_picker::LinearTeamPicker;

use super::keyboard::FocusWay;
use super::others::Others;
use super::outside::AppOutside;
use super::pieces::{AppElsewhere, AppPieces};
use super::pushes;
use super::terminal::is_mac;
use super::window::AppWindow;

static APP: GlobalSignal<Option<App>> = Signal::global(|| None);

/// The time since 1970, which the stores compare with times the core wrote.
pub struct WallClock;

impl Clock for WallClock {
    #[expect(clippy::cast_possible_truncation, reason = "a time in whole milliseconds")]
    fn now(&self) -> i64 {
        js_sys::Date::now() as i64
    }
}

/// Every store of the page. A clone is the same one.
#[derive(Clone)]
pub struct App {
    pub core: Core,
    pub page: BoardPage,
    pub window: Rc<AppWindow>,
    pub updater: Updater,
    dialogs: DialogsApp,
    backlog: BacklogStores,
    recheck: LeftoverRecheckPage,
    branches: BranchSettingsPage,
    add_project: AddProject,
}

impl App {
    fn new(core: Core) -> Self {
        let window = Rc::new(AppWindow::new(core.clone()));
        let others = Rc::new(Others::default());
        let configs = Configs::new(Store::new(ConfigState::default()), window.clone());
        let toasts = Toasts::new(Store::default(), window.clone(), configs.clone());
        let projects = Projects::new(Store::default(), window.clone(), configs.clone());
        let pop_outs = PopOuts::new(Store::default(), window.clone());
        let updater = Updater::new(Store::default(), window.clone());
        let neighbors = SessionNeighbors {
            configs: configs.clone(),
            updater: updater.clone(),
            reasons: Rc::new(ReasonStarts::default()),
        };
        let session_store = Store::default();
        let session_replica = SessionReplica::new(session_store.clone(), window.clone(), neighbors);
        let workflows = Workflows::new(Store::default(), window.clone(), session_replica.clone());
        let board = Board::new(
            Store::new(BoardState::default()),
            session_store.clone(),
            window.clone(),
        );
        let page = BoardPage::new(BoardParts {
            core: core.clone(),
            window: window.clone(),
            sessions: Sessions::new(session_store.clone(), window.clone()),
            backlog: Backlog::new(Store::default(), window.clone(), board.clone()),
            board,
            workflows_page: WorkflowsPage::new(
                Store::default(),
                window.clone(),
                (workflows.clone(), pop_outs.clone()),
            ),
            workflows,
            ssh: SshHosts::new(Store::default(), window.clone(), projects.clone()),
            projects,
            session_updates: SessionUpdates::new(
                Rc::new(session_replica.clone()),
                Rc::new(PageTimers::default()),
                Rc::new(BrowserMicrotasks::here()),
                Rc::new(BrowserFocus),
            ),
            session_replica,
            configs,
            toasts,
            pop_outs,
            others: others.clone(),
        });
        others.page.replace(Some(page.clone()));
        window.show(page.clone());
        Self::with_dialogs(core, page, window, updater, session_store)
    }

    /// The part `crates/ui-dialogs` asks for, over the stores that are there.
    fn with_dialogs(
        core: Core,
        page: BoardPage,
        window: Rc<AppWindow>,
        updater: Updater,
        sessions: Store<kangentic_ui_stores_board::SessionState>,
    ) -> Self {
        let clock = Rc::new(WallClock);
        let leftovers = LeftoverProcesses::new(Store::default(), window.clone());
        let elsewhere = Rc::new(AppElsewhere::default());
        let dialogs = DialogsApp::new(DialogsParts {
            window: window.clone(),
            board: page.board.clone(),
            configs: page.configs.clone(),
            hosts: page.ssh.clone(),
            projects: page.projects.clone(),
            leftovers: leftovers.clone(),
            sessions: sessions.clone(),
            workflows: page.workflows.store().clone(),
            elsewhere: elsewhere.clone(),
        });
        elsewhere.app.replace(Some(dialogs.clone()));
        let backlog = BacklogStores {
            backlog: page.backlog.clone(),
            board: page.board.clone(),
            configs: page.configs.clone(),
            pr_sign_ins: PrSignIns::new(Store::default(), window.clone()),
            projects: page.projects.store().clone(),
            sessions,
            toasts: page.toasts.clone(),
            // It has no sink: the port reports to nobody.
            failures: Rc::new(RendererFailures::new(String::new)),
        };
        Self {
            backlog,
            recheck: LeftoverRecheckPage {
                leftovers,
                toasts: page.toasts.store().clone(),
                timers: Rc::new(PageTimers::default()),
                clock: clock.clone(),
                spawn: window.clone(),
            },
            branches: BranchSettingsPage {
                window: window.clone(),
                branches: Rc::new(GitBranches::new(window.clone(), clock.clone(), window.clone())),
                probes: ProjectProbes::new(window.clone(), clock, window.clone()),
                base_refs: BaseRefs::new(window.clone()),
            },
            add_project: AddProject {
                window: window.clone(),
                ssh: page.ssh.store().clone(),
            },
            core,
            page,
            window,
            updater,
            dialogs,
        }
    }
}

struct Help(FocusWay);

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, element: &web_sys::Element) -> bool {
        self.0.was_by_keyboard(element)
    }
}

/// The app that is there, or a new one that follows the core for as long as the page lives.
fn the_app(connect: impl FnOnce() -> Core) -> App {
    if let Some(app) = APP.peek().clone() {
        return app;
    }
    let app = App::new(connect());
    *APP.write() = Some(app.clone());
    // Neither ends before the page does.
    std::mem::forget((
        show_store(app.page.sessions.store(), &SESSIONS),
        show_store(app.page.board.store(), &BOARD),
        pushes::follow(&app),
    ));
    app
}

/// Gives every component below what the screens ask for. `connect` is called once for the page.
pub fn use_app_provider(connect: impl FnOnce() -> Core) -> App {
    let app = use_hook(|| the_app(connect));
    use_core_provider(|| app.core.clone());
    let page = use_board_page_provider(|| app.page.clone());
    let help = use_hook(|| Rc::new(Help(FocusWay::follow())));
    provide_drag_help(help);
    use_context_provider(|| page.drag_page());
    use_context_provider(|| Shortcuts {
        config: page.configs.store().clone(),
        rebind: Rc::new(RebindCapture::default()),
        page: Rc::new(BrowserInput),
        is_mac: is_mac(),
    });
    use_outside_provider(|| Rc::new(AppOutside { page: page.clone() }));
    use_context_provider(|| app.recheck.clone());
    use_context_provider(|| app.branches.clone());
    use_context_provider(|| app.branches.base_refs.clone());
    use_context_provider(|| DialogPieces(Rc::new(AppPieces)));
    use_context_provider(|| app.add_project.clone());
    use_dialogs_app_provider(|| app.dialogs.clone());
    use_context_provider(|| app.backlog.clone());
    use_context_provider(|| LinearScreens {
        setup_dialog: LinearSetupDialog,
        team_picker: LinearTeamPicker,
    });
    app
}
