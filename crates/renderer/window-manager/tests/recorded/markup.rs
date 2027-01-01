//! What the parts of a layer draw first. `fixtures/record/markup.ts` has the scenes.

use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::BoardConfigGetShortcutsResultItem;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::projects::use_cross_project_page::AppPages;
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_stores_board::sessions::PendingTuiAnchor;
use kangentic_ui_stores_board::{Shared, Store};
use kangentic_ui_window_manager::components::{
    FootprintPlace, FootprintResizer, SeamPlace, SnapPreview, TileSplitter, WindowFrame,
    WindowManagerLayer,
};
use kangentic_ui_window_manager::store::geometry::{ContainerSize, PixelRect};
use kangentic_ui_window_manager::store::window_store::WindowManagerOptions;
use kangentic_ui_window_manager::tiling::resolve_layout::{LayoutOptions, resolve_tile_layout};
use kangentic_ui_window_manager::views::{
    ArtifactsViewInput, ConversationBodyLook, ConversationInput, ConversationView,
    TaskWorkflowPanelInput, WindowViews,
};
use kangentic_ui_window_manager::{
    ManagedWindow, TaskDetailRenderInput, WindowContentKind, WindowManager,
    WindowManagerLayerOptions, WindowsApp, use_window_manager_provider, use_windows_app_provider,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::bridges::{FakeSession, Stores};
use super::pieces::pieces;
use super::scene::{Step, plain, read};
use super::{cases, store};

const CONTAINER: ContainerSize = ContainerSize {
    width: 1200.0,
    height: 800.0,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FakeConversation {
    title: Option<String>,
    task_id: Option<String>,
    copied: bool,
}

/// The views of other crates. Each draws what it was given, as the stand-ins of the recording do.
#[derive(Default)]
pub struct FakeViews {
    conversation: Option<FakeConversation>,
    /// The calls that say the scroll target and what the terminal showed were used.
    consumed: Consumed,
}
type Consumed = Rc<RefCell<Vec<Callback<()>>>>;

impl WindowViews for FakeViews {
    fn use_conversation(&self, of: ConversationInput) -> ConversationView {
        let mut asked = json!({
            "projectId": of.project_id, "anchorSessionId": of.anchor_session_id, "requestKey": of.request_key,
            "scrollTarget": of.scroll_target, "tuiAnchor": of.tui_anchor.as_deref(),
            "live": [(of.is_task_live)("t"), (of.is_task_live)("u")],
        });
        if let Some(tab) = of.tab_request {
            asked["tabRequest"] = json!(tab);
        }
        self.consumed
            .replace(vec![of.on_scroll_consumed, of.on_tui_anchor_consumed]);
        let given = self.conversation.clone();
        ConversationView {
            has_response: given.is_some(),
            task_id: given.as_ref().and_then(|given| given.task_id.clone()),
            task_title: given
                .as_ref()
                .and_then(|given| given.title.clone())
                .unwrap_or_default(),
            copied: given.is_some_and(|given| given.copied),
            copy_markdown: use_callback(|()| {}),
            jump_to_start: None,
            body: Draw::from(move |look: ConversationBodyLook| {
                let mut shown = asked.clone();
                shown["isFocused"] = json!(look.is_focused);
                shown["autoFollowNewMessages"] = json!(look.auto_follow_new_messages);
                rsx! {
                    p { {shown.to_string()} }
                }
            }),
        }
    }

    fn command_terminal(&self, _window: Shared<ManagedWindow>, _is_maximized: bool) -> Element {
        rsx! {
            p { "CommandTerminalWindow" }
        }
    }

    fn artifacts_view(&self, _of: ArtifactsViewInput) -> Element {
        unreachable!("no scene draws a task here")
    }

    fn use_drawer_may_hold_task_session(&self, _project_id: Option<&str>, _task_id: &str) -> bool {
        unreachable!("no scene draws a task here")
    }

    fn task_workflow_panel(&self, _of: TaskWorkflowPanelInput) -> Element {
        unreachable!("no scene draws a task here")
    }

    fn runnable_shortcuts(
        &self,
        _shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        unreachable!("no scene draws a task here")
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Given {
    actions: Vec<Step>,
    min: Option<f64>,
    host_arranged: bool,
    reveals: bool,
    draws_tasks: bool,
    conversation: Option<FakeConversation>,
    sessions: Value,
}

/// A part of a layer, drawn in it.
#[derive(Clone)]
struct Drawn {
    given: Rc<Given>,
    part: Rc<Vec<Value>>,
    stores: Stores,
    manager: WindowManager,
    consumed: Consumed,
}

impl Drawn {
    fn new(given: Given, part: Vec<Value>) -> Self {
        let manager = WindowManager::new(WindowManagerOptions {
            id_prefix: "w",
            kind: WindowContentKind::TaskDetail,
            anchor_to_task_id: None,
        });
        for action in &given.actions {
            store::act(&manager, &store::Step(action.clone()));
        }
        Self {
            stores: stores_of(&given),
            given: Rc::new(given),
            part: Rc::new(part),
            manager,
            consumed: Consumed::default(),
        }
    }

    fn page(&self) -> VirtualDom {
        let mut page = VirtualDom::new_with_props(Shows, self.clone());
        page.rebuild_in_place();
        page
    }
}

fn draw_task(task: TaskDetailRenderInput) -> Element {
    let mut given = json!({
        "anchor": task.anchor, "windowId": task.window_id, "title": task.title, "isFocused": task.is_focused,
        "isMaximized": task.is_maximized,
    });
    if task.initial_edit {
        given["initialEdit"] = json!(true);
    }
    rsx! {
        p { {given.to_string()} }
    }
}

/// What a layer is drawn with.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LayerLook {
    class_name: String,
    #[serde(default)]
    inert: bool,
    backdrop: Option<String>,
}

/// Gives the app, and what the parts of other crates in a window read.
pub fn use_page(app: impl FnOnce() -> WindowsApp) {
    let app = use_windows_app_provider(app);
    use_core_provider(|| app.core.clone());
    use_context_provider(|| Shortcuts {
        config: app.configs.clone(),
        rebind: Rc::default(),
        page: Rc::new(BrowserInput),
        is_mac: false,
    });
    use_context_provider(|| AppPages {
        usage: Store::default(),
        monitor: Store::default(),
        knowledge_graph: Store::default(),
        workflows: Store::default(),
        announcements: Store::default(),
        updater: Store::default(),
        pop_outs: app.pop_outs.clone(),
        close: Rc::new(|_| {}),
    });
}

#[expect(non_snake_case, reason = "a component")]
fn Shows(drawn: Drawn) -> Element {
    let Drawn {
        given,
        part,
        stores,
        manager,
        consumed,
    } = drawn;
    use_page(|| {
        stores.app_with(FakeViews {
            conversation: given.conversation.clone(),
            consumed,
        })
    });
    let reveal = use_callback(|_| {});
    let render = use_callback(draw_task);
    let min = given.min.unwrap_or(300.0);
    let layer = WindowManagerLayerOptions {
        min_size: ContainerSize {
            width: min,
            height: min,
        },
        host_arranged: given.host_arranged,
        reveal_task_detail: given.reveals.then_some(reveal),
        render_task_detail: given.draws_tasks.then_some(render),
        ..WindowManagerLayerOptions::default()
    };
    use_window_manager_provider(&manager, &layer);
    let overlay = use_element_ref();
    let state = manager.get();
    let options = LayoutOptions {
        gap_px: 0.0,
        seam_px: 10.0,
        ..LayoutOptions::default()
    };
    match part[0].as_str().expect("the name of a part") {
        "layer" => {
            let look: LayerLook = read(&part, 1);
            rsx! {
                WindowManagerLayer {
                    manager,
                    layer,
                    portal_host_id: "host",
                    overlay_test_id: "overlay",
                    overlay_class_name: look.class_name,
                    overlay_inert: look.inert,
                    backdrop: rsx! {
                        if let Some(text) = look.backdrop {
                            p { {text} }
                        }
                    },
                }
            }
        }
        "snap" => rsx! {
            SnapPreview {}
        },
        "seam" => {
            let tile_tree = state.tile_tree.clone().expect("tiles");
            let layout = resolve_tile_layout(&tile_tree, CONTAINER, options);
            let seam = layout.seams[read::<usize>(&part, 1)].clone();
            rsx! {
                TileSplitter {
                    at: SeamPlace { seam, tile_tree, tree_size: CONTAINER, options },
                    overlay,
                }
            }
        }
        "edge" => {
            let at = FootprintPlace {
                edge: read(&part, 1),
                tile_tree: state.tile_tree.clone().expect("tiles"),
                tile_tree_rect: state.tile_tree_rect,
                container: CONTAINER,
                gap_px: 0.0,
                seam_px: 10.0,
            };
            rsx! {
                FootprintResizer { at, overlay }
            }
        }
        "frame" => rsx! {
            WindowFrame {
                window: state.window(&read::<String>(&part, 1)).expect("a window").clone(),
                container_size: CONTAINER,
                overlay,
                tiled_rect: read::<Option<PixelRect>>(&part, 2),
            }
        },
        other => panic!("no part {other}"),
    }
}

/// The pieces, with each style sorted, and with what a stand-in was given read as JSON.
fn comparable(html: &str) -> Vec<Value> {
    let attribute = |text: &str| {
        // Dioxus takes an empty one away, so the port writes `true`. Both mean that it is on.
        if text == "inert=true" {
            return "inert=".to_owned();
        }
        let Some(style) = text.strip_prefix("style=") else {
            return text.to_owned();
        };
        // Dioxus writes the name of a rule that has no value.
        let rules = style.split(';').map(str::trim);
        let mut rules: Vec<&str> = rules.filter(|rule| !rule.ends_with(':')).collect();
        rules.sort_unstable();
        format!("style={}", rules.join(";"))
    };
    let piece = |piece: String| {
        if piece.starts_with('{') {
            return plain(serde_json::from_str(&piece).expect("JSON"));
        }
        if !piece.starts_with('<') {
            return piece.into();
        }
        let attributes: Vec<String> = piece.split(" | ").map(attribute).collect();
        attributes.join(" | ").into()
    };
    pieces(html).into_iter().map(piece).collect()
}

fn stores_of(given: &Given) -> Stores {
    let stores = Stores::default();
    stores.set_project(Some("open"));
    let known: Option<Vec<FakeSession>> = read(&[given.sessions["sessions"].clone()], 0);
    stores.set_sessions(known.unwrap_or_else(|| {
        vec![FakeSession {
            id: "s".to_owned(),
            task: "t".to_owned(),
            status: Some("queued".to_owned()),
        }]
    }));
    let text = |name: &str| given.sessions[name].as_str().map(str::to_owned);
    let anchor: Option<PendingTuiAnchor> = read(&[given.sessions["pendingTuiAnchor"].clone()], 0);
    stores.sessions.set(|sessions| {
        sessions.conversation_session_id = text("conversationSessionId");
        sessions.scroll_to_turn_uuid = text("scrollToTurnUuid");
        sessions.pending_tui_anchor = anchor.map(Shared::new);
    });
    stores
}

#[test]
fn the_parts_of_a_layer() {
    let mut different = 0;
    for case in cases("markup") {
        let page = Drawn::new(case.argument(0), case.argument(1)).page();
        let drawn = comparable(&dioxus_ssr::render(&page));
        // Every case that differs is printed, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}

#[test]
fn what_a_conversation_has_used() {
    for case in cases("conversation-consumed") {
        let part = vec![json!("frame"), json!("w-window-1")];
        let shows = Drawn::new(case.argument(0), part);
        let page = shows.page();
        let consumed = shows.consumed.borrow().clone();
        let left: Vec<Value> = consumed
            .into_iter()
            .map(|consumed| {
                page.in_runtime(|| consumed.call(()));
                let (windows, sessions) = (shows.manager.get(), shows.stores.sessions.get());
                let window = windows.window("w-window-1").expect("a window");
                json!({
                    "window": window.scroll_to_turn_uuid, "shared": sessions.scroll_to_turn_uuid,
                    "anchor": sessions.pending_tui_anchor.as_deref(),
                })
            })
            .collect();
        case.assert_returns(&left);
    }
}
