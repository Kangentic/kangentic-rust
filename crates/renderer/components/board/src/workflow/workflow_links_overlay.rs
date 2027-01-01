//! Draws the links of one card of a workflow over the board.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, WorkflowDetail, WorkflowTaskPlace};
use kangentic_ui_common::page::{self, ElementRef, Frame, Listener, SizeWatch, Timeout};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::BoardField;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;
use web_sys::{DomRect, Element as WebElement};

use crate::board_page::use_board_page;
use crate::browser_page::escape_selector;
use crate::first_cards::all_are_drawn;
use crate::motion::motion_reduced;
use crate::open::BoardOthers;
use crate::workflow::workflow_links_geometry::{
    ARROWHEAD_PATH, ARROWHEAD_STROKES, CardBox, LinkRequest, PORT_RADIUS, Port, arrowhead_length,
    link_paths, link_ports,
};

const LINE_WIDTH: f64 = 2.0;
const CLIP_ID: &str = "workflow-links-overlay-clip";
const FADE_MS: i32 = 160;
/// How long after a drop the lines go on following the card.
const DROP_SETTLE_MS: f64 = 300.0;

/// The color of a line and its arrowhead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Done,
    Pending,
    Dependent,
}

impl LineKind {
    const ALL: [Self; 3] = [Self::Done, Self::Pending, Self::Dependent];

