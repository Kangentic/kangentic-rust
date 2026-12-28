//! The search over tasks, the backlog, conversations, session events and projects.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::pop_out;
use kangentic_artifact_viewer::bridge::messages::search::Everything;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, PopOutDescriptor, SearchHit, SearchHitConversationMatchKind, SearchHitKind,
    SearchRequest, SearchRequestMode, SearchRequestScope,
};
use kangentic_ui_backlog::asking::use_life;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlay_entry::use_register_open_overlay;
use kangentic_ui_common::overlay_phase::{OverlayVariant, use_overlay_phase};
use kangentic_ui_common::page::{self, Timeout, WebEvent, use_element_ref};
use kangentic_ui_common::tab_focus::PageTimers;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::as_sentence;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::search_as_typed::use_search_as_typed;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    ARCHIVE, BRAIN, CORNER_DOWN_LEFT, HISTORY, LOADER_CIRCLE, MESSAGE_SQUARE, SEARCH, SPARKLES,
    TERMINAL, X,
};
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_stores_board::window::ToastVariant;

use crate::app::{WorkflowsApp, use_workflows_app};
use crate::workflow_text::count;

/// How long the typing rests at most before it is searched. 0.74.0 always waits for it, and a failure is told no sooner.
const SEARCH_REST_MS: i32 = 200;

/// The groups, in the order they show in.
const KIND_ORDER: [SearchHitKind; 5] = [
    SearchHitKind::Project,
    SearchHitKind::Task,
    SearchHitKind::Backlog,
    SearchHitKind::Conversation,
    SearchHitKind::SessionEvent,
];

fn kind_label(kind: SearchHitKind) -> String {
    match kind {
        SearchHitKind::Project => t!("Projects"),
        SearchHitKind::Task => t!("Tasks"),
        SearchHitKind::Backlog => t!("Backlog"),
        SearchHitKind::Conversation => t!("Conversations"),
        SearchHitKind::SessionEvent => t!("Session events"),
    }
}

/// What every kind of hit has.
struct HitParts<'a> {
    kind: SearchHitKind,
    project_id: &'a str,
    snippet: &'a str,
    /// Where the match is in the snippet, in UTF-16 units.
    matched: [Number; 2],
}

fn parts_of(hit: &SearchHit) -> HitParts<'_> {
    macro_rules! parts {
        ($($variant:ident),*) => {
            match hit {
                $(SearchHit::$variant { project_id, snippet, match_start, match_end, .. } => HitParts {
                    kind: SearchHitKind::$variant,
                    project_id,
                    snippet,
                    matched: [*match_start, *match_end],
                },)*
            }
        };
    }
    parts!(Task, Backlog, SessionEvent, Project, Conversation)
}

#[derive(Clone, Copy, PartialEq)]
struct GroupHeading {
    /// The place of its first row in the whole list.
    index: usize,
    kind: SearchHitKind,
    count: usize,
}

/// The hits as they show: group by group, in one list.
#[derive(Default)]
struct Grouped {
    flat: Vec<Shared<SearchHit>>,
    headings: Vec<GroupHeading>,
}

impl Grouped {
    fn new(hits: Vec<SearchHit>) -> Self {
        let hits: Vec<Shared<SearchHit>> = hits.into_iter().map(Shared::new).collect();
        let mut grouped = Self::default();
        for kind in KIND_ORDER {
            let of_kind = hits.iter().filter(|hit| parts_of(hit).kind == kind);
            let index = grouped.flat.len();
            grouped.flat.extend(of_kind.cloned());
            let count = grouped.flat.len() - index;
            if count > 0 {
                grouped.headings.push(GroupHeading { index, kind, count });
            }
        }
        grouped
    }
}

/// What one search asks. `None` for the project means that none is open, and nothing is searched.
#[derive(Clone, PartialEq)]
struct SearchKey {
    query: String,
    scope: SearchRequestScope,
    project_id: String,
}

#[derive(Clone)]
struct Answered {
    key: SearchKey,
    hits: Shared<Grouped>,
}

/// Opens a project unless it is open already. Says whether it is open now.
async fn show_project(app: &WorkflowsApp, project_id: &str, is_elsewhere: bool) -> bool {
    !is_elsewhere || app.board.projects.open_project(project_id).await == OpenProjectOutcome::Opened
}

