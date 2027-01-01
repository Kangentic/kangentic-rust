//! What keeps the window up to date.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use kangentic_shared_types::{
    SerializedWorkspaceWindowKind as WindowKind, SerializedWorkspaceWindowState as WindowState,
    Session,
};
use kangentic_ui_hooks::agents::use_agent_drive_veil::{
    AgentDriveVeil, AgentDriveVeilDrawn, AgentDriveVeilPage, use_agent_drive_veil,
};
use kangentic_ui_hooks::terminal::use_focused_sessions_sync::{
    FocusedSessions, FocusedSessionsPage, FocusedSessionsWindow, TerminalWindow, TerminalsOnScreen,
    use_focused_sessions_sync,
};
use kangentic_ui_hooks::terminal::use_mobile_terminal_streams_sync::{
    MobileStreamsPage, MobileStreamsWindow, follow_mobile_terminal_streams,
    use_mobile_terminal_streams_sync,
};
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_stores::sessions::{SessionField, SessionState};
use kangentic_ui_stores::{Shared, State, Store, Subscription, rows};
use kangentic_ui_stores_board::board::{BoardState, BoardView};
use kangentic_ui_utils_board::Registration;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_board::terminal::focused_terminals::FocusedTerminals;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_utils_text::terminal::parked_terminals::ParkedTerminals;
use kangentic_ui_utils_text::terminal::terminal_webgl::{
    AttachWebglOptions, DEFAULT_RETRY_DELAYS_MS, TerminalRendererType, WEBGL_ATTACH_BUDGET,
    WebglAddon, WebglAttachments,
};
use serde_json::{Value, json};

use crate::check;
use crate::drawing::draw_twice;
use crate::panels::project;
use crate::play::{FakeWindow, maybe_text, play, read};
use crate::samples::session;

impl MobileStreamsWindow for FakeWindow {
    fn terminal_streams(&self) -> Answer<Vec<String>> {
        self.call("mobile.getTerminalStreams", &[])
    }

    fn on_terminal_streams_changed(&self, hear: Box<dyn Fn(Vec<String>)>) -> Subscription {
        self.follow(
            "mobile.onTerminalStreamsChanged",
            Rc::new(move |ids| hear(read(ids))),
        )
    }
}

#[test]
fn a_phones_terminals_are_known() {
    check("mobile-terminal-streams", |case| {
        let window = Rc::new(FakeWindow::default());
        let sessions = Store::<SessionState>::default();
        sessions.set(|state| {
            state.mobile_terminal_streamed_session_ids = Shared::new(case.argument(0))
        });
        let notes = Rc::clone(&window);
        let _writes = sessions.subscribe(move |state, changed| {
            if changed.contains(&SessionField::MobileTerminalStreamedSessionIds) {
                notes.note(json!([
                    "streamed",
                    *state.mobile_terminal_streamed_session_ids
                ]));
            }
        });
        let page = MobileStreamsPage {
            window: Rc::clone(&window) as _,
            sessions: sessions.clone(),
        };
        let mounted = RefCell::new(None);
        let steps: Vec<Vec<Value>> = case.argument(1);
        play(&window, &steps, |name, values| match name {
            "mount" => drop(mounted.replace(Some(follow_mobile_terminal_streams(&page)))),
            "changed" => window.push("mobile.onTerminalStreamsChanged", &values[0]),
            "unmount" => drop(mounted.take()),
            other => panic!("no step {other}"),
        })
    });
}

/// A pane with the mark of an agent that works in it.
struct Pane {
    window: Rc<FakeWindow>,
    page: AgentDriveVeilPage,
    veil: AgentDriveVeil,
    session_id: RefCell<Option<String>>,
    is_offscreen: Cell<bool>,
    shown: RefCell<Value>,
    following: OnceCell<[Subscription; 3]>,
}

impl Pane {
    fn mount(
        window: &Rc<FakeWindow>,
        page: &AgentDriveVeilPage,
        session_id: Option<String>,
        is_offscreen: bool,
    ) -> Rc<Self> {
        let pane = Rc::new(Self {
            window: Rc::clone(window),
            page: page.clone(),
            veil: AgentDriveVeil::new(Rc::clone(&page.timers)),
            session_id: RefCell::new(session_id),
            is_offscreen: Cell::new(is_offscreen),
            shown: RefCell::default(),
            following: OnceCell::new(),
        });
        let draws = Rc::downgrade(&pane);
        let redraw = window.redraws(move || draws.upgrade().iter().for_each(|pane| pane.draw()));
        let (sessions, drives, visible) = (Rc::clone(&redraw), Rc::clone(&redraw), redraw);
        let _ = pane.following.set([
            page.sessions.subscribe(move |_, _| sessions()),
            page.drives.subscribe(move |_, _| drives()),
            pane.veil.is_visible().subscribe(move |_, _| visible()),
        ]);
        pane.draw();
        pane
    }

