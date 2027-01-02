//! The hooks, each in a component of its own, through the steps of its recording.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::Poll;

use dioxus::core::NoOpMutations;
use dioxus::html::{HasKeyboardData, ModifiersInteraction};
use dioxus::prelude::*;
use kangentic_shared_types::{AppConfig, AppConfigSidebar, Number, Project, Task};
use kangentic_ui_app::hooks::use_now::use_now;
use kangentic_ui_app::hooks::use_onboarding_progress::use_onboarding_progress;
use kangentic_ui_app::hooks::use_pr_checks::use_pr_checks;
use kangentic_ui_app::hooks::use_project_board_prompts::{
    use_project_board_prompt_files, use_project_board_prompts,
};
use kangentic_ui_app::hooks::use_project_relocation::{
    OnRelocated, ProjectMover, use_project_relocation,
};
use kangentic_ui_app::hooks::use_prompt_sender::{PromptSender, use_prompt_sender};
use kangentic_ui_app::hooks::use_queue_place::{HeldQueuePlace, use_queue_place};
use kangentic_ui_app::hooks::use_remote_detail_owners_sync::use_remote_detail_owners_sync;
use kangentic_ui_app::hooks::use_search_palette::{SearchPalette, use_search_palette};
use kangentic_ui_app::hooks::use_sidebar_resize::{SidebarResize, use_sidebar_resize};
use kangentic_ui_app::hooks::use_spinner_wait::use_spinner_wait;
use kangentic_ui_app::hooks::use_ssh_hosts_sync::use_ssh_hosts_sync;
use kangentic_ui_app::hooks::use_suggestion_menu::use_suggestion_menu;
use kangentic_ui_app::hooks::use_task_board_facts::use_task_board_facts;
use kangentic_ui_app::hooks::use_task_split_resize::{SplitDrag, use_task_split_resize};
use kangentic_ui_app::hooks::use_update_toasts::use_update_toasts;
use kangentic_ui_app::hooks::use_value_pulse::{PulseLook, PulsedElement, ValuePulse};
use kangentic_ui_app::hooks::use_view_toggle::use_view_toggle;
use kangentic_ui_app::hooks::use_window_resizing::{RESIZE_SETTLE_MS, use_window_resizing};
use kangentic_ui_app::hooks::use_workflow_agent_working::use_workflow_agent_working;
use kangentic_ui_app::{Frame, use_frame};
use kangentic_ui_common::outside::{
    Outside, SuggestionMenuOptions, SuggestionMenuState, use_outside_provider,
};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::input::panel_drag::{PanelDrag, PanelDragPage, follow_panel_drag};
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live, use_store};
use kangentic_ui_kit::link::use_core_provider;
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_board::page::Spawn;
use serde_json::{Value, json};

use crate::fakes::{FakeApp, lay, project, task};
use crate::pieces::pieces;
use crate::play::{FakeWindow, play};
use crate::{check, with_unhandled};

/// What a step does with what a hook gave.
#[derive(Default)]
struct Given {
    sender: RefCell<Option<PromptSender>>,
    refresh: RefCell<Option<Callback<()>>>,
    palette: RefCell<Option<SearchPalette>>,
    takes_plain_find: Cell<bool>,
    element: RefCell<Option<NotedElement>>,
    sidebar: RefCell<Option<SidebarResize>>,
    split: RefCell<Option<SplitDrag>>,
    menu: RefCell<Option<SuggestionMenuState>>,
    mover: RefCell<Option<ProjectMover>>,
}

struct Nothing;
impl Outside for Nothing {}

struct PressedKey(Key);

impl ModifiersInteraction for PressedKey {
    fn modifiers(&self) -> Modifiers {
        Modifiers::empty()
    }
}