/// Opens a task's window. In another project that happens once the project is open.
async fn show_task(
    app: &WorkflowsApp,
    project_id: &str,
    task_id: &str,
    is_elsewhere: bool,
) -> bool {
    if !is_elsewhere {
        app.board.open_detail(task_id, false);
        return true;
    }
    let pending = |task_id: Option<String>| {
        app.board
            .sessions
            .set(|state| state.pending_open_task_id = task_id)
    };
    pending(Some(task_id.to_owned()));
    let is_open = show_project(app, project_id, true).await;
    if !is_open {
        pending(None);
    }
    is_open
}

async fn show_conversation(
    app: &WorkflowsApp,
    project_id: &str,
    session_id: &str,
    turn_uuid: Option<&str>,
    is_elsewhere: bool,
) -> bool {
    let sessions = &app.board.sessions;
    let turn_uuid = turn_uuid.map(str::to_owned);
    if !is_elsewhere {
        sessions.set(|state| state.scroll_to_turn_uuid = turn_uuid);
        let replica = &app.board.session_replica;
        replica.set_conversation_session_id(Some(session_id), None);
        return true;
    }
    sessions.set(|state| {
        state.pending_open_conversation = Some(session_id.to_owned());
        state.pending_scroll_to_turn_uuid = turn_uuid;
    });
    let is_open = show_project(app, project_id, true).await;
    if !is_open {
        sessions.set(|state| {
            state.pending_open_conversation = None;
            state.pending_scroll_to_turn_uuid = None;
        });
    }
    is_open
}

/// Goes to what was found. Gives `false` when its project did not open, and the palette stays.
async fn show_hit(app: WorkflowsApp, hit: Shared<SearchHit>) -> bool {
    let sessions = &app.board.sessions;
    let project_id = parts_of(&hit).project_id;
    let is_elsewhere = app.board.project_id().as_deref() != Some(project_id);
    let is_shown = match &*hit {
        SearchHit::Project { .. } => {
            show_project(&app, project_id, is_elsewhere).await;
            true
        }
        SearchHit::Task { task_id, .. } => {
            sessions.set(|state| state.pending_open_task_id = None);
            show_task(&app, project_id, task_id, is_elsewhere).await
        }
        SearchHit::SessionEvent {
            task_id, event_key, ..
        } => {
            sessions.set(|state| state.scroll_to_event_key = Some(event_key.clone()));
            let is_shown = show_task(&app, project_id, task_id, is_elsewhere).await;
            if !is_shown {
                sessions.set(|state| state.scroll_to_event_key = None);
            }
            is_shown
        }
        SearchHit::Conversation {
            task_id: Some(task_id),
            session_active: true,
            ..
        } => show_task(&app, project_id, task_id, is_elsewhere).await,
        SearchHit::Conversation {
            session_id,
            turn_uuid,
            ..
        } => {
            show_conversation(
                &app,
                project_id,
                session_id,
                turn_uuid.as_deref(),
                is_elsewhere,
            )
            .await
        }
        SearchHit::Backlog { backlog_id, .. } => {
            let is_open = show_project(&app, project_id, is_elsewhere).await;
            if is_open {
                app.board.board.set_active_view(BoardView::Backlog);
                let backlog_id = Some(backlog_id.clone());
                app.board
                    .backlog
                    .set(|state| state.scroll_to_backlog_id = backlog_id);
            }
            is_open
        }
    };
    if is_shown {
        app.updater.set(|state| state.close_page());
    }
    is_shown
}

fn tell_search_failed(app: &WorkflowsApp, error: &CaughtError) {
    let message = as_sentence(rejection_message(error));
    let toast = NewToast::timed(ToastVariant::Error, t!("Search failed"), message);
    app.board.toasts.add_toast(toast);
}

