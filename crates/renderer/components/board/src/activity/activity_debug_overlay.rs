//! A panel for developers over the app: what the activity engine holds for each running session. Its text is
//! English in every language.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_shared_domain::activity_engine::NO_ACTIVITY_HOLD_FLAG;
use kangentic_shared_domain::js::{first_units, to_fixed};
use kangentic_shared_types::{
    ActivityReason, ActivityState, ActivityStatsSnapshot,
    ActivityStatsSnapshotRecentTransitionReasonKind, ConfigPatch, Number, SessionStatus,
};
use kangentic_ui_common::page::{self, ElementRef, Frame, Listener, Timeout, use_element_ref};
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    BUG, GRIP_VERTICAL, IconData, LOADER_CIRCLE, LOCK, MAIL, ORBIT, ROTATE_CW, TERMINAL, WRENCH, X,
};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, Life, SESSIONS, Screens, use_effect_on, use_shown};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_window_api::messages::sessions::GetActivityStats;
use serde_json::{Map, json};
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlElement};

use crate::activity::activity_timeline::{ActivityTimeline, plural};
use crate::board_page::{BoardPage, use_board_page};

const POLL_INTERVAL_MS: i32 = 2000;
const PANEL_ESTIMATED_HEIGHT_PX: f64 = 300.0;
const MAX_COLS: usize = 3;
const COL_WIDTH_PX: usize = 360;
const GAP_PX: usize = 12;
const PANEL_PADDING_X_PX: usize = 24;
const SCROLL_THRESHOLD_SESSIONS: usize = 10;
const VISIBLE_TRANSITIONS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Position {
    left: f64,
    top: f64,
}

/// Where the panel was dropped last, for when it opens again.
static LAST_POSITION: GlobalSignal<Option<Position>> = Signal::global(|| None);

fn turn_overlay(page: &BoardPage, is_on: bool) {
    let patch = Map::from_iter([(
        "developer".to_owned(),
        json!({ "activityDebugOverlay": is_on }),
    )]);
    drop(page.configs.update_config(ConfigPatch(patch)));
}