    fn draw(&self) {
        let session_id = self.session_id.borrow().clone();
        let drawn =
            AgentDriveVeilDrawn::read(&self.page, session_id.as_deref(), self.is_offscreen.get());
        let state = json!(self.veil.state(&drawn));
        if self.shown.replace(state.clone()) != state {
            self.window.note(json!(["shows", state]));
        }
        self.veil.after_draw(&drawn);
    }
}

fn sessions_of(value: &Value) -> Shared<Vec<Shared<Session>>> {
    Shared::new(rows(read::<Vec<Session>>(value)))
}

#[test]
fn a_driven_pane_shows_its_mark() {
    check("agent-drive-veil", |case| {
        let start: Value = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        let page = AgentDriveVeilPage {
            timers: Rc::clone(&window) as _,
            sessions: Store::default(),
            drives: Store::default(),
        };
        let running = [json!({ "id": "s1" }), json!({ "id": "s2" })];
        let running: Vec<Session> = running.iter().map(session).collect();
        page.sessions
            .set(|state| state.sessions = rows(running).into());
        if let Some(activity) = start.get("activity") {
            page.sessions
                .set(|state| state.session_activity = read(activity));
        }
        page.drives.set(|state| {
            for id in start["driving"].as_array().into_iter().flatten() {
                state.set_agent_driving(id.as_str().unwrap(), true, None);
            }
            for (id, count) in start["interrupts"].as_object().into_iter().flatten() {
                for _ in 0..count.as_u64().unwrap() {
                    state.note_user_interrupt(id);
                }
            }
        });
        let session_id = start
            .get("session")
            .map_or(Some("s1".to_owned()), maybe_text);
        let mounted: RefCell<Option<Rc<Pane>>> = RefCell::default();
        let pane = || mounted.borrow().clone().unwrap();
        let steps: Vec<Vec<Value>> = case.argument(1);
        play(&window, &steps, |name, values| {
            let id = values.first().and_then(maybe_text);
            match name {
                "mount" => {
                    let is_offscreen = start["offscreen"] == true;
                    mounted.replace(Some(Pane::mount(
                        &window,
                        &page,
                        session_id.clone(),
                        is_offscreen,
                    )));
                }
                "drive" => {
                    let is_driving = values[1] == true;
                    page.drives
                        .set(|state| state.set_agent_driving(&id.unwrap(), is_driving, None));
                }
                "interrupt" => drop(
                    page.drives
                        .set(|state| state.note_user_interrupt(&id.unwrap())),
                ),
                "activity" => {
                    page.sessions
                        .set(|state| state.session_activity = read(&values[0]));
                }
                "sessions" => {
                    page.sessions
                        .set(|state| state.sessions = sessions_of(&values[0]));
                }
                "session" => {
                    pane().session_id.replace(id);
                    pane().draw();
                }
                "offscreen" => {
                    pane().is_offscreen.set(values[0] == true);
                    pane().draw();
                }
                "unmount" => drop(mounted.take()),
                other => panic!("no step {other}"),
            }
        })
    });
}

type Changed = Rc<dyn Fn()>;

/// The windows of a page with terminals.
#[derive(Default)]
struct Windows {
    board: RefCell<Vec<TerminalWindow>>,
    command: RefCell<Vec<TerminalWindow>>,
    changed: Rc<RefCell<Option<Changed>>>,
}

struct TerminalPage {
    window: Rc<FakeWindow>,
    windows: Windows,
}

impl FocusedSessionsWindow for TerminalPage {
    fn board_windows(&self) -> Vec<TerminalWindow> {
        self.windows.board.borrow().clone()
    }
    fn command_windows(&self) -> Vec<TerminalWindow> {
        self.windows.command.borrow().clone()
    }
    fn on_windows_changed(&self, changed: Changed) -> Subscription {
        self.windows.changed.replace(Some(changed));
        let known = Rc::clone(&self.windows.changed);
        Subscription::new(move || drop(known.take()))
    }
    fn set_focused(&self, session_ids: Vec<String>) {
        self.window
            .note(json!(["call", "sessions.setFocused", session_ids]));
    }
}

