//! The Browser pane of a task or a Command Terminal: its address bar, its page, and the note under it.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_domain::browser::browser_partition_for_owner;
use kangentic_shared_types::BrowserPaneVisibility;
use kangentic_ui_common::page::{WebEvent, mounted};
use kangentic_ui_hooks::agents::use_agent_drive_veil::use_agent_drive_veil;
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::input::{InputEvent, InputTarget};
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{
    Life, SESSIONS, use_effect_after_children, use_effect_on, use_shown,
};
use kangentic_ui_stores_board::sessions::BrowserNavigateRequest;
use kangentic_window_api::messages::browser::EnsureJar;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::annotations::annotation_bar::read_bar_corner;
use crate::annotations::annotation_composer::{
    AnnotationCalls, AnnotationComposer, ITEM_LISTS, annotation_rows_max_height,
};
use crate::annotations::annotation_model::{MAX_ANNOTATIONS, can_start_next, can_undo_last_mark};
use crate::annotations::use_browser_annotations::{
    Annotations, AnnotationsInput, AnnotationsState, use_browser_annotations,
};
use crate::app::{BrowserApp, use_browser_app};
use crate::browser_empty_state::BrowserEmptyState;
use crate::page_cover::CoverState;
use crate::page_parts::goes_into;
use crate::page_place::{PagePictureView, PlaceInput, PlacedPage, use_page_place};
use crate::pane::{Pane, PaneElements, PaneIdentity, PaneStart, PaneState};
use crate::pane_view::{agent_layers, ink, page_covers, single_note, toolbar};
use crate::use_browser_url::{BrowserUrls, PaneOwner, use_browser_url};
use crate::use_drawing_overlay::{DrawingOverlay, PageOverlay, use_drawing_overlay};
use crate::webview_element::WebviewBox;
use crate::webview_types::{Webview, WebviewSetup};

/// The longest a pane waits for the project's sign-ins to reach its cookie jar.
const JAR_SYNC_LIMIT_MS: f64 = 3000.0;

type NavigateRequest = Option<Shared<BrowserNavigateRequest>>;

#[component]
pub fn BrowserPane(
    session_id: String,
    /// The task, or the owner key of a Command Terminal.
    task_id: String,
    /// Where the agent works.
    cwd: String,
    /// The project of the task.
    project_id: Option<String>,
    /// Where the pane is on the screen, which an agent asks for.
    #[props(default = BrowserPaneVisibility::Showing)]
    visibility: BrowserPaneVisibility,
) -> Element {
    let app = use_browser_app();
    // A pane keeps the project it came with. While the open project changes, its host names the new one for a moment.
    let mut pinned = use_hook(|| CopyValue::new(project_id.clone()));
    if pinned.peek().is_none() && project_id.is_some() {
        pinned.set(project_id.clone());
    }
    let owner = PaneOwner {
        task_id,
        project_id: pinned.cloned(),
    };
    // Moves when an agent opened the pane and with it saved an address, which this pane then reads.
    let refresh_token = use_shown(&SESSIONS, owner.task_id.clone(), |sessions, task_id| {
        let tokens = &sessions.browser_url_refresh_tokens;
        tokens.get(task_id).copied().unwrap_or(0)
    });
    let (urls, url_state) = use_browser_url(&app, &owner, refresh_token);
    let effective_url = url_state
        .resolved()
        .effective_url
        .filter(|url| !url.is_empty());

    let request = use_shown(&SESSIONS, owner.task_id.clone(), |sessions, task_id| {
        sessions.browser_navigate_requests.get(task_id).cloned()
    });
    // A link the user clicked in the terminal while the pane has no page. It opens as an address typed here does.
    use_effect_after_children(
        (
            url_state.loading,
            effective_url.clone(),
            request.clone(),
            urls.clone(),
            owner.task_id.clone(),
        ),
        {
            let app = app.clone();
            move |(is_loading, effective_url, request, urls, task_id)| {
                let Some(request) = request else {
                    return;
                };
                if *is_loading || effective_url.is_some() {
                    return;
                }
                urls.record_navigation(&request.url);
                clear_request(&app, task_id, request);
            }
        },
    );
    let is_jar_synced = use_jar_sync(&app, &owner);

    if url_state.loading {
        return waiting("browser-pane-loading");
    }
    let Some(effective_url) = effective_url else {
        return rsx! {
            BrowserEmptyState { onsubmit: move |url: String| urls.record_navigation(&url) }
        };
    };
    // Only before the page opens. An open one stays.
    if !is_jar_synced {
        return waiting("browser-pane-jar-syncing");
    }
    rsx! {
        BrowserPaneActive {
            identity: PaneIdentity {
                session_id,
                task_id: owner.task_id,
                cwd,
                project_id: owner.project_id,
                visibility,
            },
            effective_url,
            request,
            project_default: url_state.project_default,
            urls,
        }
    }
}