#[component]
pub fn ActivityDebugOverlay() -> Element {
    let page = use_board_page();
    let is_on = use_store(page.configs.store(), |state| {
        let developer = state.global_config.developer.as_ref();
        developer.and_then(|developer| developer.activity_debug_overlay) == Some(true)
    });
    use_keybinding(
        "debug.toggleOverlay",
        move |_| {
            turn_overlay(&page, !is_on);
            let (title, message) = if is_on {
                (
                    "Debug overlay off",
                    "Activity engine debug overlay disabled.",
                )
            } else {
                ("Debug overlay on", "Activity engine debug overlay enabled.")
            };
            page.toasts.add_toast(NewToast::timed(
                ToastVariant::Info,
                title.to_owned(),
                message.to_owned(),
            ));
        },
        KeybindingOptions::default(),
    );
    rsx! {
        if is_on {
            ActivityDebugOverlayContent {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridLayout {
    pub cols: usize,
    pub width_px: usize,
}

#[must_use]
pub fn compute_grid_layout(session_count: usize) -> GridLayout {
    let mut cols = 1;
    // The root, rounded up.
    while cols < MAX_COLS && cols * cols < session_count {
        cols += 1;
    }
    GridLayout {
        cols,
        width_px: COL_WIDTH_PX * cols + GAP_PX * (cols - 1) + PANEL_PADDING_X_PX,
    }
}

/// Compares what each kind says, and not since when.
#[must_use]
pub fn reasons_equal(first: &ActivityReason, second: &ActivityReason) -> bool {
    match (first, second) {
        (ActivityReason::Idle { .. }, ActivityReason::Idle { .. }) => true,
        (
            ActivityReason::Permission {
                wait_kind: first, ..
            },
            ActivityReason::Permission {
                wait_kind: second, ..
            },
        ) => first == second,
        _ => first == second,
    }
}

/// Whether two answers show the same, apart from the times that move on by themselves.
#[must_use]
pub fn snapshots_content_equal(
    first: &ActivityStatsSnapshot,
    second: &ActivityStatsSnapshot,
) -> bool {
    let content = |of: &ActivityStatsSnapshot| {
        (
            (of.activity, of.pending_tool_count, of.subagent_depth),
            of.anonymous_background_shell_count,
            (of.turn_active, of.permission_pending, of.pending_idle_armed),
            of.recent_transitions.len(),
        )
    };
    let last = |of: &ActivityStatsSnapshot| {
        let last = of.recent_transitions.last();
        last.map_or((Number::ZERO, String::new()), |last| {
            (last.ts, last.trigger.clone())
        })
    };
    first.session_id == second.session_id
        && content(first) == content(second)
        && first.permission_wait_kind == second.permission_wait_kind
        && first.background_shell_ids == second.background_shell_ids
        && first.exempt_background_shell_ids == second.exempt_background_shell_ids
        && reasons_equal(&first.reason, &second.reason)
        && first.compensation_counters == second.compensation_counters
        && last(first) == last(second)
}

/// The panel's element and the drag of it, which moves the element with no drawing.
#[derive(Default)]
struct Panel {
    element: ElementRef,
    header: ElementRef,
    /// Where the element is now.
    at: Cell<Option<Position>>,
    drag: Cell<Option<Drag>>,
    listeners: RefCell<Vec<Listener>>,
    frame: RefCell<Option<Frame>>,
}

#[derive(Clone, Copy)]
struct Drag {
    pointer_id: i32,
    offset: (f64, f64),
    size: (f64, f64),
}

impl Panel {
    fn apply(&self, position: Position) {
        let element = self.element.get();
        if let Some(element) = element
            .as_ref()
            .and_then(|element| element.dyn_ref::<HtmlElement>())
        {
            let (left, top) = (Number::new(position.left), Number::new(position.top));
            let moved = format!("translate3d({left}px, {top}px, 0)");
            // Refused only for a text that is no transform.
            let _ = element.style().set_property("transform", &moved);
        }
    }

    fn flush(&self) {
        if let Some(position) = self.at.get() {
            self.apply(position);
        }
    }

    /// The middle of the window. `None` while the window or the panel has no size.
    fn centered(&self) -> Option<Position> {
        let (width, height) = page::window_size();
        let rect = self.element.get()?.get_bounding_client_rect();
        let sizes = [width, height, rect.width(), rect.height()];
        sizes.iter().all(|size| *size != 0.0).then(|| Position {
            left: ((width - rect.width()) / 2.0).max(20.0),
            top: ((height - rect.height()) / 2.0).max(20.0),
        })
    }

    fn follow_pointer(panel: &Rc<Self>, event: &web_sys::PointerEvent) {
        let Some(drag) = panel
            .drag
            .get()
            .filter(|drag| drag.pointer_id == event.pointer_id())
        else {
            return;
        };
        let (width, height) = page::window_size();
        let (x, y) = (f64::from(event.client_x()), f64::from(event.client_y()));
        panel.at.set(Some(Position {
            left: (x - drag.offset.0).min(width - drag.size.0).max(0.0),
            top: (y - drag.offset.1).min(height - drag.size.1).max(0.0),
        }));
        if panel.frame.borrow().is_none() {
            let weak = Rc::downgrade(panel);
            panel.frame.replace(Frame::new(move || {
                if let Some(panel) = weak.upgrade() {
                    let ran = panel.frame.take();
                    panel.flush();
                    drop(ran);
                }
            }));
        }
    }

    /// Whether this pointer was the one that dragged.
    fn let_go(&self, event: &web_sys::PointerEvent) -> bool {
        let is_it = self
            .drag
            .get()
            .is_some_and(|drag| drag.pointer_id == event.pointer_id());
        if is_it {
            drop(self.listeners.take());
            if self.frame.take().is_some() {
                self.flush();
            }
            self.drag.set(None);
        }
        is_it
    }

    /// Takes hold of the panel by its header.
    fn take_hold(
        panel: &Rc<Self>,
        event: &web_sys::PointerEvent,
        landed: impl Fn(Option<Position>) + 'static,
    ) {
        let Some((element, window)) = panel.element.get().zip(page::window()) else {
            return;
        };
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<WebElement>().ok());
        let is_button = target.is_some_and(|target| {
            target
                .closest("[data-overlay-button]")
                .ok()
                .flatten()
                .is_some()
        });
        if event.button() != 0 || is_button {
            return;
        }
        let rect = element.get_bounding_client_rect();
        panel.drag.set(Some(Drag {
            pointer_id: event.pointer_id(),
            offset: (
                f64::from(event.client_x()) - rect.left(),
                f64::from(event.client_y()) - rect.top(),
            ),
            size: (rect.width(), rect.height()),
        }));
        let start = Position {
            left: rect.left(),
            top: rect.top(),
        };
        panel.apply(start);
        panel.at.set(Some(start));
        if let Some(header) = panel.header.get() {
            // Fails for a pointer that is up already.
            let _ = header.set_pointer_capture(event.pointer_id());
        }
        event.prevent_default();
        let landed = Rc::new(landed);
        let on_move = {
            let panel = Rc::clone(panel);
            move |event: web_sys::Event| {
                if let Some(event) = event.dyn_ref() {
                    Self::follow_pointer(&panel, event);
                }
            }
        };
        let on_up = |panel: &Rc<Self>| {
            let (panel, landed) = (Rc::clone(panel), Rc::clone(&landed));
            move |event: web_sys::Event| {
                if event.dyn_ref().is_some_and(|event| panel.let_go(event)) {
                    landed(panel.at.get());
                }
            }
        };
        let listeners = vec![
            Listener::bubble(&window, "pointermove", on_move),
            Listener::bubble(&window, "pointerup", on_up(panel)),
            Listener::bubble(&window, "pointercancel", on_up(panel)),
        ];
        drop(panel.listeners.replace(listeners));
    }
}

/// Runs `call` every `milliseconds` until `next` is dropped.
fn every(next: &Rc<RefCell<Option<Timeout>>>, milliseconds: i32, call: Rc<dyn Fn()>) {
    let weak = Rc::downgrade(next);
    let timer = Timeout::new(milliseconds, move || {
        if let Some(next) = weak.upgrade() {
            let ran = next.take();
            every(&next, milliseconds, Rc::clone(&call));
            call();
            drop(ran);
        }
    });
    next.replace(timer);
}

type Snapshots = Vec<Shared<ActivityStatsSnapshot>>;

/// What the last poll brought.
#[derive(Clone, Copy)]
struct Polled {
    snapshots: Signal<Snapshots>,
    now: Signal<f64>,
    /// The sessions a poll has answered for, as [`use_polled`] was given them.
    done_for: Signal<Option<Vec<String>>>,
}

/// Asks for each session in turn, now and every two seconds, but not during a drag.
fn use_polled(session_ids: Vec<String>, panel: &Rc<Panel>) -> Polled {
    let page = use_board_page();
    let mut polled = Polled {
        snapshots: use_signal(Vec::new),
        now: use_signal(|| page.others.local_time().now),
        done_for: use_signal(|| None),
    };
    let known = use_hook(|| {
        Rc::new(RefCell::new(
            HashMap::<String, Shared<ActivityStatsSnapshot>>::new(),
        ))
    });
    let panel = Rc::clone(panel);
    use_effect_on(session_ids, move |session_ids| {
        let life = Life::default();
        let screens = Screens::here();
        let poll: Rc<dyn Fn()> = {
            let (session_ids, life) = (session_ids.clone(), life.clone());
            Rc::new(move || {
                if panel.drag.get().is_some() {
                    return;
                }
                let (page, known, life, ids) = (
                    page.clone(),
                    Rc::clone(&known),
                    life.clone(),
                    session_ids.clone(),
                );
                screens.spawn(async move {
                    let mut results = Vec::new();
                    for session_id in &ids {
                        let answer = page.ask(GetActivityStats {
                            session_id: session_id.clone(),
                        });
                        // One that fails is left out, and asked again by the next poll.
                        let Ok(Some(snapshot)) = answer.await else {
                            continue;
                        };
                        let same = known.borrow().get(session_id).cloned();
                        let same = same.filter(|known| snapshots_content_equal(known, &snapshot));
                        results.push(same.unwrap_or_else(|| Shared::new(snapshot)));
                    }
                    if life.is_over() {
                        return;
                    }
                    let by_id = results
                        .iter()
                        .map(|snapshot| (snapshot.session_id.clone(), snapshot.clone()));
                    known.replace(by_id.collect());
                    polled.now.set(page.others.local_time().now);
                    if *polled.snapshots.peek() != results {
                        polled.snapshots.set(results);
                    }
                    if polled.done_for.peek().as_ref() != Some(&ids) {
                        polled.done_for.set(Some(ids));
                    }
                });
            })
        };
        poll();
        let next = Rc::default();
        every(&next, POLL_INTERVAL_MS, poll);
        (life.end_on_drop(), next)
    });
    polled
}

fn short_id(session_id: &str) -> &str {
    first_units(session_id, 8)
}

#[component]
fn ActivityDebugOverlayContent() -> Element {
    let page = use_board_page();
    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    let session_ids = use_shown(&SESSIONS, project_id, |state, project_id| {
        let running = state.sessions.iter().filter(|session| {
            Some(&session.project_id) == project_id.as_ref()
                && session.status == SessionStatus::Running
        });
        running
            .map(|session| session.id.clone())
            .collect::<Vec<_>>()
    });
    let tasks = use_shown(&BOARD, (), |state, ()| state.tasks.clone());
    let labels = use_shown(
        &SESSIONS,
        (session_ids.clone(), tasks),
        |state, (ids, tasks)| {
            let transient = state.transient_sessions.values();
            let transient: HashSet<&str> =
                transient.map(|entry| entry.session_id.as_str()).collect();
            let sessions = state
                .sessions
                .iter()
                .filter(|session| ids.contains(&session.id));
            let labels = sessions.map(|session| {
                let label = if transient.contains(session.id.as_str()) {
                    "Command Terminal".to_owned()
                } else {
                    let task = tasks.iter().find(|task| task.id == session.task_id);
                    task.map_or_else(
                        || short_id(&session.id).to_owned(),
                        |task| task.title.clone(),
                    )
                };
                (session.id.clone(), label)
            });
            Rc::new(labels.collect::<HashMap<_, _>>())
        },
    );

    let element = use_element_ref();
    let header = use_element_ref();
    let panel = use_hook(|| {
        Rc::new(Panel {
            element,
            header,
            ..Panel::default()
        })
    });
    let polled = use_polled(session_ids.clone(), &panel);
    let snapshots = polled.snapshots.cloned();
    let poll_now = (polled.now)();
    let first_poll_complete = polled.done_for.read().as_ref() == Some(&session_ids);
    let layout = compute_grid_layout(snapshots.len().max(1));
    let scrolls = snapshots.len() >= SCROLL_THRESHOLD_SESSIONS;

    let mut position = use_signal(|| *LAST_POSITION.peek());
    let mut is_positioned = use_signal(|| position.peek().is_some());
    let center = use_callback({
        let panel = Rc::clone(&panel);
        move |()| {
            let centered = panel.centered().filter(|_| !*is_positioned.peek());
            if centered.is_some() {
                position.set(centered);
                is_positioned.set(true);
            }
        }
    });
    if panel.drag.get().is_none() {
        panel.at.set(position());
    }
    use_effect_on(position(), {
        let panel = Rc::clone(&panel);
        move |position| {
            if let Some(position) = position {
                panel.apply(*position);
            }
        }
    });
    use_effect_on(is_positioned(), move |is_positioned| {
        if *is_positioned {
            return None;
        }
        center.call(());
        let window = page::window()?;
        Some(Listener::bubble(&window, "resize", move |_| {
            center.call(())
        }))
    });
    use_effect_on(layout.width_px, {
        let panel = Rc::clone(&panel);
        move |width| {
            let element = panel.element.get();
            let height = element.map_or(PANEL_ESTIMATED_HEIGHT_PX, |element| {
                element.get_bounding_client_rect().height()
            });
            let window = page::window_size();
            #[expect(clippy::cast_precision_loss, reason = "at most three columns")]
            let most = (
                (window.0 - *width as f64).max(0.0),
                (window.1 - height).max(0.0),
            );
            let now = *position.peek();
            let inside = now.map(|now| Position {
                left: now.left.min(most.0),
                top: now.top.min(most.1),
            });
            if inside != now {
                position.set(inside);
            }
        }
    });
    let is_shown = !snapshots.is_empty() || !session_ids.is_empty();
    let was_shown = use_hook(|| Rc::new(Cell::new(false)));
    use_effect_on(is_shown, move |is_shown| {
        // With its element gone the panel forgets its place, and comes back in the middle.
        if was_shown.replace(*is_shown) && !is_shown {
            position.set(None);
            is_positioned.set(false);
        }
    });
    use_drop({
        let panel = Rc::clone(&panel);
        move || {
            drop((panel.listeners.take(), panel.frame.take()));
            panel.drag.set(None);
        }
    });
    if !is_shown {
        return VNode::empty();
    }
    let hold = {
        let panel = Rc::clone(&panel);
        move |event: PointerEvent| {
            if let Some(event) = event.downcast::<web_sys::PointerEvent>() {
                Panel::take_hold(&panel, event, move |landed| {
                    let mut position = position;
                    position.set(landed);
                    *LAST_POSITION.write() = landed;
                });
            }
        }
    };
    rsx! {
        div {
            onmounted: {
                let panel = Rc::clone(&panel);
                move |event: MountedEvent| {
                    panel.element.keep(&event);
                    center.call(());
                }
            },
            class: "fixed top-0 left-0 z-50 bg-surface-raised border border-edge rounded-md shadow-lg text-xs select-none",
            width: "{layout.width_px}px",
            will_change: "transform",
            touch_action: "none",
            visibility: if is_positioned() { "visible" } else { "hidden" },
            "data-testid": "activity-debug-overlay",
            div {
                onmounted: move |event| panel.header.keep(&event),
                class: "flex items-center gap-2 px-3 py-2 border-b border-edge cursor-grab active:cursor-grabbing",
                onpointerdown: hold,
                title: "Drag to reposition",
                Icon { icon: GRIP_VERTICAL, size: 12.0, class: "text-fg-disabled shrink-0" }
                div { class: "flex items-center gap-1.5 text-fg-faint flex-1 min-w-0",
                    Icon { icon: BUG, size: 12.0 }
                    span { class: "font-medium", "Activity Engine Debugger" }
                    CapturedAt { poll_now }
                }
                button {
                    r#type: "button",
                    "data-overlay-button": "true",
                    onclick: move |_| turn_overlay(&page, false),
                    class: "text-fg-faint hover:text-fg-tertiary",
                    title: "Close (Ctrl+Alt+Shift+D)",
                    Icon { icon: X, size: 12.0 }
                }
            }
            div {
                class: if scrolls {
                    "p-3 overflow-auto max-h-96"
                } else {
                    "p-3 overflow-auto max-h-[80vh]"
                },
                if !first_poll_complete {
                    div { class: "flex items-center gap-2 text-fg-faint text-[11px]",
                        Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
                        span { "Loading activity state..." }
                    }
                } else if snapshots.is_empty() {
                    DesyncDiagnostic { session_ids, labels }
                } else {
                    div {
                        class: "grid gap-3",
                        grid_template_columns: "repeat({layout.cols}, minmax(0, 1fr))",
                        for snapshot in snapshots {
                            SnapshotRow {
                                key: "{snapshot.session_id}",
                                label: label_of(&labels, &snapshot.session_id),
                                snapshot,
                                poll_now,
                            }
                        }
                    }
                }
            }
        }
    }
}

fn label_of(labels: &HashMap<String, String>, session_id: &str) -> String {
    let label = labels.get(session_id).map(String::as_str);
    label.unwrap_or_else(|| short_id(session_id)).to_owned()
}

#[component]
fn DesyncDiagnostic(session_ids: Vec<String>, labels: Rc<HashMap<String, String>>) -> Element {
    let page = use_board_page();
    let mut resyncing = use_signal(|| false);
    let resync = move |_| {
        let page = page.clone();
        resyncing.set(true);
        spawn(async move {
            page.session_replica.sync_sessions().await;
            resyncing.set(false);
        });
    };
    let word = if session_ids.len() == 1 {
        "session"
    } else {
        "sessions"
    };
    rsx! {
        div { class: "space-y-2 text-[11px]",
            div { class: "text-fg-secondary",
                "Activity engine has no state for "
                "{session_ids.len()}"
                " "
                {word}
                " the renderer believes are running. The renderer cache or the registry/engine pair has drifted."
            }
            div { class: "space-y-1",
                for session_id in session_ids {
                    div {
                        key: "{session_id}",
                        class: "flex items-center gap-2 min-w-0",
                        span {
                            class: "font-medium text-fg-secondary truncate",
                            title: session_id.clone(),
                            {label_of(&labels, &session_id)}
                        }
                        span {
                            class: "font-mono text-fg-disabled shrink-0",
                            title: "Session ID prefix",
                            {short_id(&session_id)}
                        }
                    }
                }
            }
            button {
                r#type: "button",
                "data-overlay-button": "true",
                onclick: resync,
                disabled: resyncing(),
                class: "inline-flex items-center gap-1 px-2 py-1 rounded text-[11px] bg-surface-raised border border-edge text-fg-secondary hover:bg-surface-hover disabled:opacity-60",
                title: "Re-fetch sessions and activity from the main process",
                Icon { icon: ROTATE_CW, size: 12.0, class: if resyncing() { "animate-spin" } else { "" } }
                span {
                    if resyncing() {
                        "Resyncing..."
                    } else {
                        "Resync"
                    }
                }
            }
        }
    }
}

#[component]
pub fn SnapshotRow(
    snapshot: Shared<ActivityStatsSnapshot>,
    label: String,
    poll_now: f64,
) -> Element {
    let (session_events, model_id) =
        use_shown(&SESSIONS, snapshot.session_id.clone(), |state, id| {
            let usage = state.session_usage.get(id);
            (
                state.session_events.get(id).cloned(),
                usage
                    .map(|usage| usage.model.id.clone())
                    .filter(|id| !id.is_empty()),
            )
        });
    let anonymous = snapshot.anonymous_background_shell_count;
    let shells =
        Number::new(Number::from(snapshot.background_shell_ids.len()).get() + anonymous.get());
    let wait_kind = snapshot.permission_wait_kind.as_ref();
    let wait_kind = wait_kind.map_or("unknown", |kind| kind.as_str()).to_owned();
    let session_id = snapshot.session_id.clone();
    rsx! {
        div {
            class: "space-y-2 min-w-0 border border-edge/50 rounded-md p-2.5 bg-surface/30",
            "data-session-id": session_id.clone(),
            div { class: "flex items-center gap-2 text-[11px] min-w-0",
                span {
                    class: "font-medium text-fg-secondary truncate",
                    title: session_id.clone(),
                    {label}
                }
                span {
                    class: "font-mono text-fg-disabled shrink-0",
                    title: "Session ID prefix",
                    {short_id(&session_id)}
                }
                if let Some(model_id) = model_id {
                    span {
                        class: "font-mono text-fg-disabled shrink-0 truncate",
                        title: "Model id (adapter is implicit from the prefix - claude-* / codex-* / etc.)",
                        {model_id}
                    }
                }
            }
            StatusRow { snapshot: snapshot.clone() }
            div { class: "grid grid-cols-2 gap-x-4 gap-y-1",
                CounterRow {
                    label: "Pending tools",
                    value: snapshot.pending_tool_count,
                    tooltip: "Tool calls currently in flight (PreToolUse fired, PostToolUse not yet)",
                }
                CounterRow {
                    label: "Subagents",
                    value: snapshot.subagent_depth,
                    tooltip: "Active nested Task subagent depth",
                }
                CounterRow {
                    label: "Background shells",
                    value: shells,
                    tooltip: "Bash(run_in_background:true) calls plus shells the watcher adopted from the OS process tree. These hold the session active.",
                }
                CounterRow {
                    label: "Background shells (exempt)",
                    value: Number::from(snapshot.exempt_background_shell_ids.len()),
                    tooltip: "Shells launched with {NO_ACTIVITY_HOLD_FLAG} (/preview's watcher) or marked as services by the agent. Still tracked for liveness, but excluded from the predicate, so they never hold the session active.",
                }
                FlagRow {
                    label: "Turn active",
                    value: snapshot.turn_active,
                    tooltip: "True between any thinking-initiating event (Prompt, ToolStart, BackgroundShellStart, etc.) and the next idle event",
                }
                FlagRow {
                    label: "Permission",
                    value: snapshot.permission_pending,
                    tooltip: "Agent is waiting for the user to approve a tool use",
                }
                div {
                    class: "flex items-center justify-between gap-2",
                    title: "What the pending wait is for, as the agent reported it: question, approval, or unknown when it did not say",
                    span { class: "text-fg-faint truncate cursor-help", "Wait kind" }
                    span {
                        class: if snapshot.permission_pending {
                            "font-mono tabular-nums shrink-0 text-attention font-medium"
                        } else {
                            "font-mono tabular-nums shrink-0 text-fg-disabled"
                        },
                        if snapshot.permission_pending {
                            {wait_kind}
                        } else {
                            "-"
                        }
                    }
                }
            }
            if !snapshot.recent_transitions.is_empty() {
                RecentTransitions { snapshot: snapshot.clone(), poll_now }
            }
            ActivityTimeline { snapshot: snapshot.clone(), session_events, poll_now }
        }
    }
}

#[component]
fn RecentTransitions(snapshot: Shared<ActivityStatsSnapshot>, poll_now: f64) -> Element {
    let all = &snapshot.recent_transitions;
    let visible = &all[all.len().saturating_sub(VISIBLE_TRANSITIONS)..];
    rsx! {
        div { class: "space-y-1 pt-1",
            div { class: "flex items-center justify-between gap-2",
                span { class: "text-[10px] uppercase tracking-wider font-medium text-fg-faint", "Activity log" }
                span {
                    class: "text-[10px] text-fg-disabled tabular-nums",
                    title: "Showing last {visible.len()} of {all.len()} ring-buffer entries (full history via kangentic_devtools_engine_state)",
                    "{visible.len()}"
                    "/"
                    "{all.len()}"
                }
            }
            div { class: "space-y-1",
                for (index, entry) in visible.iter().enumerate() {
                    div {
                        key: "{entry.ts}-{index}",
                        class: "flex items-center gap-2 font-mono text-[11px] min-w-0",
                        span { class: "text-fg-disabled w-12 shrink-0 tabular-nums", {age_label(poll_now, entry.ts)} }
                        if entry.from == entry.to {
                            span {
                                class: "shrink-0 text-fg-disabled italic",
                                title: "Still in {entry.to.as_str()}",
                                {entry.to.as_str()}
                            }
                        } else {
                            span { class: "flex items-center gap-1 shrink-0",
                                ActivityChip { state: entry.from }
                                span { class: "text-fg-disabled", "→" }
                                ActivityChip { state: entry.to }
                            }
                        }
                        span {
                            class: "text-fg-faint truncate cursor-help",
                            title: trigger_explanation(&entry.trigger, entry.reason_kind),
                            {entry.trigger.clone()}
                        }
                        if let Some(delta) = entry.counter_delta.clone().filter(|delta| !delta.is_empty()) {
                            span {
                                class: "text-fg-disabled shrink-0 ml-auto",
                                title: "Counter changes during this step",
                                {delta}
                            }
                        }
                    }
                }
            }
        }
    }
}

fn age_label(now: f64, moment: Number) -> String {
    let seconds = ((now - moment.get()) / 1000.0).max(0.0);
    if seconds < 0.1 {
        "now".to_owned()
    } else {
        format!("-{}s", to_fixed(seconds, 1))
    }
}

fn known_trigger(trigger: &str) -> Option<&'static str> {
    Some(match trigger {
        "force-thinking" => {
            "PTY tracker / heartbeat recovery / external caller forced the session into thinking"
        }
        "force-idle" => {
            "PTY silence timeout / shutdown / external caller forced idle and reset all counters"
        }
        "interrupted" => "User pressed Esc - all counters reset and session forced to idle",
        "timer:stability" => {
            "The 400ms idle stability window expired and the queued idle commit fired"
        }
        "timer:stale-thinking" => {
            "The 180s stale-thinking watchdog forced idle (turn was active but no other counters held it)"
        }
        "timer:bg-shell-hatch" => {
            "The orphan-bg-shell escape hatch fired (only bg shells were holding thinking, no watcher-confirmed liveness). Shared trigger: 5 min once any shell is named, 30s while all are anonymous."
        }
        "event:bg-shells-adopted" => {
            "Watcher saw shell-like processes the hooks did not fire for and adopted them as anonymous bg shells"
        }
        "event:bg-shell-service:mcp" => {
            "The agent marked background shells as services through kangentic_mark_background_service, so they stopped holding the session"
        }
        _ => return None,
    })
}

#[must_use]
pub fn trigger_explanation(
    trigger: &str,
    reason_kind: ActivityStatsSnapshotRecentTransitionReasonKind,
) -> String {
    let hint = format!("Reason at commit: {}", reason_kind.as_str());
    if let Some(known) = known_trigger(trigger) {
        return format!("{known}. {hint}");
    }
    if trigger.starts_with("event:bg-shell-ended:") {
        return format!("Background shell ended. {hint}");
    }
    if let Some(detail) = trigger.strip_prefix("event:idle:") {
        let detail = detail.split(':').next().unwrap_or_default();
        return format!(
            "Idle event with detail \"{detail}\" - usually a permission prompt or PTY-driven idle. {hint}"
        );
    }
    if let Some(event) = trigger.strip_prefix("event:") {
        return format!("Hook event \"{event}\" was processed. {hint}");
    }
    if trigger.starts_with("timer:") {
        return format!("Engine timer fired. {hint}");
    }
    format!("Trigger: {trigger}. {hint}")
}

/// `HH:MM:SS` in a zone, of a time in milliseconds.
#[must_use]
pub fn format_hhmmss(moment: f64, zone: TimeZone) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in milliseconds is a whole number"
    )]
    let moment = Timestamp::from_millisecond(moment as i64).unwrap_or_default();
    zone.to_datetime(moment).strftime("%H:%M:%S").to_string()
}