impl TerminalPage {
    fn show(&self, windows: &RefCell<Vec<TerminalWindow>>, usual_kind: WindowKind, all: &Value) {
        let window = |raw: &Value| TerminalWindow {
            id: read(&raw["id"]),
            anchor: read(&raw["anchor"]),
            session_id: maybe_text(&raw["sessionId"]),
            kind: raw.get("kind").map_or(usual_kind, read),
            state: raw.get("state").map_or(WindowState::Floating, read),
            z_index: raw.get("zIndex").map_or(0, read),
        };
        windows.replace(all.as_array().unwrap().iter().map(window).collect());
        let changed = self.windows.changed.borrow().clone();
        if let Some(changed) = changed {
            changed();
        }
    }
}

struct Addon;
impl WebglAddon for Addon {
    fn clear_texture_atlas(&self) {}
    fn dispose(&self) {}
}

/// The layout, which is what calls the hook.
struct Layout {
    page: FocusedSessionsPage,
    focused: FocusedSessions,
    panel_shows_terminal: Cell<bool>,
    following: OnceCell<Vec<Subscription>>,
}

impl Layout {
    fn mount(window: &Rc<FakeWindow>, page: &FocusedSessionsPage, panel: bool) -> Rc<Self> {
        let layout = Rc::new(Self {
            page: page.clone(),
            focused: FocusedSessions::new(page.clone()),
            panel_shows_terminal: Cell::new(panel),
            following: OnceCell::new(),
        });
        let draws: Weak<Self> = Rc::downgrade(&layout);
        let redraw =
            window.redraws(move || draws.upgrade().iter().for_each(|layout| layout.draw()));
        fn each<S: State>(store: &Store<S>, redraw: &Changed) -> Subscription {
            let redraw = Rc::clone(redraw);
            store.subscribe(move |_, _| redraw())
        }
        let _ = layout.following.set(vec![
            each(&page.board, &redraw),
            each(&page.config, &redraw),
            each(&page.projects, &redraw),
            each(&page.sessions, &redraw),
            each(&page.workflows, &redraw),
            each(&page.workflows_page, &redraw),
            page.window.on_windows_changed(redraw),
        ]);
        layout.draw();
        layout
    }

    fn draw(&self) {
        let screen = TerminalsOnScreen::read(&self.page, self.panel_shows_terminal.get());
        self.focused.after_draw(screen);
    }
}

fn set_state(state: &mut SessionState, name: &str, value: &Value) {
    let ids = || Shared::new(read::<Vec<String>>(value));
    match name {
        "activeSessionId" => state.active_session_id = maybe_text(value),
        "commandBarVisible" => state.command_bar_visible = *value == true,
        "detailTaskId" => state.detail_task_id = maybe_text(value),
        "dialogSessionIds" => state.dialog_session_ids = ids(),
        "mobileTerminalStreamedSessionIds" => state.mobile_terminal_streamed_session_ids = ids(),
        "mountedShellPanes" => state.mounted_shell_panes = Shared::new(read(value)),
        "remoteDetailTaskIds" => state.remote_detail_task_ids = ids(),
        "sessionActivity" => state.session_activity = read(value),
        "sessions" => state.sessions = sessions_of(value),
        "transientSessions" => {
            let entries: IndexMap<String, Value> = read(value);
            let entry = |(key, entry): (String, Value)| {
                let text = |name: &str| maybe_text(&entry[name]).unwrap();
                let entry = kangentic_ui_stores_board::sessions::TransientSessionEntry {
                    project_id: text("projectId"),
                    slot: text("slot"),
                    session_id: text("sessionId"),
                    branch: None,
                };
                (key, Shared::new(entry))
            };
            state.transient_sessions = Shared::new(entries.into_iter().map(entry).collect());
        }
        other => unreachable!("no state {other}"),
    }
}

fn focused_sessions_page(window: &Rc<FakeWindow>) -> (FocusedSessionsPage, Rc<TerminalPage>) {
    let trace = Rc::new(TerminalTrace::new(false, Rc::clone(window) as _));
    let failures = Rc::new(RendererFailures::new(String::new));
    let terminals = Rc::new(TerminalPage {
        window: Rc::clone(window),
        windows: Windows::default(),
    });
    let page = FocusedSessionsPage {
        window: Rc::clone(&terminals) as _,
        board: Store::<BoardState>::default(),
        config: Store::default(),
        projects: Store::default(),
        sessions: Store::default(),
        workflows: Store::default(),
        workflows_page: Store::default(),
        webgl: WebglAttachments::new(Rc::clone(window) as _, Rc::clone(&trace), failures),
        parked: Rc::new(ParkedTerminals::new(Rc::clone(&trace))),
        focused: Rc::new(FocusedTerminals::new(trace)),
    };
    (page, terminals)
}