    const fn color(self) -> &'static str {
        match self {
            Self::Done => "var(--color-active)",
            Self::Pending => "var(--color-fg-muted)",
            Self::Dependent => "var(--color-accent-fg)",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Pending => "pending",
            Self::Dependent => "dependent",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Segment {
    key: String,
    path: String,
    kind: LineKind,
}

/// Where lines may be drawn: below the headers of the columns.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ClipArea {
    top: f64,
    height: f64,
    width: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Lines {
    segments: Vec<Segment>,
    ports: Vec<Port>,
    clip: Option<ClipArea>,
}

/// What a card is linked with.
struct Relations {
    focus_id: String,
    detail: Shared<WorkflowDetail>,
    blockers: Vec<(String, bool)>,
    dependents: Vec<String>,
    /// The cards a link can start at.
    can_give: HashSet<String>,
    can_take: HashSet<String>,
}

/// Two are equal when they are the same card in the same read of its workflow.
impl PartialEq for Relations {
    fn eq(&self, other: &Self) -> bool {
        self.focus_id == other.focus_id && self.detail == other.detail
    }
}

impl Relations {
    fn new(focus_id: &str, detail: &Shared<WorkflowDetail>, others: &dyn BoardOthers) -> Self {
        let place_of: HashMap<&str, WorkflowTaskPlace> = detail
            .tasks
            .iter()
            .map(|task| (task.key.as_str(), task.place))
            .collect();
        let keys: Vec<String> = detail.tasks.iter().map(|task| task.key.clone()).collect();
        let drawn = others.transitive_reduction(&keys, &detail.links);
        let is_done = |key: &str| place_of.get(key) == Some(&WorkflowTaskPlace::Done);
        let blockers = drawn.iter().filter(|link| link.blocked_key == focus_id);
        let dependents = drawn.iter().filter(|link| link.blocker_key == focus_id);
        let blocks = detail.tasks.iter().filter(|task| others.can_block(task));
        let waits = detail.tasks.iter().filter(|task| others.can_wait(task));
        Self {
            focus_id: focus_id.to_owned(),
            detail: detail.clone(),
            blockers: blockers
                .map(|link| (link.blocker_key.clone(), is_done(&link.blocker_key)))
                .collect(),
            dependents: dependents.map(|link| link.blocked_key.clone()).collect(),
            can_give: blocks.map(|task| task.key.clone()).collect(),
            can_take: waits.map(|task| task.key.clone()).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Enter,
    Shown,
    Exit,
}

impl Phase {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Shown => "shown",
            Self::Exit => "exit",
        }
    }
}

/// What is on the screen, which goes on for a moment after the links were closed.
#[derive(Clone, PartialEq)]
struct Drawn {
    relations: Rc<Relations>,
    phase: Phase,
}

fn next_drawn(
    drawn: Option<Drawn>,
    relations: Option<&Rc<Relations>>,
    motion: bool,
) -> Option<Drawn> {
    match (drawn, relations) {
        (Some(drawn), Some(relations)) if drawn.relations == *relations => Some(drawn),
        (drawn, Some(relations)) => {
            let shown = drawn
                .map(|drawn| drawn.phase)
                .filter(|phase| *phase != Phase::Exit);
            let phase = if motion {
                shown.unwrap_or(Phase::Enter)
            } else {
                Phase::Shown
            };
            Some(Drawn {
                relations: Rc::clone(relations),
                phase,
            })
        }
        (Some(drawn), None) if drawn.phase != Phase::Exit => motion.then_some(Drawn {
            phase: Phase::Exit,
            ..drawn
        }),
        (drawn, None) => drawn,
    }
}

/// The edge of the card the links are of.
fn focus_style(drawn: &Drawn, motion: bool) -> String {
    let ease = if motion {
        format!(" transition: border-color {FADE_MS}ms ease-out;")
    } else {
        String::new()
    };
    let border = if drawn.phase == Phase::Shown {
        "border-color: var(--color-accent) !important;"
    } else {
        ""
    };
    let id = escape_selector(&drawn.relations.focus_id);
    format!("[data-board-lanes] [data-task-id=\"{id}\"] {{ {border}{ease} }}")
}

fn query(element: &WebElement, selector: &str) -> Option<WebElement> {
    element.query_selector(selector).ok().flatten()
}

fn box_of(card: &WebElement, origin: &DomRect) -> CardBox {
    let rect = card.get_bounding_client_rect();
    let title_row = query(card, "[data-card-title-row]").map(|row| row.get_bounding_client_rect());
    CardBox {
        left: rect.left() - origin.left(),
        right: rect.right() - origin.left(),
        top: rect.top() - origin.top(),
        height: rect.height(),
        port_y: title_row.map(|row| row.top() + row.height() / 2.0 - origin.top()),
    }
}

/// The lines as the cards stand now. `before` keeps its clip when the links or their card are gone.
fn measured(board: Option<&WebElement>, relations: Option<&Relations>, before: &Lines) -> Lines {
    let gone = || Lines {
        clip: before.clip,
        ..Lines::default()
    };
    let (Some(board), Some(relations)) = (board, relations) else {
        return gone();
    };
    let lanes = query(board, "[data-board-lanes]");
    let origin = board.get_bounding_client_rect();
    let card_box = |id: &str| {
        let selector = format!("[data-task-id=\"{}\"]", escape_selector(id));
        query(lanes.as_ref()?, &selector).map(|card| box_of(&card, &origin))
    };
    let focus_id = &relations.focus_id;
    let Some(focus_box) = card_box(focus_id) else {
        return gone();
    };
    let mut requests = Vec::new();
    let mut kinds = Vec::new();
    for (id, is_done) in &relations.blockers {
        let Some(from) = card_box(id) else {
            continue;
        };
        requests.push(LinkRequest {
            key: format!("in:{id}"),
            from_id: id.clone(),
            from,
            to_id: focus_id.clone(),
            to: focus_box,
        });
        kinds.push(if *is_done {
            LineKind::Done
        } else {
            LineKind::Pending
        });
    }
    for id in &relations.dependents {
        let Some(to) = card_box(id) else {
            continue;
        };
        requests.push(LinkRequest {
            key: format!("out:{id}"),
            from_id: focus_id.clone(),
            from: focus_box,
            to_id: id.clone(),
            to,
        });
        kinds.push(LineKind::Dependent);
    }
    let paths = link_paths(&requests, arrowhead_length(LINE_WIDTH));
    let segments = paths.into_iter().zip(kinds).map(|(line, kind)| Segment {
        key: line.key,
        path: line.path,
        kind,
    });
    let is_open = |port: &Port| {
        (port.outgoing && relations.can_give.contains(&port.card_id))
            || (port.incoming && relations.can_take.contains(&port.card_id))
    };
    let clip = lanes.as_ref().and_then(|lanes| {
        let list_top = query(lanes, "[data-swimlane-task-list]")?
            .get_bounding_client_rect()
            .top();
        Some(ClipArea {
            top: js::round(list_top - origin.top()),
            height: js::round(lanes.get_bounding_client_rect().bottom() - list_top),
            width: js::round(origin.width()),
        })
    });
    Lines {
        segments: segments.collect(),
        ports: link_ports(&requests).into_iter().filter(is_open).collect(),
        clip,
    }
}

/// Calls `run` before the next frame, once for however many times it is asked until then.
#[derive(Clone)]
struct OncePerFrame {
    waiting: Rc<RefCell<Option<Frame>>>,
    run: Rc<dyn Fn()>,
}

impl OncePerFrame {
    fn new(run: impl Fn() + 'static) -> Self {
        Self {
            waiting: Rc::default(),
            run: Rc::new(run),
        }
    }

    fn ask(&self) {
        if self.waiting.borrow().is_some() {
            return;
        }
        let frame = Frame::new({
            let (waiting, run) = (Rc::downgrade(&self.waiting), Rc::clone(&self.run));
            move || {
                let ran = waiting.upgrade().and_then(|waiting| waiting.take());
                run();
                drop(ran);
            }
        });
        self.waiting.replace(frame);
    }

    fn stop(&self) {
        drop(self.waiting.take());
    }
}

/// Measures on every frame until `until`, or until it is dropped.
fn follow(next: &Rc<RefCell<Option<Frame>>>, measure: Callback<()>, until: f64) {
    let weak = Rc::downgrade(next);
    let frame = Frame::new(move || {
        let Some(next) = weak.upgrade() else {
            return;
        };
        let ran = next.take();
        measure.call(());
        if page::now() < until {
            follow(&next, measure, until);
        }
        drop(ran);
    });
    next.replace(frame);
}

/// `board` is the root of the board, whose scrolling and presses it hears.
#[component]
pub fn WorkflowLinksOverlay(board: ElementRef, dragging: bool) -> Element {
    let page = use_board_page();
    let (focus, is_loading) = use_store(page.workflows.store(), |state| {
        let focus = state.link_focus.as_ref();
        let focus = focus.map(|focus| (focus.task_id.clone(), focus.detail.clone()));
        (focus, state.link_focus_loading)
    });
    let motion = !motion_reduced();

    // The original makes these once for each read of the workflow.
    let known = use_hook(|| Rc::new(RefCell::new(None::<Rc<Relations>>)));
    let relations = focus
        .filter(|(focus_id, _)| !focus_id.is_empty())
        .map(|focus| {
            let (focus_id, detail) = &focus;
            let is_known =
                |known: &Rc<Relations>| known.focus_id == *focus_id && known.detail == *detail;
            let same = known
                .borrow()
                .as_ref()
                .filter(|known| is_known(known))
                .cloned();
            same.unwrap_or_else(|| Rc::new(Relations::new(focus_id, detail, &*page.others)))
        });
    known.replace(relations.clone());

    // What is drawn follows from the links in the same drawing. Only a timer and an effect ask for another one.
    let shown = use_hook(|| Rc::new(RefCell::new(None::<Drawn>)));
    let redraw = use_hook(dioxus::core::schedule_update);
    let drawn = next_drawn(shown.take(), relations.as_ref(), motion);
    shown.replace(drawn.clone());
    let phase = drawn.as_ref().map(|drawn| drawn.phase);
    let drawn_relations = drawn.as_ref().map(|drawn| Rc::clone(&drawn.relations));

    use_effect_on(phase, {
        let (shown, redraw) = (Rc::clone(&shown), redraw.clone());
        move |phase| {
            let is_leaving = *phase == Some(Phase::Exit);
            let gone = move || {
                let is_over = shown
                    .borrow()
                    .as_ref()
                    .is_some_and(|drawn| drawn.phase == Phase::Exit);
                if is_over {
                    shown.replace(None);
                    redraw();
                }
            };
            is_leaving.then(|| Timeout::new(FADE_MS, gone))
        }
    });
    use_drop({
        let page = page.clone();
        move || page.workflows.clear_links()
    });

    let mut lines = use_signal(Lines::default);
    let measure = use_callback({
        let (board, relations) = (board.clone(), drawn_relations.clone());
        move |()| {
            let next = measured(board.get().as_ref(), relations.as_deref(), &lines.peek());
            if *lines.peek() != next {
                lines.set(next);
            }
        }
    });
    // A linked card can be one that a large board draws later.
    let is_whole = use_memo(all_are_drawn)();
    use_effect_on((drawn_relations.clone(), is_whole), move |_| {
        measure.call(())
    });
    // The first drawing is clear, and reading a size makes the page take it, so that the next one fades in.
    use_effect_on(phase, {
        let board = board.clone();
        move |phase| {
            if *phase != Some(Phase::Enter) {
                return;
            }
            if let Some(board) = board.get() {
                board.get_bounding_client_rect();
            }
            if let Some(drawn) = shown.borrow_mut().as_mut()
                && drawn.phase == Phase::Enter
            {
                drawn.phase = Phase::Shown;
            }
            redraw();
        }
    });

    use_effect_on((drawn_relations.clone(), is_whole), {
        let (page, board) = (page.clone(), board.clone());
        move |(relations, _)| {
            let board = board.get().filter(|_| relations.is_some())?;
            let window = page::window()?;
            let schedule = OncePerFrame::new(move || measure.call(()));
            let sizes = Rc::new(RefCell::new(None::<SizeWatch>));
            let observe = {
                let (sizes, schedule, board) = (Rc::clone(&sizes), schedule.clone(), board.clone());
                move || {
                    let schedule = schedule.clone();
                    let watch = SizeWatch::new(move || schedule.ask());
                    if let Some(watch) = &watch {
                        for card in page::all_in(&board, "[data-board-lanes] [data-task-id]") {
                            watch.watch(&card);
                        }
                    }
                    let _before = sizes.replace(watch);
                }
            };
            observe();
            let observe_again = OncePerFrame::new(observe);
            let ask = |schedule: &OncePerFrame| {
                let schedule = schedule.clone();
                move |_: web_sys::Event| schedule.ask()
            };
            let listeners = [
                Listener::capture(&board, "scroll", ask(&schedule)),
                Listener::bubble(&window, "resize", ask(&schedule)),
            ];
            let changes = page.board.store().subscribe({
                let (schedule, observe_again) = (schedule.clone(), observe_again.clone());
                move |_, changed| {
                    let moves_cards = |field: &BoardField| {
                        matches!(
                            field,
                            BoardField::Tasks | BoardField::Swimlanes | BoardField::ArchivedTasks
                        )
                    };
                    if changed.iter().any(moves_cards) {
                        observe_again.ask();
                        schedule.ask();
                    }
                }
            });
            Some(kangentic_ui_stores_board::Subscription::new(move || {
                drop((listeners, changes));
                sizes.replace(None);
                schedule.stop();
                observe_again.stop();
            }))
        }
    });

    // The dragged card takes its lines along, and so does the place it drops into.
    let followed_drag = use_hook(|| Rc::new(Cell::new(false)));
    use_effect_on((dragging, drawn_relations), move |(dragging, relations)| {
        relations.as_ref()?;
        if !dragging && !followed_drag.get() {
            return None;
        }
        followed_drag.set(*dragging);
        let until = if *dragging {
            f64::INFINITY
        } else {
            page::now() + DROP_SETTLE_MS
        };
        let next = Rc::default();
        follow(&next, measure, until);
        Some(next)
    });

    use_effect_on(relations.is_some() || is_loading, move |listens| {
        let board = board.get().filter(|_| *listens)?;
        let document = page::document()?;
        let presses = Listener::bubble(&board, "pointerdown", {
            let page = page.clone();
            move |event| {
                let target = event
                    .target()
                    .and_then(|target| target.dyn_into::<WebElement>().ok());
                let keeps = target.is_some_and(|target| {
                    let kept = "[data-task-id], button, a, input, [role=\"button\"]";
                    target.closest(kept).ok().flatten().is_some()
                });
                if !keeps {
                    page.workflows.clear_links();
                }
            }
        });
        let keys = Listener::bubble(&document, "keydown", move |event| {
            if !page::is_key(&event, "Escape") || event.default_prevented() {
                return;
            }
            let is_on_board = page::focused().is_none_or(|active| {
                let body = page::document().and_then(|document| document.body());
                body.is_some_and(|body| *body == active) || board.contains(Some(&active))
            });
            if is_on_board {
                page.workflows.clear_links();
            }
        });
        Some([presses, keys])
    });

    let Some(drawn) = drawn else {
        return VNode::empty();
    };
    let Lines {
        segments,
        ports,
        clip,
    } = lines();
    let clip = clip.map(|clip| {
        let text = |value| Number::new(value).to_string();
        (text(clip.top), text(clip.width), text(clip.height))
    });
    let opacity = if drawn.phase == Phase::Shown {
        "1"
    } else {
        "0"
    };
    rsx! {
        style { "data-testid": "workflow-links-style", {focus_style(&drawn, motion)} }
        svg {
            class: "workflow-links-overlay absolute inset-0 w-full h-full pointer-events-none z-[1] overflow-visible",
            "aria-hidden": "true",
            "data-testid": "workflow-links-overlay",
            "data-focus-task-id": drawn.relations.focus_id.clone(),
            "data-phase": drawn.phase.as_str(),
            style: if motion { "opacity: {opacity}; transition: opacity {FADE_MS}ms ease-out;" } else { "opacity: {opacity};" },
            defs {
                for kind in LineKind::ALL {
                    marker {
                        key: "{kind.name()}",
                        id: "workflow-link-{kind.name()}",
                        view_box: "0 0 10 10",
                        ref_x: "0",
                        ref_y: "5",
                        marker_width: "{ARROWHEAD_STROKES}",
                        marker_height: "{ARROWHEAD_STROKES}",
                        orient: "auto",
                        path { d: ARROWHEAD_PATH, fill: kind.color() }
                    }
                }
                if let Some((top, width, height)) = clip.clone() {
                    clipPath { id: CLIP_ID,
                        rect {
                            "data-testid": "workflow-links-clip",
                            x: "0",
                            y: top,
                            width,
                            height,
                        }
                    }
                }
            }
            g { clip_path: clip.is_some().then(|| format!("url(#{CLIP_ID})")),
                for segment in segments {
                    g {
                        key: "{segment.key}",
                        "data-testid": "workflow-link-line",
                        "data-link": segment.key.clone(),
                        path {
                            d: segment.path.clone(),
                            fill: "none",
                            stroke: "var(--color-surface)",
                            stroke_width: "6",
                            stroke_linecap: "round",
                            opacity: "0.85",
                        }
                        path {
                            d: segment.path.clone(),
                            class: "workflow-link-flow",
                            fill: "none",
                            stroke: segment.kind.color(),
                            stroke_width: "{LINE_WIDTH}",
                            stroke_linecap: "round",
                            marker_end: "url(#workflow-link-{segment.kind.name()})",
                        }
                    }
                }
                for port in ports {
                    circle {
                        key: "{port.key}",
                        "data-testid": "workflow-link-port",
                        "data-port": port.key.clone(),
                        cx: Number::new(port.x).to_string(),
                        cy: Number::new(port.y).to_string(),
                        r: "{PORT_RADIUS - 1.0}",
                        fill: "var(--color-surface)",
                        stroke: "var(--color-accent-fg)",
                        stroke_width: "2",
                    }
                }
            }
        }
    }
}