#[component]
fn CapturedAt(poll_now: f64) -> Element {
    let zone = use_board_page().others.local_time().zone;
    rsx! {
        span {
            class: "font-mono text-[10px] text-fg-disabled tabular-nums shrink-0 ml-auto pr-1",
            title: "Wall-clock time at the most recent poll. Anchors the now-relative timestamps elsewhere in the overlay so a screenshot stays interpretable when shared.",
            {format_hhmmss(poll_now, zone)}
        }
    }
}

#[component]
fn StatusRow(snapshot: Shared<ActivityStatsSnapshot>) -> Element {
    let status = status_presentation(&snapshot);
    rsx! {
        div { class: "flex items-center gap-2 min-w-0",
            div { class: "inline-flex items-center gap-1.5 px-2 py-1 rounded-md text-[11px] font-medium {status.pill_class}",
                Icon { icon: status.icon, size: 12.0, class: "shrink-0 {status.icon_class}" }
                span { class: "truncate", {status.label} }
            }
            if let Some(age) = format_signal_age(snapshot.ms_since_last_signal) {
                span {
                    class: "text-[11px] font-mono text-fg-disabled tabular-nums truncate",
                    title: "Wall-clock time since the engine last received an activity-proving signal (events.jsonl, status.json heartbeat). Watchdog deadlines fire `lastSignalAt + thresholdMs`.",
                    {age}
                }
            }
            if let Some(age) = format_pty_age(snapshot.ms_since_pty_output) {
                span {
                    class: "text-[11px] font-mono text-fg-disabled tabular-nums truncate",
                    title: "Wall-clock time since the last PTY output chunk. The stuck-pending-tools watchdog uses the fresher of this and the signal age, so a streaming foreground tool is not force-idled.",
                    {age}
                }
            }
        }
    }
}