fn clear_request(app: &BrowserApp, task_id: &str, request: &BrowserNavigateRequest) {
    let id = request.id;
    app.sessions
        .set(|sessions| sessions.clear_browser_navigate(task_id, id));
}

/// Whether the task's cookie jar has the project's sign-ins, or had its time to get them. Once yes, always yes.
fn use_jar_sync(app: &BrowserApp, owner: &PaneOwner) -> bool {
    let synced = use_hook(Live::<bool>::default);
    let is_synced = use_live(&synced);
    let app = app.clone();
    use_effect_after_children(owner.clone(), move |owner| {
        let life = Life::default();
        let late = synced.clone();
        life.keep(app.later(JAR_SYNC_LIMIT_MS, move || {
            late.set(|synced| synced.0 = true);
        }));
        let answer = app.ask(EnsureJar {
            task_id: owner.task_id.clone(),
            project_id: owner.project_id.clone(),
        });
        let still = life.clone();
        drop(app.start(async move {
            // The main process reports its own failures, and the page then opens without the sign-ins.
            drop(answer.await);
            if !still.is_over() {
                synced.set(|synced| synced.0 = true);
            }
        }));
        life.end_on_drop()
    });
    is_synced
}

fn waiting(test_id: &str) -> Element {
    rsx! {
        div {
            class: "flex items-center justify-center h-full bg-surface",
            "data-testid": test_id,
            Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin text-fg-muted" }
        }
    }
}

/// Ends the page when the pane goes.
struct OpenWebview(Rc<dyn Webview>);