impl HasKeyboardData for PressedKey {
    fn key(&self) -> Key {
        self.0.clone()
    }
    fn code(&self) -> Code {
        Code::Unidentified
    }
    fn location(&self) -> Location {
        Location::Standard
    }
    fn is_auto_repeating(&self) -> bool {
        false
    }
    fn is_composing(&self) -> bool {
        false
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Hands a key to the menu, and writes down what it did with it.
fn send_menu_key(window: &FakeWindow, menu: &SuggestionMenuState, key: &str) {
    let data = Rc::new(KeyboardData::new(PressedKey(key.parse().unwrap())));
    let event = KeyboardEvent::new(data, true);
    let took = menu.handle_menu_key.call(event.clone());
    // The original says no to the event before it does anything else.
    let did = window.take_lines();
    if !event.default_action_enabled() {
        window.note(json!(["prevented"]));
    }
    if !event.propagates() {
        window.note(json!(["stopped"]));
    }
    window.put_lines(did);
    window.note(json!(["takes", took]));
}

#[derive(Clone)]
struct NotedElement(Rc<FakeWindow>);

impl PulsedElement for NotedElement {
    fn add_class(&self, name: &str) {
        self.0.note(json!(["adds", name]));
    }
    fn remove_class(&self, name: &str) {
        self.0.note(json!(["removes", name]));
    }
}

/// The hook of a scene, in a component of its own.
#[derive(Clone)]
struct Probe {
    name: String,
    props: Live<Value>,
    result: Rc<RefCell<Value>>,
    given: Rc<Given>,
    window: Rc<FakeWindow>,
}

#[component]
fn Probed() -> Element {
    let probe = use_context::<Probe>();
    let props = use_live(&probe.props);
    let text = |name: &str| props[name].as_str().map(str::to_owned);
    let number = |name: &str| {
        props[name]
            .as_u64()
            .map(|number| u32::try_from(number).unwrap())
    };
    let frame = use_frame();
    use_outside_provider(|| Rc::new(Nothing));
    use_core_provider(|| frame.core.clone());
    let mut shown = None;
    let result = match probe.name.as_str() {
        "now" => {
            let started_at = HELD_AT;
            json!(use_now(number("interval").unwrap(), props["enabled"] == true) - started_at)
        }
        "onboarding" => json!(use_onboarding_progress()),
        "prChecks" => {
            let task: Option<Task> = props["task"].is_object().then(|| task(&props["task"]));
            let state = use_pr_checks(task.as_ref(), text("project").as_deref());
            probe.given.refresh.replace(Some(state.refresh));
            json!(state.checks.map(|checks| {
                let names = checks.checks.iter().map(|check| check.name.clone());
                names.collect::<Vec<_>>()
            }))
        }
        "promptFiles" => {
            json!(
                use_project_board_prompt_files(text("path").as_deref(), props["active"] == true)
                    .as_deref()
            )
        }
        "prompts" => {
            let prompts =
                use_project_board_prompts(text("path").as_deref(), props["active"] == true);
            prompts
                .iter()
                .map(|prompt| json!([prompt.id, prompt.name]))
                .collect()
        }
        "promptSender" => {
            probe.given.sender.replace(Some(use_prompt_sender()));
            Value::Null
        }
        "queuePlace" => match use_queue_place(text("session").as_deref()) {
            Some(HeldQueuePlace::Column {
                position, total, ..
            }) => json!(["column", position, total]),
            Some(HeldQueuePlace::Global {
                position, total, ..
            }) => json!(["global", position, total]),
            None => Value::Null,
        },
        "relocation" => {
            let relocated = on_relocated(&probe.window);
            let relocation = use_project_relocation(Some(relocated));
            probe.given.mover.replace(Some(relocation.mover));
            shown = Some(relocation.relocation_dialog);
            Value::Null
        }
        "remoteOwners" => {
            use_remote_detail_owners_sync();
            json!(*use_store(&frame.sessions, |state| state
                .remote_detail_task_ids
                .clone()))
        }
        "searchPalette" => {
            let (given, window) = (Rc::clone(&probe.given), Rc::clone(&probe.window));
            let palette = use_search_palette(Some(Rc::new(move || {
                window.note(json!(["plainFind"]));
                given.takes_plain_find.get()
            })));
            let is_open = palette.is_open;
            probe.given.palette.replace(Some(palette));
            json!(is_open)
        }
        "sidebar" => {
            let config = AppConfig {
                sidebar_visible: props["visible"] == true,
                sidebar: AppConfigSidebar {
                    width: number("width").unwrap().into(),
                },
                ..AppConfig::default()
            };
            let sidebar = use_sidebar_resize(&config);
            let width = Number::new(sidebar.width);
            let result = json!([sidebar.open, width, sidebar.is_resizing, sidebar.ready]);
            probe.given.sidebar.replace(Some(sidebar));
            result
        }
        "spinnerWait" => json!(use_spinner_wait()),
        "split" => {
            let split = use_task_split_resize(&text("task").unwrap(), &use_element_ref());
            probe.given.split.replace(Some(split.drag));
            json!([Number::new(split.ratio), split.is_resizing])
        }
        "suggestions" => {
            let (chooses, dismisses, reopens) = (
                Rc::clone(&probe.window),
                Rc::clone(&probe.window),
                Rc::clone(&probe.window),
            );
            let menu = use_suggestion_menu(SuggestionMenuOptions {
                anchor: use_element_ref(),
                item_count: number("items").unwrap() as usize,
                open: props["open"] == true,
                onchoose: use_callback(move |index: usize| chooses.note(json!(["chooses", index]))),
                ondismiss: use_callback(move |()| dismisses.note(json!(["dismisses"]))),
                onreopen: use_callback(move |()| reopens.note(json!(["reopens"]))),
            });
            // The original has -1 for none.
            let highlight = menu.highlight.map_or(json!(-1), |index| json!(index));
            probe.given.menu.replace(Some(menu));
            highlight
        }
        "sshHosts" => {
            use_ssh_hosts_sync();
            Value::Null
        }
        "taskBoardFacts" => {
            let facts = use_task_board_facts(text("project").as_deref(), text("board").as_deref());
            let profiles = facts
                .board_profiles
                .iter()
                .map(|profile| profile.id.clone());
            let mut shown = json!(facts);
            shown["project"] = json!(facts.project.as_ref().map(|project| project.id.clone()));
            shown["todoLane"] = json!(facts.todo_lane.as_ref().map(|lane| lane.id.clone()));
            shown["boardProfiles"] = json!(profiles.collect::<Vec<_>>());
            shown
        }
        "updateToasts" => {
            use_update_toasts();
            json!(use_store(&frame.updater, |state| state
                .new_update_toast_id
                .clone()))
        }
        "valuePulse" => {
            // The hook itself, but for the element, which the page gives it.
            let pulse = use_hook(|| Rc::new(ValuePulse::<Value, Value, NotedElement>::default()));
            pulse.set_element(probe.given.element.borrow().clone());
            let usual = PulseLook::default();
            let look = PulseLook {
                class_name: if props["className"] == "lit" {
                    "lit"
                } else {
                    usual.class_name
                },
                duration_ms: number("durationMs").unwrap_or(usual.duration_ms),
            };
            let (shows, given) = (Rc::clone(&pulse), Rc::clone(&probe.given));
            let with = (props["value"].clone(), props["resetKey"].clone(), look);
            use_effect_with(with, move |(value, reset_key, look)| {
                shows.set_element(given.element.borrow().clone());
                shows.show(&frame, value.clone(), reset_key.clone(), *look);
                None
            });
            use_drop(move || pulse.end());
            Value::Null
        }
        "viewToggle" => {
            use_view_toggle();
            json!(use_store(&frame.board, |state| state.active_view))
        }
        "windowResizing" => json!(use_window_resizing(
            number("settleMs").unwrap_or(RESIZE_SETTLE_MS)
        )),
        "workflowAgent" => json!(use_workflow_agent_working(text("workflow").as_deref())),
        other => unreachable!("no hook {other}"),
    };
    probe.result.replace(result);
    rsx! { {shown} }
}

fn on_relocated(window: &Rc<FakeWindow>) -> OnRelocated {
    let window = Rc::clone(window);
    Rc::new(move |moved: &Project| window.note(json!(["relocated", moved.id, moved.path])))
}

/// The time a scene starts at.
const HELD_AT: i64 = 1_791_115_200_000;

/// A component on the page. Dropping it takes it away.
struct Mounted {
    probe: Probe,
    dom: Page,
    _page: Subscription,
}

fn mount(
    app: &Rc<FakeApp>,
    frame: &Frame,
    given: &Rc<Given>,
    name: &str,
    props: &Value,
) -> Mounted {
    let probe = Probe {
        name: name.to_owned(),
        props: Live::default(),
        result: Rc::default(),
        given: Rc::clone(given),
        window: Rc::clone(&app.window),
    };
    probe.props.set(|now| now.0 = props.clone());
    let shortcuts = Shortcuts {
        config: frame.configs.clone(),
        rebind: Rc::default(),
        page: Rc::clone(&app.window) as _,
        is_mac: false,
    };
    let dom = VirtualDom::new(Probed)
        .with_root_context(probe.clone())
        .with_root_context(shortcuts)
        .with_root_context(frame.clone());
    let (dom, page) = on_page(&app.window, dom);
    Mounted {
        probe,
        dom,
        _page: page,
    }
}

type Page = Rc<RefCell<Option<VirtualDom>>>;

/// Puts a page on, which draws each time the window lets everything go on that can. Dropping the second part takes
/// it away.
pub fn on_page(window: &Rc<FakeWindow>, mut dom: VirtualDom) -> (Page, Subscription) {
    dom.rebuild_in_place();
    let dom = Rc::new(RefCell::new(Some(dom)));
    let page = Rc::clone(&dom);
    let draws = std::future::poll_fn(move |_| match page.borrow_mut().as_mut() {
        Some(dom) => {
            dom.process_events();
            dom.render_immediate(&mut NoOpMutations);
            Poll::Pending
        }
        None => Poll::Ready(()),
    });
    Spawn::spawn(&**window, Box::pin(draws));
    let leaves = Rc::clone(&dom);
    let page = Subscription::new(move || drop(leaves.take()));
    (dom, page)
}

/// Takes a press on an edge. The press itself is the thin part, which only a browser has, so the line `prevented`
/// proves nothing here.
fn drag(app: &Rc<FakeApp>, drag: PanelDrag) {
    app.window.note(json!(["prevented"]));
    follow_panel_drag(&(Rc::clone(app) as Rc<dyn PanelDragPage>), drag);
}

#[test]
fn hooks_do_what_the_original_did() {
    plays("hooks");
}

/// The toast of an update restarts from its button since 0.74.0, and a click on it opens the page.
#[test]
fn hooks_do_what_the_newer_original_did() {
    plays("newer/hooks");
}

fn plays(name: &str) {
    check(name, |case| {
        let (name, first): (String, Value) = (case.argument(0), case.argument(1));
        let app = FakeApp::new();
        let frame = app.frame();
        let given = Rc::<Given>::default();
        let mounted: RefCell<Vec<Mounted>> = RefCell::default();
        let steps: Vec<Vec<Value>> = case.argument(2);
        let lines = play(&app.window, &steps, |step, values| {
            let text = |at: usize| values[at].as_str().unwrap();
            let toast = |id: &str| {
                let toasts = frame.toasts.get().toasts.clone();
                toasts.iter().find(|toast| toast.id == id).cloned()
            };
            match step {
                "mount" => {
                    let new = mount(&app, &frame, &given, &name, &first);
                    mounted.borrow_mut().push(new);
                }
                "props" => {
                    let props = mounted.borrow().last().unwrap().probe.props.clone();
                    props.set(|now| now.0 = values[0].clone());
                }
                "result" => {
                    let result = mounted
                        .borrow()
                        .last()
                        .unwrap()
                        .probe
                        .result
                        .borrow()
                        .clone();
                    app.window.note(json!(["result", result]));
                }
                "dialog" => {
                    let mounted = mounted.borrow();
                    let dom = mounted.last().unwrap().dom.borrow();
                    let html = dioxus_ssr::render(dom.as_ref().unwrap());
                    app.window.note(json!(["dialog", pieces(&html)]));
                }
                "request" => {
                    let mover = given.mover.borrow().clone().unwrap();
                    mover.request_move(Shared::new(project(&values[0])));
                }
                "question" => {
                    let mover = given.mover.borrow().clone().unwrap();
                    if text(0) == "onConfirm" {
                        mover.confirm(Some(on_relocated(&app.window)));
                    } else {
                        mover.cancel();
                    }
                }
                "press" => {
                    let sidebar = given.sidebar.borrow().clone();
                    if let Some(sidebar) = sidebar {
                        drag(&app, sidebar.edge.begin(values[0].as_f64().unwrap()));
                        return;
                    }
                    let props = mounted.borrow().last().unwrap().probe.props.get();
                    let place = props.0["place"].clone();
                    if place.is_object() {
                        let split = given.split.borrow().clone().unwrap();
                        let at = move |name: &str| place[name].as_f64().unwrap();
                        let measure = move || (at("left"), at("width"));
                        drag(
                            &app,
                            split.begin(props.0["task"].as_str().unwrap(), measure),
                        );
                    }
                }
                "move" => app.move_to(values[0].as_f64().unwrap()),
                "up" => app.release(),
                "toggle" => {
                    let sidebar = given.sidebar.borrow().clone().unwrap();
                    sidebar.toggle.call(());
                }
                "menuKey" => {
                    let menu = given.menu.borrow().clone().unwrap();
                    send_menu_key(&app.window, &menu, text(0));
                }
                "highlight" => {
                    let menu = given.menu.borrow().clone().unwrap();
                    let index = values[0]
                        .as_u64()
                        .map(|index| usize::try_from(index).unwrap());
                    menu.set_highlight.call(index);
                }
                "unmount" => drop(mounted.borrow_mut().remove(0)),
                "lay" => lay(&frame, text(0), &values[1]),
                "push" => app.push(text(0), &values[1..]),
                "resize" => app.resize(),
                "key" => app.key(&values[0]),
                "settings" => app.leaves_settings.set(values[0] == true),
                "takesPlainFind" => given.takes_plain_find.set(values[0] == true),
                "refresh" => {
                    let refresh = given.refresh.borrow().unwrap();
                    refresh.call(());
                }
                "palette" => {
                    let palette = given.palette.borrow().clone().unwrap();
                    if text(0) == "open" {
                        palette.open.call(());
                    } else {
                        palette.close.call(());
                    }
                }
                "toTask" | "toTerminal" => {
                    let sender = given.sender.borrow().clone().unwrap();
                    if step == "toTask" {
                        sender.to_task(text(0), text(1), values[2].as_str());
                    } else {
                        sender.to_command_terminal(text(0), text(1));
                    }
                }
                "element" => {
                    let element = NotedElement(Rc::clone(&app.window));
                    given
                        .element
                        .replace((values[0] == true).then_some(element));
                }
                "clickToast" => {
                    let action = toast(text(0)).and_then(|toast| toast.action.clone());
                    action.unwrap().on_click.run();
                    app.window
                        .note(json!(["page", frame.updater.get().page_open]));
                }
                "openToast" => {
                    let opens = toast(text(0)).and_then(|toast| toast.on_open.clone());
                    opens.unwrap().run();
                    app.window
                        .note(json!(["page", frame.updater.get().page_open]));
                }
                "page" => app
                    .window
                    .note(json!(["page", frame.updater.get().page_open])),
                "buttons" => {
                    let toasts = frame.toasts.get().toasts.clone();
                    let shown = toasts.iter().map(|toast| {
                        let action = toast.action.as_ref().unwrap();
                        json!([toast.id, action.label, action.icon, action.tip])
                    });
                    app.window
                        .note(json!(["buttons", shown.collect::<Vec<_>>()]));
                }
                "dismissToast" => {
                    let shown = toast(text(0)).unwrap();
                    frame.toasts.set(|toasts| toasts.dismiss_toast(text(0)));
                    shown.on_dismiss.clone().unwrap().run();
                }
                "toasts" => {
                    let toasts = frame.toasts.get().toasts.clone();
                    let shown = toasts.iter().map(|toast| json!([toast.id, toast.message]));
                    app.window
                        .note(json!(["toasts", shown.collect::<Vec<_>>()]));
                }
                "landing" => app
                    .window
                    .note(json!(["landing", frame.updater.get().landing])),
                other => unreachable!("no step {other}"),
            }
        });
        with_unhandled(lines)
    });
}