fn age(milliseconds: Number) -> String {
    let seconds = milliseconds.get() / 1000.0;
    if seconds < 1.0 {
        format!("{milliseconds}ms")
    } else if seconds < 60.0 {
        format!("{}s", to_fixed(seconds, 1))
    } else {
        format!("{}m", to_fixed(seconds / 60.0, 1))
    }
}

#[must_use]
pub fn format_signal_age(milliseconds: Option<Number>) -> Option<String> {
    Some(format!("{} since signal", age(milliseconds?)))
}

#[must_use]
pub fn format_pty_age(milliseconds: Option<Number>) -> Option<String> {
    Some(format!("{} since pty", age(milliseconds?)))
}

struct Status {
    icon: IconData,
    icon_class: &'static str,
    pill_class: &'static str,
    label: String,
}

fn status_presentation(snapshot: &ActivityStatsSnapshot) -> Status {
    let status = |icon, icon_class, pill_class, label: String| Status {
        icon,
        icon_class,
        pill_class,
        label,
    };
    match snapshot.activity {
        ActivityState::Permission => {
            return status(
                LOCK,
                "text-attention",
                "bg-attention/15 text-attention border border-attention/25",
                "Awaiting permission".to_owned(),
            );
        }
        ActivityState::Idle => {
            return status(
                MAIL,
                "text-fg-faint",
                "bg-fg-faint/10 text-fg-secondary border border-fg-faint/20",
                "Idle".to_owned(),
            );
        }
        ActivityState::Thinking => {}
    }
    let (icon, icon_class, label) = match &snapshot.reason {
        ActivityReason::Tool {
            pending_count,
            current_tool,
        } => {
            let label = match current_tool.as_ref().filter(|tool| !tool.is_empty()) {
                Some(tool) => format!("Thinking · running {tool}"),
                None => format!(
                    "Thinking · {pending_count} tool{} in flight",
                    plural(*pending_count)
                ),
            };
            (WRENCH, "text-blue-300", label)
        }
        ActivityReason::Subagent { depth } => (
            ORBIT,
            "text-purple-300",
            format!("Thinking · {depth} subagent{}", plural(*depth)),
        ),
        ActivityReason::BackgroundShell { count, ids } => {
            let ids = if ids.is_empty() {
                String::new()
            } else {
                format!(" ({})", ids.join(", "))
            };
            let label = format!("Thinking · {count} background shell{}{ids}", plural(*count));
            (TERMINAL, "text-emerald-300", label)
        }
        ActivityReason::TurnActive => (
            LOADER_CIRCLE,
            "text-active animate-spin",
            "Thinking · turn active".to_owned(),
        ),
        ActivityReason::Idle { .. } => (
            LOADER_CIRCLE,
            "text-active animate-spin",
            "Thinking".to_owned(),
        ),
        ActivityReason::Permission { .. } => (
            LOCK,
            "text-attention",
            "Thinking · awaiting permission".to_owned(),
        ),
    };
    status(
        icon,
        icon_class,
        "bg-active/15 text-active border border-active/25",
        label,
    )
}