/// The hits of the last answer, and whether another one is on its way.
fn use_search(key: Option<SearchKey>, selected: Signal<usize>) -> (Shared<Grouped>, bool) {
    let app = use_workflows_app();
    let nothing = use_hook(Shared::<Grouped>::default);
    let answered = use_signal(|| None::<Answered>);
    let failed = use_signal(|| None::<(SearchKey, CaughtError)>);
    use_search_as_typed(
        key.clone(),
        SEARCH_REST_MS.into(),
        || Rc::new(PageTimers::default()),
        {
            let app = app.clone();
            move |key: &SearchKey| {
                // A failure belongs to the question before, also when this one is for the same text.
                let mut failed = failed;
                if failed.peek().is_some() {
                    failed.set(None);
                }
                Box::pin(app.board.ask(Everything {
                    input: SearchRequest {
                        query: key.query.clone(),
                        scope: key.scope,
                        current_project_id: key.project_id.clone(),
                        mode: Some(SearchRequestMode::Keyword),
                    },
                }))
            }
        },
        move |key: SearchKey, hits: Result<Vec<SearchHit>, CaughtError>| {
            let (mut selected, mut answered, mut failed) = (selected, answered, failed);
            let hits = match hits {
                Ok(hits) => {
                    // The same text can be asked again, and somebody may have gone down the list by then.
                    let is_new = answered
                        .peek()
                        .as_ref()
                        .is_none_or(|answered| answered.key != key);
                    if is_new {
                        selected.set(0);
                    }
                    hits
                }
                Err(error) => {
                    failed.set(Some((key.clone(), error)));
                    Vec::new()
                }
            };
            let hits = Shared::new(Grouped::new(hits));
            answered.set(Some(Answered { key, hits }));
        },
    );
    // Each key asks, so a failure is told once the typing rests, and not once for each key.
    let failure = failed().filter(|(asked, _)| key.as_ref() == Some(asked));
    let screens = use_hook(Screens::here);
    use_effect_on(failure, move |failure| {
        let (_, error) = failure.clone()?;
        Timeout::new(SEARCH_REST_MS, move || {
            let _screens = screens.enter();
            tell_search_failed(&app, &error);
        })
    });
    if key.is_none() {
        return (nothing, false);
    }
    let answered = answered();
    let is_searching = answered.as_ref().map(|answered| &answered.key) != key.as_ref();
    (
        answered.map_or(nothing, |answered| answered.hits),
        is_searching,
    )
}