#[test]
fn the_terminals_on_screen_get_their_output() {
    check("focused-sessions", |case| {
        let start: Value = case.argument(0);
        let window = Rc::new(FakeWindow::default());
        let (page, terminals) = focused_sessions_page(&window);
        let webgl = page.webgl.clone();
        page.sessions
            .set(|state| state.sessions = sessions_of(&start["sessions"]));
        let open_project = |id: Option<String>| {
            let project = id.map(|id| project(&id));
            page.projects.set(|state| state.current_project = project);
        };
        open_project(Some("a".to_owned()));

        let open: RefCell<HashMap<String, [Registration; 3]>> = RefCell::default();
        let attach = |id: String| {
            let noted = |what: &'static str| {
                let (window, id) = (Rc::clone(&window), id.clone());
                move || window.note(json!([what, id]))
            };
            let revealed = page.parked.on_reveal(&id, noted("back in view"));
            let refocused = page
                .focused
                .on_terminal_refocus(&id, Rc::new(noted("gets output again")));
            let (notes, of) = (Rc::clone(&window), id.clone());
            let options = AttachWebglOptions {
                create_addon: Box::new(|_| Some(Rc::new(Addon))),
                retry_delays_ms: DEFAULT_RETRY_DELAYS_MS.to_vec(),
                attach_budget: WEBGL_ATTACH_BUDGET,
                on_renderer_change: Some(Box::new(move |renderer| {
                    let renderer = match renderer {
                        TerminalRendererType::Webgl => "webgl",
                        TerminalRendererType::Dom => "dom",
                    };
                    notes.note(json!(["draws with", of, renderer]));
                })),
            };
            let attached = webgl.attach(&id, options);
            open.borrow_mut()
                .insert(id, [revealed, refocused, attached]);
        };
        // They come with the scene, so what they do is part of its first step.
        read::<Vec<String>>(&start["terminals"])
            .into_iter()
            .for_each(attach);

        let mounted: RefCell<Option<Rc<Layout>>> = RefCell::default();
        let graph = RefCell::new(None);
        let steps: Vec<Vec<Value>> = case.argument(1);
        play(&window, &steps, |name, values| match name {
            "mount" => {
                let layout = Layout::mount(&window, &page, start["panel"] == true);
                mounted.replace(Some(layout));
            }
            "panel" => {
                let layout = mounted.borrow().clone().unwrap();
                layout.panel_shows_terminal.set(values[0] == true);
                layout.draw();
            }
            "panel in settings" => {
                page.config.set(|state| {
                    state
                        .config
                        .change(|config| config.terminal_panel_visible = values[0] == true);
                });
            }
            "view" => {
                let is_board = values[0] == "board";
                let view = if is_board {
                    BoardView::Board
                } else {
                    BoardView::Backlog
                };
                page.board.set(|state| state.active_view = view);
            }
            "project" => open_project(maybe_text(&values[0])),
            "state" => {
                page.sessions.set(|state| {
                    for (name, value) in values[0].as_object().unwrap() {
                        set_state(state, name, value);
                    }
                });
            }
            "board windows" => {
                terminals.show(&terminals.windows.board, WindowKind::TaskDetail, &values[0]);
            }
            "terminal windows" => {
                terminals.show(
                    &terminals.windows.command,
                    WindowKind::CommandTerminal,
                    &values[0],
                );
            }
            "workflows" => {
                page.workflows_page
                    .set(|state| state.page_open = values[0] == true);
                page.workflows
                    .set(|state| state.agent_pane_session_id = maybe_text(&values[1]));
            }
            "graph" => {
                drop(graph.take());
                if values[0] == true {
                    graph.replace(Some(webgl.reserve_context("graph")));
                }
            }
            "terminal" => attach(maybe_text(&values[0]).unwrap()),
            "close" => {
                let ended = open.borrow_mut().remove(values[0].as_str().unwrap());
                drop(ended);
            }
            "unmount" => drop(mounted.take()),
            other => panic!("no step {other}"),
        })
    });
}

#[test]
fn the_hooks_that_keep_up_are_drawn() {
    let window = Rc::new(FakeWindow::default());
    let streams = MobileStreamsPage {
        window: Rc::clone(&window) as _,
        sessions: Store::default(),
    };
    draw_twice(
        |dom| dom.with_root_context(streams),
        use_mobile_terminal_streams_sync,
    );

    let veil = AgentDriveVeilPage {
        timers: Rc::clone(&window) as _,
        sessions: Store::default(),
        drives: Store::default(),
    };
    draw_twice(
        |dom| dom.with_root_context(veil),
        || {
            let _ = use_agent_drive_veil(Some("s1"), false);
        },
    );

    let (focused, _) = focused_sessions_page(&window);
    draw_twice(
        |dom| dom.with_root_context(focused),
        || use_focused_sessions_sync(true),
    );
}