impl Drop for OpenWebview {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The pane on a page. It opens one page and keeps it, whatever it is given later.
#[component]
fn BrowserPaneActive(
    identity: PaneIdentity,
    effective_url: String,
    /// A link the user clicked in the terminal, which waits to load.
    request: NavigateRequest,
    project_default: Option<String>,
    urls: BrowserUrls,
) -> Element {
    let app = use_browser_app();
    // A link that was clicked while the pane was closed is its first page.
    let first_url = use_hook(|| {
        let requested = request.as_ref().map(|request| request.url.clone());
        requested.unwrap_or(effective_url)
    });
    let first_request = use_hook(|| request.as_ref().map(|request| request.id));
    let partition = use_hook(|| {
        browser_partition_for_owner(identity.project_id.as_deref(), Some(&identity.task_id))
    });
    let page = use_hook(|| {
        Rc::new(OpenWebview(
            app.webviews.open(WebviewSetup {
                src: first_url.clone(),
                partition: partition.clone(),
                allows_popups: true,
                plugins: false,
                owner: identity
                    .project_id
                    .clone()
                    .map(|project_id| (project_id, identity.task_id.clone())),
                loads_src: first_request.is_some(),
            }),
        ))
    });
    let pane = use_hook(|| {
        let start = PaneStart {
            identity: identity.clone(),
            urls,
            elements: PaneElements::default(),
            first_url: first_url.clone(),
            bar_corner: read_bar_corner(identity.project_id.as_deref()),
        };
        Pane::new(app.clone(), Rc::clone(&page.0), start)
    });
    pane.identify(identity.clone());
    let state = use_live(pane.state());
    let veil = use_agent_drive_veil(Some(&identity.session_id), false);
    let reason = {
        let session_id = identity.session_id.clone();
        use_store(&app.drives, move |drives| {
            drives.reason(Some(&session_id)).map(str::to_owned)
        })
    };

    // The effects run in the original's order.
    let does = pane.clone();
    use_effect_on((), move |()| does.follow_bar());
    let does = pane.clone();
    use_effect_on((), move |()| does.follow_height());
    let annotations = use_browser_annotations(
        pane.annotations(),
        &AnnotationsInput {
            owner: identity.owner(),
            current_url: state.current_url.clone(),
            zoom_factor: state.zoom_factor,
            hidden: veil.blocking,
        },
    );
    let canvas = PageOverlay(pane.elements().canvas.clone());
    let overlay = use_drawing_overlay(&app, &canvas, state.mark_mode, || Rc::new(pane.clone()));
    use_marking(&pane, state.mark_mode, annotations.has_annotations());
    use_page(&pane, &identity);
    use_requests(
        &app,
        &pane,
        &identity.task_id,
        request,
        first_request,
        state.page_ready,
    );
    use_shortcuts(&pane, &overlay, &state, &annotations);
    use_agent(&pane, &identity.session_id, state.registered_guest);
    let picture = use_page_place(
        || {
            let elements = pane.elements();
            PlacedPage {
                app: pane.app().clone(),
                webview: Rc::clone(pane.webview()),
                container: elements.container.clone(),
                bar: elements.bar.clone(),
                drive_label: elements.drive_label.clone(),
            }
        },
        PlaceInput {
            cover: CoverState {
                is_there: identity.visibility == BrowserPaneVisibility::Showing
                    && state.page_ready
                    && state.crash_kind.is_none(),
                is_marking: state.mark_mode,
                is_blocking: veil.blocking,
                has_edge: false,
                is_moving: false,
            },
            is_driving: veil.visible,
            is_stopped: veil.stopped,
            drive_reason: reason.clone(),
        },
    );

    let calls = use_annotation_calls(pane.annotations());
    let focuses = pane.clone();
    let note_focused = use_callback(move |note| focuses.active_note_focused(note));

    let is_marking = state.mark_mode;
    let (enters, leaves, kept) = (pane.clone(), pane.clone(), pane.elements().pane.clone());
    let container = pane.elements().container.clone();
    let attached = Rc::clone(&page);
    let (clears, sends, over_list) = (pane.annotations().clone(), pane.clone(), pane.clone());
    rsx! {
        div {
            onmounted: move |event| kept.keep(&event),
            onmouseenter: move |_| enters.hover(true),
            onmouseleave: move |event: MouseEvent| {
                if !goes_into(&event, ITEM_LISTS) {
                    leaves.hover(false);
                }
            },
            class: "flex flex-col h-full min-h-0 bg-surface",
            "data-testid": "browser-pane",
            // `ANCHOR_BOUNDS_ATTRIBUTE`: the mark of a dictation stays in this pane.
            "data-anchor-bounds": "",
            {toolbar(&pane, &state, project_default.as_deref(), &identity.owner(), app.is_pop_out)}
            div {
                onmounted: move |event| container.keep(&event),
                class: "relative flex-1 min-h-0 bg-white",
                "data-annotation-bar-bounds": "",
                WebviewBox {
                    src: first_url,
                    partition,
                    onattach: move |event| {
                        if let Some(element) = mounted(&event) {
                            attached.0.attach(&element);
                        }
                    },
                    takes_input: !(state.mark_mode || veil.blocking || state.crash_kind.is_some()),
                }
                PagePictureView { picture }
                {ink(&pane, &canvas, &overlay, state.mark_mode)}
                {page_covers(&pane, &state, can_undo_last_mark(&annotations.session))}
                {agent_layers(&pane, state.bar_box, veil, reason.as_deref())}
            }
            div {
                class: "flex flex-col flex-shrink-0",
                // `KEEPS_PANE_FOCUS_ATTRIBUTE`. While Mark is on, a press here leaves the keyboard in the note.
                "data-keeps-pane-focus": is_marking.then_some(""),
                onmousedown: move |event: MouseEvent| {
                    let target = event.web().and_then(|event| event.target());
                    let is_field = target.is_some_and(|target| target.has_type::<HtmlInputElement>());
                    if is_marking && !is_field {
                        event.prevent_default();
                    }
                },
                if annotations.has_annotations() {
                    AnnotationComposer {
                        rows: annotations.rows(&state.current_url),
                        can_start_next: can_start_next(&annotations.session),
                        at_cap: annotations.session.annotations.len() >= MAX_ANNOTATIONS,
                        mode_active: is_marking,
                        rows_max_height: annotation_rows_max_height(state.pane_height),
                        sending: state.sending,
                        sendable_count: annotations.sendable_count(),
                        calls,
                        onhoverlist: move |is_over| over_list.hover(is_over),
                        onclear: move |()| clears.clear_all(),
                        onsend: move |()| sends.send(&overlay),
                        onactivenotefocused: note_focused,
                    }
                } else {
                    {single_note(&pane, &state, &overlay)}
                }
            }
            if let Some(error) = state.error.map(|error| error.show()).filter(|text| !text.is_empty()) {
                div {
                    class: "px-2 py-1 text-[11px] text-red-400 flex-shrink-0 border-t border-edge",
                    "data-testid": "browser-send-error",
                    {error}
                }
            }
        }
    }
}

fn use_marking(pane: &Pane, is_marking: bool, has_annotations: bool) {
    let does = pane.clone();
    // The note of a first annotation is in the page only once the list is drawn.
    use_effect_after_children((is_marking, has_annotations), move |(is_marking, _)| {
        if *is_marking {
            does.focus_note();
        }
    });
    let does = pane.clone();
    let mut was_marking = use_hook(|| CopyValue::new(false));
    use_effect_on(is_marking, move |is_marking| {
        // A pane that never had it on has no outline to take away.
        if !is_marking && *was_marking.peek() {
            does.clear_hover();
        }
        was_marking.set(*is_marking);
    });
}

fn use_page(pane: &Pane, identity: &PaneIdentity) {
    let does = pane.clone();
    use_effect_on((), move |()| does.follow_page());
    let does = pane.clone();
    use_effect_on(identity.visibility, move |visibility| {
        does.send_visibility(*visibility);
    });
    let does = pane.clone();
    use_effect_on((identity.session_id.clone(), identity.owner()), move |_| {
        does.send_identity();
    });
    let does = pane.clone();
    use_effect_on((), move |()| does.follow_zoom());
}

/// Loads a link the user clicked in the terminal once the page can take it.
fn use_requests(
    app: &BrowserApp,
    pane: &Pane,
    task_id: &str,
    request: NavigateRequest,
    first_request: Option<i64>,
    is_page_ready: bool,
) {
    let (app, does) = (app.clone(), pane.clone());
    use_effect_on(
        (request, is_page_ready, task_id.to_owned()),
        move |(request, is_page_ready, task_id)| {
            let Some(request) = request else {
                return;
            };
            // The first page of the pane has only to be crossed off.
            if Some(request.id) != first_request {
                if !is_page_ready {
                    return;
                }
                does.open_link(&request.url);
            }
            clear_request(&app, task_id, request);
        },
    );
}

/// The keys of a pane.
pub fn use_shortcuts(
    pane: &Pane,
    overlay: &DrawingOverlay,
    state: &PaneState,
    annotations: &AnnotationsState,
) {
    let does = pane.clone();
    use_keybinding(
        "browser.reload",
        move |_| does.reload(),
        KeybindingOptions {
            target: InputTarget::Document,
            stop_propagation: false,
            ..KeybindingOptions::default()
        },
    );
    let does = pane.clone();
    use_effect_on(state.mark_mode, move |is_marking| {
        if *is_marking {
            does.follow_escape()
        } else {
            None
        }
    });
    // Each needs the pane to be the one the user works in: several panes can be there at once, and every one of them
    // hears every key.
    let options = |is_enabled: bool, when: fn(&Pane, Option<&web_sys::Event>) -> bool| {
        let pane = pane.clone();
        KeybindingOptions {
            enabled: is_enabled,
            capture: true,
            target: InputTarget::Document,
            stop_propagation: false,
            when: Some(Rc::new(move |event: &dyn InputEvent| {
                when(&pane, event.page_event())
            })),
            ..KeybindingOptions::default()
        }
    };
    // Mark puts the keyboard in a note, so its key works there too and turns it off again.
    let does = pane.clone();
    use_keybinding(
        "browser.inspect",
        move |_| does.toggle_mark(),
        options(true, |pane, event| {
            pane.is_note(event) || pane.is_active(event)
        }),
    );
    let does = pane.annotations().clone();
    use_keybinding(
        "browser.undoMark",
        move |_| does.undo(),
        options(annotations.has_annotations(), Pane::may_undo_mark),
    );
    let (does, overlay) = (pane.clone(), overlay.clone());
    use_keybinding(
        "browser.sendAnnotations",
        move |_| does.send(&overlay),
        options(
            annotations.sendable_count() > 0 && !state.sending,
            Pane::is_note,
        ),
    );
    let does = pane.clone();
    use_keybinding(
        "browser.zoomIn",
        move |_| does.zoom_in(),
        options(true, Pane::is_active),
    );
    let does = pane.clone();
    use_keybinding(
        "browser.zoomOut",
        move |_| does.zoom_out(),
        options(true, Pane::is_active),
    );
    let does = pane.clone();
    use_keybinding(
        "browser.zoomReset",
        move |_| does.reset_zoom(),
        options(true, Pane::is_active),
    );
    let does = pane.clone();
    use_effect_on((), move |()| does.follow_shortcuts());
}

fn use_agent(pane: &Pane, session_id: &str, guest: Option<i64>) {
    let does = pane.clone();
    use_effect_on((), move |()| {
        does.app().targets.register(does.navigation_target())
    });
    let does = pane.clone();
    use_effect_on((), move |()| does.guard_keyboard());
    let does = pane.clone();
    use_effect_on(session_id.to_owned(), move |session_id| {
        does.follow_agent(session_id)
    });
    let does = pane.clone();
    use_effect_on(guest, move |guest| does.follow_viewport(*guest));
    let does = pane.clone();
    use_effect_on(guest, move |guest| does.follow_size(*guest));
}

fn use_annotation_calls(annotations: &Annotations) -> AnnotationCalls {
    let does = || annotations.clone();
    AnnotationCalls {
        select: use_callback({
            let does = does();
            move |id: String| does.select(&id)
        }),
        change_note: use_callback({
            let does = does();
            move |(id, note): (String, String)| does.change_note(&id, &note)
        }),
        next: use_callback({
            let does = does();
            move |()| does.next()
        }),
        remove: use_callback({
            let does = does();
            move |id: String| does.remove(&id)
        }),
        remove_item: use_callback({
            let does = does();
            move |(id, item): (String, String)| does.remove_one(&id, &item)
        }),
        hover_annotation: use_callback({
            let does = does();
            move |id| does.hover_annotation(id)
        }),
        hover_item: use_callback({
            let does = does();
            move |id| does.hover_item(id)
        }),
    }
}
