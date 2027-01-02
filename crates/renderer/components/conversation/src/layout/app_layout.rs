//! The whole main window: what is around the pages, and which page shows: `AppLayout.tsx`.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_i18n::t;
use kangentic_shared_types::{
    OnboardingStepKey, PopOutDescriptor, PopOutProjectParams, PopOutWorkflowsParams, Project,
    Session,
};
use kangentic_ui_board::toolbar::prompts_button::PromptLaunch;
use kangentic_ui_common::layout::app_chrome::APP_RAIL_WIDTH_CLASS;
use kangentic_ui_common::page::mounted;
use kangentic_ui_hooks::input::use_command_bar::use_command_bar;
use kangentic_ui_hooks::input::use_cycle_shortcuts::{
    CycleOptions, CyclePanel, use_cycle_shortcuts,
};
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::projects::use_cross_project_page::{
    AppPages, use_cross_project_page_showing,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::terminal::use_focused_sessions_sync::use_focused_sessions_sync;
use kangentic_ui_hooks::terminal::use_mobile_terminal_streams_sync::use_mobile_terminal_streams_sync;
use kangentic_ui_hooks::terminal::use_terminal_resize::{
    COLLAPSED_HEIGHT, ResizablePanel, TerminalPanelGiven, TerminalPanelPage, use_terminal_resize,
};
use kangentic_ui_pop_out::use_pop_out::{PopOut, use_pop_out};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::board::{BoardState, BoardView};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_utils_text::page::Frames;
use kangentic_ui_utils_text::terminal::panel_sessions::{
    PanelSessionsInput, derive_panel_sessions,
};
use kangentic_ui_utils_text::terminal::terminal_force_collapse::{
    ForceCollapseInput, PanelSessionCounts, TerminalForceCollapse, resolve_terminal_force_collapse,
};
use kangentic_ui_window_manager::window_managers;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::app_rail::AppRail;
use super::chrome_navigation::open_from_chrome;
use super::dev_restart_controller::DevRestartController;
use super::status_bar::StatusBar;
use super::surface_boundary::{SurfaceBoundary, SurfaceName};
use super::title_bar::TitleBar;
use super::toast_container::ToastContainer;
use super::welcome_screen::WelcomeScreen;
use crate::announcements::announcements_page::AnnouncementsPage;
use crate::app::{LayoutApp, SidebarResize, TerminalPanelView, use_layout_app};
use crate::page::px;

/// A component of its own, because it is drawn again at every change of a session.
#[component]
fn FocusedSessionsSync(panel_shows_terminal: bool) -> Element {
    use_focused_sessions_sync(panel_shows_terminal);
    VNode::empty()
}

/// The pages over the board. One in a window of its own is open and does not show here.
#[derive(Clone, PartialEq)]
struct Pages {
    stats: bool,
    stats_window: PopOut,
    monitor: bool,
    monitor_window: PopOut,
    graph: bool,
    graph_window: PopOut,
    workflows: bool,
    workflows_window: PopOut,
    news: bool,
    updates: bool,
}

fn use_pages(app: &LayoutApp) -> Pages {
    Pages {
        stats: use_store(app.usage.store(), |usage| usage.stats_open),
        stats_window: use_pop_out(&PopOutDescriptor::Stats {}),
        monitor: use_store(app.monitor.store(), |monitor| monitor.monitor_open),
        monitor_window: use_pop_out(&PopOutDescriptor::Monitor {}),
        graph: use_store(app.knowledge_graph.store(), |graph| graph.graph_open),
        graph_window: use_pop_out(&PopOutDescriptor::KnowledgeGraph {}),
        workflows: use_store(app.workflows_page.store(), |page| page.page_open),
        workflows_window: use_pop_out(&PopOutDescriptor::Workflows(
            PopOutWorkflowsParams::default(),
        )),
        news: use_store(app.announcements.store(), |news| news.page_open),
        updates: use_store(app.updater.store(), |updater| updater.page_open),
    }
}

/// Runs `effect` when `on` turns true, and with `on` at the start.
fn use_when(on: bool, app: &LayoutApp, effect: impl FnOnce(&LayoutApp) + 'static) {
    let app = app.clone();
    use_effect_on(on, move |on| {
        if *on {
            effect(&app);
        }
    });
}

fn close_news(app: &LayoutApp) {
    app.announcements.set(|news| news.close_page());
}

fn close_updates(app: &LayoutApp) {
    app.updater.set(|updater| updater.close_page());
}

fn hide_command_bar(app: &LayoutApp) {
    app.sessions
        .set(|sessions| sessions.request_hide_command_bar());
}

/// One page shows at a time: the one that opened last closes the others. A page that opens in a window of its
/// own closes here.
fn use_one_page_at_a_time(app: &LayoutApp, pages: &Pages, is_cross_project_page_showing: bool) {
    let Pages {
        stats,
        monitor,
        graph,
        workflows,
        news,
        updates,
        ..
    } = *pages;
    use_when(pages.stats_window.is_open, app, |app| app.usage.close());
    use_when(pages.monitor_window.is_open, app, |app| app.monitor.close());
    use_when(monitor, app, |app| app.usage.close());
    use_when(is_cross_project_page_showing, app, hide_command_bar);
    use_when(stats, app, |app| app.monitor.close());
    use_when(pages.graph_window.is_open, app, |app| {
        app.knowledge_graph.close()
    });
    use_when(graph, app, |app| {
        app.usage.close();
        app.monitor.close();
    });
    use_when_any([stats, monitor], app, |app| app.knowledge_graph.close());
    use_when(news, app, |app| {
        app.usage.close();
        app.monitor.close();
        app.knowledge_graph.close();
        hide_command_bar(app);
    });
    use_when_any([stats, monitor, graph, updates], app, close_news);
    use_when(pages.workflows_window.is_open, app, |app| {
        app.workflows_page.close()
    });
    use_when(workflows, app, |app| {
        app.usage.close();
        app.monitor.close();
        app.knowledge_graph.close();
        close_news(app);
        close_updates(app);
    });
    use_when_any([stats, monitor, graph, news, updates], app, |app| {
        app.workflows_page.close();
    });
    use_when(updates, app, |app| {
        app.usage.close();
        app.monitor.close();
        app.knowledge_graph.close();
        hide_command_bar(app);
    });
    use_when_any([stats, monitor, graph, news], app, close_updates);
}

/// [`use_when`] for several. It runs again when any of them is another value while one is on.
fn use_when_any<const COUNT: usize>(
    ons: [bool; COUNT],
    app: &LayoutApp,
    effect: impl FnOnce(&LayoutApp) + 'static,
) {
    let app = app.clone();
    use_effect_on(ons, move |ons| {
        if ons.contains(&true) {
            effect(&app);
        }
    });
}

/// The shortcuts of the pages, the settings, the panels and a new task.
fn use_page_shortcuts(app: &LayoutApp, pages: &Pages) {
    macro_rules! page_shortcut {
        ($action:literal, $showing:expr, $window:expr, |$pressed:ident| $toggle:expr) => {{
            let ($pressed, window, showing) =
                (app.clone(), $window.clone(), $showing && !$window.is_open);
            use_keybinding(
                $action,
                move |_| {
                    open_from_chrome(&$pressed.configs, showing, || {
                        if window.is_open {
                            window.focus();
                        } else {
                            $toggle;
                        }
                    });
                },
                KeybindingOptions::default(),
            );
        }};
    }
    let pressed = app.clone();
    use_keybinding(
        "settings.toggle",
        move |_| {
            let project = pressed.projects.get().current_project.clone();
            if pressed.configs.get().settings_open {
                pressed.configs.set_settings_open(false);
            } else if let Some(project) = project {
                pressed
                    .configs
                    .open_project_settings(&project.path, &project.name, None);
            } else {
                pressed.configs.set_settings_open(true);
            }
        },
        KeybindingOptions::default(),
    );
    page_shortcut!("stats.toggle", pages.stats, pages.stats_window, |app| app
        .usage
        .toggle());
    page_shortcut!(
        "monitor.toggle",
        pages.monitor,
        pages.monitor_window,
        |app| app.monitor.toggle()
    );
    page_shortcut!(
        "view.toggleWorkflows",
        pages.workflows,
        pages.workflows_window,
        |app| app.workflows_page.toggle_from_rail()
    );
    page_shortcut!(
        "knowledgeGraph.toggle",
        pages.graph,
        pages.graph_window,
        |app| {
            let projects = app.projects.get();
            app.knowledge_graph.toggle(projects.current_id());
        }
    );
}

/// Whether the form of a new task is on the page, looked for in every frame while a step of the walkthrough is on.
/// After the walkthrough it keeps what it saw last, as in the original.
fn use_new_task_dialog_open(app: &LayoutApp, walkthrough_step: Option<OnboardingStepKey>) -> bool {
    let mut is_open = use_signal(|| false);
    let frames = use_context::<TerminalPanelPage>().frames;
    let elsewhere = Rc::clone(&app.elsewhere);
    let screens = use_hook(Screens::here);
    use_effect_on(walkthrough_step, move |step| {
        step.map(|_| {
            EveryFrame::start(frames, move || {
                let _screens = screens.enter();
                let is_there = elsewhere.is_new_task_dialog_open();
                if *is_open.peek() != is_there {
                    is_open.set(is_there);
                }
            })
        })
    });
    is_open()
}

/// Calls in every frame until it is dropped.
struct EveryFrame(#[expect(dead_code, reason = "the frames go on while it is there")] Rc<()>);

impl EveryFrame {
    fn start(frames: Rc<dyn Frames>, call: impl FnMut() + 'static) -> Self {
        let goes_on = Rc::new(());
        Self::ask(frames, Rc::downgrade(&goes_on), Box::new(call));
        Self(goes_on)
    }

    fn ask(frames: Rc<dyn Frames>, goes_on: Weak<()>, mut call: Box<dyn FnMut()>) {
        let next = Rc::clone(&frames);
        frames.request_frame(Box::new(move |_| {
            if goes_on.strong_count() > 0 {
                call();
                Self::ask(next, goes_on, call);
            }
        }));
    }
}

/// What the checklist of a new project and its walkthrough do by themselves.
fn use_onboarding(app: &LayoutApp, project: Option<&Shared<Project>>) {
    let settings_open = use_store(app.configs.store(), |config| config.settings_open);
    let checklist_open = use_store(app.configs.store(), |config| {
        config.onboarding_checklist_open
    });
    let onboarded_ids = use_store(app.configs.store(), |config| {
        config.config.onboarded_project_ids.clone()
    });
    let step = use_store(app.configs.store(), |config| config.walkthrough_step);
    let board_manager_open = use_store(app.board.store(), |board| board.board_manager_open);
    let layers = use_hook(window_managers);
    let task_window_open = use_store(layers.board.store(), |windows| {
        windows.live_windows().next().is_some()
    });
    let progress = app.elsewhere.use_onboarding_progress();
    let start_step = app.elsewhere.use_start_walkthrough_step();
    let new_task_open = use_new_task_dialog_open(app, step);

    // The step whose end leads to the next one, and whether what it opens was open.
    let return_step = use_hook(|| Rc::new(Cell::new(None::<OnboardingStepKey>)));
    let surface_was_open = use_hook(|| Rc::new(Cell::new(false)));
    use_effect_on(step, {
        let (return_step, surface_was_open) =
            (Rc::clone(&return_step), Rc::clone(&surface_was_open));
        move |step| {
            if return_step.replace(*step) != *step || step.is_none() {
                surface_was_open.set(false);
            }
        }
    });
    let is_step_done = step.is_some_and(|step| progress.is_done(step));
    let surfaces = [
        settings_open,
        board_manager_open,
        new_task_open,
        task_window_open,
    ];
    let followed = (
        step,
        is_step_done,
        surfaces,
        checklist_open,
        progress,
        project.cloned(),
    );
    use_effect_on(followed, {
        let app = app.clone();
        move |_| {
            let Some(step) = return_step.get().filter(|_| !checklist_open) else {
                return;
            };
            let is_dialog_open = settings_open || board_manager_open || new_task_open;
            let is_surface_open = (is_dialog_open
                && app.elsewhere.walkthrough_step_opens_dialog(step))
                || (step == OnboardingStepKey::TaskDetailOpened && task_window_open);
            if is_step_done && !is_surface_open {
                surface_was_open.set(false);
                return_step.set(None);
                match app.elsewhere.next_walkthrough_step(&progress, step) {
                    Some(next) => start_step(next),
                    None => {
                        app.configs.set(|config| config.set_walkthrough_step(None));
                    }
                }
                return;
            }
            if is_surface_open {
                surface_was_open.set(true);
                return;
            }
            // The person closed what the step opened and did not do it: back to the list.
            if surface_was_open.replace(false) {
                return_step.set(None);
                app.configs.set(|config| config.set_walkthrough_step(None));
                app.configs
                    .set(|config| config.set_onboarding_checklist_open(true));
            }
        }
    });

    // A window that opens counts. One that was open when its project came does not.
    let watched = use_hook(|| Rc::new(RefCell::new((None::<String>, false))));
    use_effect_on((task_window_open, project.cloned()), {
        let app = app.clone();
        move |(is_open, project)| {
            let project_id = project.as_ref().map(|project| project.id.clone());
            let (before_id, was_open) = watched.replace((project_id.clone(), *is_open));
            if before_id != project_id || was_open || !is_open {
                return;
            }
            if let Some(project_id) = project_id {
                let step = OnboardingStepKey::TaskDetailOpened;
                app.configs
                    .set(|config| config.mark_onboarding_step_completed(&project_id, step));
            }
        }
    });
    // As in the original, a project that opens while the list of the one before still counts as done is marked too.
    use_effect_on((progress.is_complete(), project.cloned()), {
        let app = app.clone();
        move |(is_complete, project)| {
            if let Some(project) = project.as_ref().filter(|_| *is_complete) {
                app.configs.mark_project_onboarded(&project.id);
            }
        }
    });
    // The first project of all opens the list by itself, once.
    let opened_for = use_hook(|| Rc::new(RefCell::new(HashSet::<String>::new())));
    use_effect_on((project.cloned(), onboarded_ids), {
        let app = app.clone();
        move |(project, onboarded_ids)| {
            let is_first = onboarded_ids.as_ref().is_some_and(Vec::is_empty);
            if let Some(project) = project.as_ref().filter(|_| is_first)
                && opened_for.borrow_mut().insert(project.id.clone())
            {
                app.configs
                    .set(|config| config.set_onboarding_checklist_open(true));
            }
        }
    });
}

/// Why the terminal panel is held closed.
fn force_collapse(
    state: &SessionState,
    other_board_task_ids: &IndexSet<String>,
    project_id: Option<&str>,
) -> Option<TerminalForceCollapse> {
    let sessions: Vec<Session> = state
        .sessions
        .iter()
        .map(|session| Session::clone(session))
        .collect();
    let panel = derive_panel_sessions(&PanelSessionsInput {
        sessions: &sessions,
        current_project_id: project_id,
        dialog_session_ids: &state.dialog_session_ids,
        remote_detail_task_ids: &state.remote_detail_task_ids,
        mobile_terminal_streamed_session_ids: &state.mobile_terminal_streamed_session_ids,
        other_board_task_ids: Some(other_board_task_ids),
    });
    resolve_terminal_force_collapse(&ForceCollapseInput {
        counts: PanelSessionCounts {
            active_session_count: panel.active.len(),
            visible_session_count: panel.visible.len(),
        },
        pending_detail_windows_project_id: state.pending_detail_windows_project_id.clone(),
        current_project_id: project_id.map(str::to_owned),
    })
}

fn html_element(event: &MountedEvent) -> Option<HtmlElement> {
    mounted(event)?.dyn_into().ok()
}

#[component]
pub fn AppLayout() -> Element {
    let app = use_layout_app();
    let screens = use_hook(Screens::here);
    let elsewhere = Rc::clone(&app.elsewhere);
    let pages = use_pages(&app);
    let is_cross_project_page_showing = use_cross_project_page_showing(&use_context::<AppPages>());
    let settings_open = use_store(app.configs.store(), |config| config.settings_open);
    let checklist_open = use_store(app.configs.store(), |config| {
        config.onboarding_checklist_open
    });
    let (is_panel_wanted, is_status_bar_shown) = use_store(app.configs.store(), |config| {
        (
            config.config.terminal_panel_visible,
            config.config.status_bar_visible,
        )
    });
    let (is_sidebar_visible, sidebar_width) = use_store(app.configs.store(), |config| {
        let config = &config.global_config;
        (config.sidebar_visible, config.sidebar.width.get())
    });
    let (saved_height, saved_collapsed) = use_store(app.configs.store(), |config| {
        let terminal = &config.global_config.terminal;
        (terminal.panel_height.get(), terminal.panel_collapsed)
    });
    let project = use_store(app.projects.store(), |projects| {
        projects.current_project.clone()
    });
    let project_id = project.as_ref().map(|project| project.id.clone());
    let has_projects = use_store(app.projects.store(), |projects| {
        !projects.projects.is_empty()
    });
    let is_projects_hydrated = use_store(app.projects.store(), |projects| projects.hydrated);
    let is_launch_checked = use_store(app.updater.store(), |updater| updater.launch_checked);
    let is_hydrated = is_projects_hydrated && is_launch_checked;
    let active_view = use_store(app.board.store(), |board| board.active_view);
    let sidebar = elsewhere.use_sidebar_resize(is_sidebar_visible, sidebar_width);

    let other_boards = use_store(app.board.store(), BoardState::other_board_task_ids);
    let held = use_store(app.sessions.store(), {
        let project_id = project_id.clone();
        move |state| force_collapse(state, &other_boards, project_id.as_deref())
    });
    let is_restoring = use_store(app.sessions.store(), {
        let project_id = project_id.clone();
        move |state| {
            let pending = &state.pending_detail_windows_project_id;
            pending.is_some() && *pending == project_id
        }
    });
    let is_listed = use_store(app.sessions.store(), |state| state.sessions_hydrated);
    let is_panel_rendered = is_panel_wanted && active_view == BoardView::Board;
    let mut content_column = use_signal(|| None::<HtmlElement>);
    let panel_container = use_signal(|| None::<HtmlElement>);
    let is_panel_in_page = is_panel_rendered && is_launch_checked && project.is_some();
    let panel = use_terminal_resize(TerminalPanelGiven {
        saved_height,
        saved_collapsed,
        content_column: content_column(),
        container: panel_container().filter(|_| is_panel_in_page),
        is_force_collapsed: held.is_some(),
        switch_key: Some(format!(
            "{}:{}:{}",
            project_id.as_deref().unwrap_or("none"),
            if is_restoring { "restoring" } else { "settled" },
            if is_listed { "listed" } else { "unlisted" },
        )),
    });

    let command_bar = use_command_bar();
    let is_command_bar_open = command_bar.is_open();
    let command_window = use_pop_out(&PopOutDescriptor::CommandTerminal(PopOutProjectParams {
        project_id: project_id.clone().unwrap_or_default(),
        project_name: project
            .as_ref()
            .map(|project| project.name.clone())
            .unwrap_or_default(),
        focus_session_id: None,
    }));
    elsewhere.use_close_command_window_on_removal();
    let toggle_command_terminal = {
        let (app, bar) = (app.clone(), command_bar.clone());
        use_callback(move |()| {
            open_from_chrome(&app.configs, is_command_bar_open, || {
                if is_command_bar_open {
                    bar.close();
                } else {
                    bar.open(None);
                }
            });
        })
    };
    let hide_command_terminal = {
        let bar = command_bar.clone();
        use_callback(move |()| bar.close())
    };
    let launch_prompt = {
        let bar = command_bar.clone();
        use_callback(move |launch: PromptLaunch| {
            bar.launch_board_prompt(&launch.project_id, &launch.prompt_id);
        })
    };
    let search = elsewhere.use_search_palette({
        let app = app.clone();
        Rc::new(move || {
            if active_view == BoardView::Backlog {
                return false;
            }
            app.board.set(|board| board.request_board_search_focus());
            true
        })
    });
    elsewhere.use_view_toggle();
    let panel_shows_terminal = panel.shown.show_content && is_panel_rendered;
    elsewhere.use_remote_detail_owners_sync();
    use_mobile_terminal_streams_sync();
    elsewhere.use_artifacts_settings_requests();
    elsewhere.use_ssh_hosts_sync();
    elsewhere.use_monitor_detail_ownership();
    elsewhere.use_workflows_detail_ownership();
    use_when(true, &app, |app| {
        app.elsewhere.warm_stats_dashboard_on_idle()
    });
    use_one_page_at_a_time(&app, &pages, is_cross_project_page_showing);

    use_page_shortcuts(&app, &pages);
    use_keybinding(
        "view.toggleSidebar",
        move |_| {
            let _screens = screens.enter();
            (sidebar.toggle)(());
        },
        KeybindingOptions::default(),
    );
    use_keybinding(
        "view.toggleTerminalPanel",
        {
            let panel = panel.clone();
            move |_| panel.on_toggle_collapse()
        },
        KeybindingOptions {
            enabled: held != Some(TerminalForceCollapse::NoSessions),
            ..KeybindingOptions::default()
        },
    );
    use_keybinding(
        "task.create",
        {
            let app = app.clone();
            move |_| {
                app.board.set(|board| board.request_new_task());
            }
        },
        KeybindingOptions {
            enabled: active_view == BoardView::Board && project.is_some(),
            ..KeybindingOptions::default()
        },
    );
    use_cycle_shortcuts(CycleOptions {
        open_command_bar: {
            let bar = command_bar.clone();
            Rc::new(move || bar.open(None))
        },
        close_command_bar: {
            let bar = command_bar.clone();
            Rc::new(move || bar.close())
        },
        panel: CyclePanel {
            is_rendered: is_panel_rendered,
            is_collapsed: panel.shown.collapsed,
            is_force_collapsed: held.is_some(),
            on_toggle_collapse: {
                let panel = panel.clone();
                Rc::new(move || panel.on_toggle_collapse())
            },
        },
        is_overlay_showing: is_cross_project_page_showing || pages.news || pages.updates,
    });
    use_onboarding(&app, project.as_ref());
    let close_settings = {
        let app = app.clone();
        use_callback(move |()| app.configs.set_settings_open(false))
    };

    let open_project = project.filter(|_| is_launch_checked);
    rsx! {
        div { class: "h-screen flex flex-col bg-surface",
            FocusedSessionsSync { panel_shows_terminal }
            SurfaceBoundary { surface: SurfaceName::TitleBar,
                TitleBar { show_project_context: !is_cross_project_page_showing }
            }
            div { class: "flex flex-1 min-h-0",
                div { class: "{APP_RAIL_WIDTH_CLASS} flex-shrink-0 flex",
                    SurfaceBoundary { surface: SurfaceName::AppRail,
                        AppRail {
                            projects_open: sidebar.is_open,
                            projects_available: is_hydrated && has_projects,
                            ontoggleprojects: sidebar.toggle,
                            onopensearch: search.open,
                            search_open: search.is_open,
                            ontogglecommandterminal: toggle_command_terminal,
                            command_terminal_open: is_command_bar_open,
                        }
                    }
                }
                div { class: "flex flex-1 min-w-0 min-h-0", "data-dismiss-layer": "board",
                    if is_hydrated && has_projects {
                        SidebarArea { sidebar }
                    }
                    div {
                        class: "flex-1 flex flex-col min-w-0",
                        onmounted: move |event| content_column.set(html_element(&event)),
                        if let Some(project) = &open_project {
                            {elsewhere.view_toggle(launch_prompt, toggle_command_terminal, is_command_bar_open)}
                            {elsewhere.host_degraded_strip(project.clone())}
                            if active_view == BoardView::Backlog {
                                div { class: "flex-1 min-h-0 overflow-hidden",
                                    SurfaceBoundary { surface: SurfaceName::Backlog, {elsewhere.backlog_view()} }
                                }
                                {elsewhere.backlog_dialogs()}
                            } else {
                                div { class: "flex-1 min-h-0 overflow-hidden",
                                    SurfaceBoundary { surface: SurfaceName::Board, {elsewhere.kanban_board()} }
                                }
                                if is_panel_rendered {
                                    TerminalPanelArea {
                                        panel: Panel(panel),
                                        takes_no_height: held.is_some_and(TerminalForceCollapse::takes_no_height),
                                        is_sidebar_resizing: sidebar.is_resizing,
                                        container: panel_container,
                                    }
                                }
                            }
                        } else if is_hydrated && !has_projects {
                            WelcomeScreen {}
                        } else if is_hydrated {
                            div { class: "flex-1 flex items-center justify-center text-fg-faint",
                                div { class: "text-center",
                                    div { class: "text-lg", {t!("Select a project from the sidebar")} }
                                }
                            }
                        }
                    }
                }
            }
            if is_status_bar_shown {
                SurfaceBoundary { surface: SurfaceName::StatusBar, StatusBar {} }
            }
            if pages.stats && !pages.stats_window.is_open {
                {elsewhere.stats_page()}
            }
            if pages.monitor && !pages.monitor_window.is_open {
                {elsewhere.monitor_page()}
            }
            if pages.graph && !pages.graph_window.is_open {
                {elsewhere.knowledge_graph_page()}
            }
            if pages.workflows && !pages.workflows_window.is_open {
                {elsewhere.workflows_page()}
            }
            if pages.news {
                AnnouncementsPage {}
            }
            if pages.updates {
                {elsewhere.updates_page()}
            }
            if settings_open {
                SurfaceBoundary { surface: SurfaceName::Settings, ondismiss: close_settings,
                    {elsewhere.settings_panel()}
                }
            }
            if is_command_bar_open && !command_window.is_open {
                SurfaceBoundary { surface: SurfaceName::CommandTerminal, ondismiss: hide_command_terminal,
                    {elsewhere.command_terminal_layer(hide_command_terminal)}
                }
            }
            {elsewhere.command_terminal_browser_bridge()}
            {elsewhere.command_terminal_browser_host()}
            if search.is_open {
                SurfaceBoundary { surface: SurfaceName::Search, ondismiss: search.close,
                    {elsewhere.search_palette(search.close)}
                }
            }
            {elsewhere.project_path_missing_dialog()}
            {elsewhere.add_project_dialogs()}
            {elsewhere.leftover_processes_dialog()}
            if checklist_open {
                {elsewhere.welcome_checklist_dialog()}
            }
            {elsewhere.walkthrough_layer()}
            {elsewhere.language_suggestion()}
            ToastContainer {}
            DevRestartController {}
            {elsewhere.window_dictation()}
            {elsewhere.window_layer()}
        }
    }
}

/// The list of projects, and the edge that sizes it.
#[component]
fn SidebarArea(sidebar: SidebarResize) -> Element {
    let app = use_layout_app();
    let SidebarResize {
        is_open,
        width,
        is_resizing,
        is_ready,
        toggle,
        on_resize_start,
    } = sidebar;
    let border = if is_open { "border-r border-edge" } else { "" };
    let slides = if is_ready && !is_resizing {
        "transition-[width] duration-200 ease-in-out"
    } else {
        ""
    };
    let fades = if is_ready {
        "transition-opacity duration-200 ease-in-out"
    } else {
        ""
    };
    let shows = if is_open {
        "opacity-100"
    } else {
        "opacity-0 pointer-events-none"
    };
    let shown_width = px(if is_open { width } else { 0.0 });
    let full_width = px(width);
    let edge = if is_resizing {
        "bg-accent"
    } else {
        "bg-transparent group-hover:bg-accent"
    };
    rsx! {
        div {
            class: "flex-shrink-0 overflow-hidden relative {border} {slides}",
            style: "width:{shown_width}",
            "data-testid": "sidebar-area",
            "data-open": if is_open { "true" } else { "false" },
            div {
                class: "h-full {fades} {shows}",
                style: "width:{full_width}",
                "inert": (!is_open).then_some(kangentic_ui_kit::INERT),
                SurfaceBoundary { surface: SurfaceName::Sidebar, {app.elsewhere.project_sidebar(toggle)} }
            }
        }
        div { class: "relative w-0 flex-shrink-0",
            if is_open || is_resizing {
                div {
                    "data-testid": "sidebar-resize-handle",
                    class: "group absolute inset-y-0 -left-px z-10 w-[5px] cursor-col-resize select-none",
                    onmousedown: on_resize_start,
                    "data-no-dismiss": "true",
                    div {
                        class: "absolute inset-y-0 left-0 w-0.5 transition-colors {edge}",
                        "aria-hidden": "true",
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
struct Panel(ResizablePanel);

impl PartialEq for Panel {
    /// What does things is the same for as long as the layout lives.
    fn eq(&self, other: &Self) -> bool {
        self.0.shown == other.0.shown
    }
}

/// The terminal panel under the board, and the edge that sizes it.
#[component]
fn TerminalPanelArea(
    panel: Panel,
    takes_no_height: bool,
    is_sidebar_resizing: bool,
    container: Signal<Option<HtmlElement>>,
) -> Element {
    let app = use_layout_app();
    let shown = panel.0.shown;
    let toggle = {
        let panel = panel.0.clone();
        use_callback(move |()| panel.on_toggle_collapse())
    };
    let height = if takes_no_height {
        0.0
    } else if shown.collapsed {
        COLLAPSED_HEIGHT
    } else {
        shown.height
    };
    let height = px(height);
    let slides = if shown.ready && !shown.is_resizing && !shown.suppress_transition {
        "transition-[height] duration-200 ease-in-out"
    } else {
        ""
    };
    let pointer = if shown.is_resizing || is_sidebar_resizing {
        "pointer-events-none"
    } else {
        ""
    };
    let edge = if shown.is_resizing {
        "bg-accent"
    } else {
        "bg-transparent group-hover:bg-accent"
    };
    rsx! {
        if !shown.collapsed {
            div {
                "data-testid": "terminal-resize-handle",
                class: "resize-handle group relative h-1 border-t border-edge flex-shrink-0 cursor-row-resize",
                onmousedown: move |event| panel.0.on_resize_start(&event),
                "data-no-dismiss": "true",
                div {
                    class: "absolute inset-x-0 -top-px h-0.5 transition-colors {edge}",
                    "aria-hidden": "true",
                }
            }
        }
        div {
            onmounted: move |event| container.set(html_element(&event)),
            "data-testid": "terminal-panel-container",
            "data-collapsed": if shown.collapsed { "true" } else { "false" },
            "data-terminal-layout-scope": "",
            style: "height:{height}",
            class: "flex-shrink-0 overflow-hidden {slides} {pointer}",
            SurfaceBoundary { surface: SurfaceName::TerminalPanel,
                {
                    app.elsewhere
                        .terminal_panel(TerminalPanelView {
                            is_collapsed: shown.collapsed,
                            shows_content: shown.show_content,
                            on_toggle_collapse: toggle,
                        })
                }
            }
        }
    }
}