#[component]
pub fn SearchPalette(onclose: EventHandler<()>) -> Element {
    let app = use_workflows_app();
    let overlay = use_overlay_phase(OverlayVariant::CommandBar, false, move || onclose.call(()));
    use_register_open_overlay(true);
    let mut query = use_signal(String::new);
    let mut scope = use_signal(|| SearchRequestScope::Current);
    let mut selected = use_signal(|| 0_usize);
    let is_graph_out = use_store(app.board.pop_outs.store(), |state| {
        state.is_open(&PopOutDescriptor::KnowledgeGraph {})
    });
    let project_id = use_store(app.board.projects.store(), |state| {
        state
            .current_project
            .as_ref()
            .map(|project| project.id.clone())
    });
    let input = use_element_ref();
    use_effect_on((), {
        let input = input.clone();
        move |()| {
            if let Some(input) = input.get() {
                page::focus(&input);
            }
        }
    });

    let question = js::trim(&query.read()).to_owned();
    let key = project_id
        .clone()
        .filter(|project_id| !question.is_empty() && !project_id.is_empty())
        .map(|project_id| SearchKey {
            query: question.clone(),
            scope: scope(),
            project_id,
        });
    let (grouped, is_searching) = use_search(key, selected);

    let life = use_life();
    let activate = use_callback({
        let app = app.clone();
        move |hit: Shared<SearchHit>| {
            let showing = app.board.start(show_hit(app.clone(), hit));
            let life = life.clone();
            Screens::here().spawn(async move {
                if showing.await && !life.is_over() {
                    overlay.request_close();
                }
            });
        }
    });

    let has_query = !question.is_empty();
    let ask_row = grouped.flat.len();
    let row_count = ask_row + usize::from(has_query);
    let drawn_at = app.board.others.local_time().now;
    let ask_graph = use_callback({
        let question = question.clone();
        move |()| {
            if question.is_empty() {
                return;
            }
            if is_graph_out {
                drop(app.board.ask(pop_out::Focus {
                    descriptor: PopOutDescriptor::KnowledgeGraph {},
                }));
            } else {
                app.graph.ask_in_graph(&question, project_id.as_deref());
            }
            overlay.request_close();
        }
    });

    let on_key = {
        let grouped = grouped.clone();
        move |event: KeyboardEvent| match event.key() {
            Key::Escape => {
                event.prevent_default();
                page::stop(&event);
                overlay.request_close();
            }
            Key::ArrowDown => {
                event.prevent_default();
                let next = (selected() + 1).min(row_count.saturating_sub(1));
                selected.set(next);
            }
            Key::ArrowUp => {
                event.prevent_default();
                let next = selected().saturating_sub(1);
                selected.set(next);
            }
            Key::Enter => {
                event.prevent_default();
                let row = selected();
                if has_query && row == ask_row {
                    ask_graph.call(());
                } else if let Some(hit) = grouped.flat.get(row) {
                    activate.call(hit.clone());
                }
            }
            _ => {}
        }
    };

    let list = use_element_ref();
    use_effect_on((selected(), grouped.clone()), {
        let list = list.clone();
        move |(row, _)| {
            let list = list.get();
            let row = list.and_then(|list| {
                list.query_selector(&format!("[data-row-index=\"{row}\"]"))
                    .ok()?
            });
            if let Some(row) = row {
                page::scroll_to_nearest(&row);
            }
        }
    });

    let has_results = !grouped.flat.is_empty();
    let backdrop = use_element_ref();
    let is_backdrop = {
        let backdrop = backdrop.clone();
        move |event: &MouseEvent| {
            let target = event.web().and_then(|event| page::target_node(&event));
            target.is_some() && target == backdrop.get().map(Into::into)
        }
    };
    let is_press_beside = use_hook(|| Rc::new(Cell::new(false)));
    let press = {
        let (is_press_beside, is_backdrop) = (Rc::clone(&is_press_beside), is_backdrop.clone());
        move |event: MouseEvent| is_press_beside.set(is_backdrop(&event))
    };
    let release = move |event: MouseEvent| {
        if is_press_beside.replace(false) && is_backdrop(&event) {
            overlay.request_close();
        }
    };
    let card = use_element_ref();
    let animated = card.clone();
    let (backdrop_animation, card_animation) = (overlay.backdrop_class(), overlay.content_class());
    let onhover = use_callback(move |row: usize| {
        if *selected.peek() != row {
            selected.set(row);
        }
    });
    rsx! {
        div {
            onmounted: move |event| backdrop.keep(&event),
            class: "fixed inset-0 bg-black/60 z-50 {backdrop_animation}",
            onmousedown: press,
            onmouseup: release,
            onkeydown: on_key,
            "data-testid": "search-palette",
            div {
                onmounted: move |event| card.keep(&event),
                class: "absolute top-20 left-1/2 -translate-x-1/2 w-[70%] max-w-3xl {card_animation}",
                onanimationend: move |event| overlay.animation_ended(&event, &animated),
                onmousedown: move |event| page::stop(&event),
                "data-testid": "search-palette-card",
                div { class: "bg-surface-raised border border-edge rounded-lg shadow-2xl overflow-hidden flex flex-col",
                    div { class: "flex items-center gap-2 px-3 py-2 border-b border-edge",
                        Icon { icon: SEARCH, size: 16.0, class: "flex-shrink-0 text-fg-disabled" }
                        input {
                            onmounted: move |event| input.keep(&event),
                            "data-testid": "search-palette-input",
                            r#type: "text",
                            value: "{query}",
                            oninput: move |event| query.set(event.value()),
                            placeholder: t!("Search tasks, backlog, conversations, session events, projects..."),
                            class: "flex-1 min-w-0 bg-transparent text-sm text-fg placeholder-fg-muted outline-none",
                        }
                        // Only beside results that are already here. With none, the list says it.
                        if is_searching && has_results {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "text-fg-muted animate-spin flex-shrink-0" }
                        }
                        ScopeToggle { scope: scope(), onchange: move |next| scope.set(next) }
                        button {
                            r#type: "button",
                            onclick: move |_| overlay.request_close(),
                            class: "p-1 text-fg-muted hover:text-fg transition-colors rounded hover:bg-surface-hover/60",
                            "aria-label": t!("Close search"),
                            "data-testid": "search-palette-close",
                            Icon { icon: X, size: 14.0 }
                        }
                    }
                    div {
                        onmounted: move |event| list.keep(&event),
                        class: "max-h-[60vh] overflow-y-auto",
                        if !has_query {
                            EmptyState {}
                        } else if has_results {
                            ul { class: "py-1", "data-testid": "search-palette-results",
                                for heading in grouped.headings.iter().copied() {
                                    RenderGroup {
                                        key: "{heading.kind.as_str()}",
                                        heading,
                                        grouped: grouped.clone(),
                                        selected: selected(),
                                        onhover,
                                        onactivate: activate,
                                        drawn_at,
                                    }
                                }
                            }
                        } else if is_searching {
                            div {
                                class: "flex items-center justify-center gap-2 px-4 py-6 text-sm text-fg-muted",
                                "data-testid": "search-searching",
                                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin flex-shrink-0" }
                                {t!("Searching...")}
                            }
                        } else {
                            div {
                                class: "px-4 py-6 text-sm text-fg-muted text-center",
                                "data-testid": "search-no-matches",
                                if scope() == SearchRequestScope::All {
                                    {t!("No keyword matches in any project.")}
                                } else {
                                    {t!("No keyword matches in this project.")}
                                }
                            }
                        }
                        if has_query {
                            AskRow {
                                question,
                                row: ask_row,
                                is_selected: selected() == ask_row,
                                onhover,
                                onask: ask_graph,
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What is inside an element of a translation. As in the original, a tag somebody typed is gone.
fn text_inside(inside: Vec<Piece>) -> String {
    let texts = inside.into_iter().map(|piece| match piece {
        Piece::Text(text) => text,
        Piece::Element { inside, .. } => text_inside(inside),
    });
    texts.collect()
}

#[component]
fn AskRow(
    question: String,
    row: usize,
    is_selected: bool,
    onhover: Callback<usize>,
    onask: Callback<()>,
) -> Element {
    let fill = if is_selected {
        "bg-surface-hover"
    } else {
        "hover:bg-surface-hover/60"
    };
    let label = t!(
        "Ask the Knowledge Graph: <0>\"{question}\"</0>",
        question = question
    );
    rsx! {
        button {
            r#type: "button",
            "data-row-index": "{row}",
            "data-testid": "search-palette-ask",
            "aria-selected": "{is_selected}",
            onmouseenter: move |_| onhover.call(row),
            onclick: move |_| onask.call(()),
            class: "flex w-full items-center gap-2.5 border-t border-edge px-3 py-2.5 text-left transition-colors {fill}",
            Icon { icon: BRAIN, size: 16.0, class: "flex-shrink-0 text-accent", "aria-hidden": "true" }
            span { class: "min-w-0 flex-1 truncate text-sm text-fg",
                for piece in pieces(&label) {
                    match piece {
                        Piece::Text(text) => rsx! {
                            {text}
                        },
                        Piece::Element { inside, .. } => rsx! {
                            span { class: "text-fg-secondary", {text_inside(inside)} }
                        },
                    }
                }
            }
            if is_selected {
                span { class: "flex flex-shrink-0 items-center gap-1 text-xs text-fg-muted",
                    Icon { icon: CORNER_DOWN_LEFT, size: 12.0, "aria-hidden": "true" }
                    // The name of the key, which the original does not translate.
                    "Enter"
                }
            }
        }
    }
}

#[component]
fn RenderGroup(
    heading: GroupHeading,
    grouped: Shared<Grouped>,
    selected: usize,
    onhover: Callback<usize>,
    onactivate: Callback<Shared<SearchHit>>,
    /// When the palette was drawn. The original draws every row with it, so "5m ago" moves on then.
    drawn_at: f64,
) -> Element {
    let app = use_workflows_app();
    let time = LocalTime {
        now: drawn_at,
        ..app.board.others.local_time()
    };
    let rows = grouped
        .flat
        .iter()
        .enumerate()
        .skip(heading.index)
        .take(heading.count);
    rsx! {
        li { class: "px-3 pt-2 pb-1 text-[11px] font-semibold uppercase tracking-wider text-fg-disabled",
            {kind_label(heading.kind)}
            span { class: "ml-2 text-fg-disabled normal-case font-normal", "{heading.count}" }
        }
        for (row , hit) in rows {
            ResultRow {
                key: "{row}",
                hit: hit.clone(),
                ago: how_long_ago(hit, &time),
                row,
                is_selected: row == selected,
                onhover,
                onactivate,
            }
        }
    }
}

#[component]
fn ScopeToggle(scope: SearchRequestScope, onchange: EventHandler<SearchRequestScope>) -> Element {
    rsx! {
        div { class: "flex items-center gap-0.5 rounded-md bg-surface-hover/50 p-0.5 flex-shrink-0",
            ScopeButton {
                label: t!("This project"),
                active: scope == SearchRequestScope::Current,
                onclick: move |()| onchange.call(SearchRequestScope::Current),
            }
            ScopeButton {
                label: t!("All projects"),
                active: scope == SearchRequestScope::All,
                onclick: move |()| onchange.call(SearchRequestScope::All),
            }
        }
    }
}

#[component]
fn ScopeButton(label: String, active: bool, onclick: EventHandler<()>) -> Element {
    let look = if active {
        "bg-surface-raised text-fg shadow-sm"
    } else {
        "text-fg-muted hover:text-fg"
    };
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onclick.call(()),
            class: "px-2 py-0.5 text-xs rounded transition-colors {look}",
            {label}
        }
    }
}

#[component]
fn EmptyState() -> Element {
    rsx! {
        div { class: "px-4 py-8 text-sm text-fg-muted text-center space-y-1",
            div {
                {t!("Search across tasks, backlog, conversations, session events, and projects.")}
            }
            div { class: "text-xs text-fg-disabled",
                {t!("Type to find by title, description, or tool call.")}
            }
        }
    }
}

/// The snippet before the match, the match, and the rest. `None` when no place is marked.
fn split_at_match<'a>(parts: &HitParts<'a>) -> Option<[&'a str; 3]> {
    let [start, end] = parts.matched.map(Number::get);
    if end <= start {
        return None;
    }
    let before = js::first_units(parts.snippet, start as usize);
    let up_to_end = js::first_units(parts.snippet, end as usize);
    let matched = up_to_end.get(before.len()..).unwrap_or_default();
    let after = parts.snippet.get(up_to_end.len()..).unwrap_or_default();
    Some([before, matched, after])
}

/// How long ago a hit was said or done. The other kinds show no time.
fn how_long_ago(hit: &SearchHit, time: &LocalTime) -> Option<String> {
    match hit {
        SearchHit::SessionEvent { event_ts, .. } => Some(time.format_relative_time(*event_ts)),
        SearchHit::Conversation { turn_ts, .. } => {
            turn_ts.map(|time_ms| time.format_relative_time(time_ms))
        }
        _ => None,
    }
}

#[component]
fn ResultRow(
    hit: Shared<SearchHit>,
    /// From [`how_long_ago`].
    ago: Option<String>,
    row: usize,
    is_selected: bool,
    onhover: Callback<usize>,
    onactivate: Callback<Shared<SearchHit>>,
) -> Element {
    let parts = parts_of(&hit);
    let fill = if is_selected {
        "bg-surface-hover"
    } else {
        "hover:bg-surface-hover/60"
    };
    let chosen = hit.clone();
    rsx! {
        li {
            button {
                r#type: "button",
                "data-row-index": "{row}",
                "data-testid": "search-palette-result",
                "data-result-kind": parts.kind.as_str(),
                onclick: move |_| onactivate.call(chosen.clone()),
                onmouseenter: move |_| onhover.call(row),
                class: "w-full text-left px-3 py-2 flex flex-col gap-1 transition-colors {fill}",
                ResultRowHeader { hit: hit.clone(), ago }
                div { class: "text-xs text-fg-muted truncate",
                    if let Some([before, matched, after]) = split_at_match(&parts) {
                        span { "{before}" }
                        mark { class: "bg-amber-400/30 text-fg rounded px-0.5", "{matched}" }
                        span { "{after}" }
                    } else {
                        span { "{parts.snippet}" }
                    }
                }
            }
        }
    }
}

/// Who said it, when that was not the agent.
fn turn_kind_badge(turn_kind: &str) -> Option<String> {
    match turn_kind {
        "user" => Some(t!("You")),
        "tool_result" => Some(t!("Tool")),
        "system" => Some(t!("System")),
        _ => None,
    }
}

#[component]
fn ResultRowHeader(hit: Shared<SearchHit>, ago: Option<String>) -> Element {
    match &*hit {
        SearchHit::Task {
            project_name,
            display_id,
            task_title,
            archived,
            ..
        } => rsx! {
            div { class: "flex items-center gap-2 text-xs",
                span { class: "text-fg-muted", "{project_name}" }
                span { class: "text-fg-disabled", "/" }
                span { class: "text-fg-disabled tabular-nums",
                    "#"
                    "{display_id}"
                }
                span { class: "text-fg truncate", "{task_title}" }
                if *archived {
                    span { class: "ml-1 inline-flex items-center gap-1 text-[11px] text-fg-disabled",
                        Icon { icon: ARCHIVE, size: 10.0 }
                        " "
                        {t!("archived")}
                    }
                }
            }
        },
        SearchHit::Backlog {
            project_name,
            backlog_title,
            ..
        } => rsx! {
            div { class: "flex items-center gap-2 text-xs",
                span { class: "text-fg-muted", "{project_name}" }
                span { class: "text-fg-disabled", "/" }
                span { class: "text-fg-disabled", {t!("Backlog")} }
                span { class: "text-fg truncate", "{backlog_title}" }
            }
        },
        SearchHit::SessionEvent {
            project_name,
            task_title,
            ..
        } => rsx! {
            div { class: "flex items-center gap-2 text-xs",
                span { class: "text-fg-muted", "{project_name}" }
                span { class: "text-fg-disabled", "/" }
                span { class: "text-fg truncate", "{task_title}" }
                span { class: "ml-auto text-fg-disabled tabular-nums whitespace-nowrap",
                    {ago}
                }
            }
        },
        SearchHit::Conversation {
            task_id,
            task_title,
            turn_kind,
            match_kind,
            session_active,
            match_count,
            ..
        } => {
            let match_count = count(*match_count);
            let turn_badge = turn_kind_badge(turn_kind);
            rsx! {
                div { class: "flex items-center gap-2 text-xs",
                    Icon { icon: MESSAGE_SQUARE, size: 12.0, class: "flex-shrink-0 text-fg-muted" }
                    span { class: "text-fg truncate", "{task_title}" }
                    if *match_kind == SearchHitConversationMatchKind::Semantic {
                        MeaningMark {}
                    }
                    if let Some(turn_badge) = turn_badge {
                        span { class: "ml-1 flex-shrink-0 text-[11px] text-fg-muted bg-surface-hover/60 rounded px-1.5 py-0.5",
                            {turn_badge}
                        }
                    }
                    if match_count > 1 {
                        span { class: "flex-shrink-0 text-[11px] text-fg-muted whitespace-nowrap",
                            {
                                t!(
                                    "{matchCount, plural, one {# match} other {# matches}}",
                                    matchCount = match_count
                                )
                            }
                        }
                    }
                    ConversationChip { opens_terminal: *session_active && task_id.is_some() }
                    if let Some(ago) = ago {
                        span { class: "ml-auto text-fg-muted tabular-nums whitespace-nowrap", {ago} }
                    }
                }
            }
        }
        SearchHit::Project {
            project_name,
            project_path,
            ..
        } => rsx! {
            div { class: "flex items-center gap-2 text-xs",
                span { class: "text-fg truncate", "{project_name}" }
                span { class: "ml-auto text-fg-disabled truncate", "{project_path}" }
            }
        },
    }
}

/// On a conversation that was found by what it means, with none of the words in it.
#[component]
fn MeaningMark() -> Element {
    rsx! {
        Tooltip {
            label: t!("Matched by meaning"),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "flex-shrink-0 inline-flex text-accent",
                    "aria-label": t!("Matched by meaning"),
                    ..tip,
                    Icon { icon: SPARKLES, size: 12.0 }
                }
            },
        }
    }
}

/// Where a conversation opens: in the terminal of an agent that runs, or as it was.
#[component]
fn ConversationChip(opens_terminal: bool) -> Element {
    if opens_terminal {
        return rsx! {
            Tooltip {
                label: t!("Opens the active terminal"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "ml-1 flex-shrink-0 inline-flex items-center gap-1 text-[11px] rounded px-1.5 py-0.5",
                        style: "color: var(--kng-active); background-color: color-mix(in srgb, var(--kng-active) 14%, transparent);",
                        ..tip,
                        Icon { icon: TERMINAL, size: 10.0 }
                        " "
                        {t!("Terminal")}
                    }
                },
            }
        };
    }
    rsx! {
        Tooltip {
            label: t!("Opens the conversation history"),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: "ml-1 flex-shrink-0 inline-flex items-center gap-1 text-[11px] text-fg-secondary bg-surface-hover rounded px-1.5 py-0.5",
                    ..tip,
                    Icon { icon: HISTORY, size: 10.0 }
                    " "
                    {t!("History")}
                }
            },
        }
    }
}