#[component]
fn ActivityChip(state: ActivityState) -> Element {
    let class = match state {
        ActivityState::Thinking => "shrink-0 text-active",
        ActivityState::Permission => "shrink-0 text-attention",
        ActivityState::Idle => "shrink-0 text-fg-faint",
    };
    rsx! {
        span { class, {state.as_str()} }
    }
}

#[component]
fn CounterRow(label: &'static str, value: Number, #[props(into)] tooltip: String) -> Element {
    rsx! {
        div { class: "flex items-center justify-between gap-2", title: tooltip,
            span { class: "text-fg-faint truncate cursor-help", {label} }
            span {
                class: if value.get() > 0.0 {
                    "font-mono tabular-nums shrink-0 text-fg-primary font-medium"
                } else {
                    "font-mono tabular-nums shrink-0 text-fg-disabled"
                },
                "{value}"
            }
        }
    }
}

#[component]
fn FlagRow(label: &'static str, value: bool, tooltip: &'static str) -> Element {
    rsx! {
        div { class: "flex items-center justify-between gap-2", title: tooltip,
            span { class: "text-fg-faint truncate cursor-help", {label} }
            span {
                class: if value {
                    "font-mono tabular-nums shrink-0 text-attention font-medium"
                } else {
                    "font-mono tabular-nums shrink-0 text-fg-disabled"
                },
                if value { "yes" } else { "no" }
            }
        }
    }
}
