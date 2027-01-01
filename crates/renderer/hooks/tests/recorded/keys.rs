//! Shortcuts, the buttons of a mouse, the pages over the board, the menu of files and the links of a task.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_types::GuestMouseButtonEvent;
use kangentic_ui_hooks::input::use_browser_mouse_navigation::{
    MouseNavigation, use_browser_mouse_navigation,
};
use kangentic_ui_hooks::input::use_keybinding::{
    Handler, Keybinding, KeybindingOptions, Shortcuts, When, combo_of, formatted_combo,
    use_effective_combo, use_formatted_combo, use_keybinding,
};
use kangentic_ui_hooks::input::{InputEvent, InputTarget};
use kangentic_ui_hooks::projects::use_cross_project_page::{
    AppPages, CrossProjectPage, use_app_page_showing, use_cross_project_page_showing,
};
use kangentic_ui_hooks::tasks::use_description_mentions::{
    DescriptionMentions, MentionField, MentionInputs, MentionPage, use_description_mentions,
};
use kangentic_ui_hooks::use_link_opener::{LinkOpener, Links, use_link_opener};
use kangentic_ui_stores::config::ConfigState;
use kangentic_ui_stores::{Shared, Store};
use kangentic_ui_utils_board::browser::browser_navigation_registry::{
    BrowserNavigationTarget, BrowserNavigationTargets,
};
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::input::page_back_registry::PageBacks;
use kangentic_ui_utils_text::input::rebind_state::RebindCapture;
use kangentic_ui_utils_text::links::pop_out_link_browser::PopOutBrowsers;
use kangentic_ui_utils_text::links::task_link_browser::{TaskBrowserStores, TaskLinkBrowsers};
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;
use serde_json::{Value, json};

use crate::check;
use crate::drawing::draw_twice;
use crate::panels::pages_of;
use crate::play::{FakeWindow, input_kind, maybe_text, play, read};

/// Sets some of the person's own settings over the usual ones.
pub fn set_global_config(config: &Store<ConfigState>, own: &Value) {
    let mut settings = serde_json::to_value(kangentic_shared_types::AppConfig::default()).unwrap();
    for (key, value) in own.as_object().unwrap() {
        settings[key] = value.clone();
    }
    let settings: Shared<kangentic_shared_types::AppConfig> = Shared::new(read(&settings));
    config.set(|state| {
        state.global_config = settings.clone();
        state.config = settings;
    });
}

pub fn shortcuts(window: &Rc<FakeWindow>) -> Shortcuts {
    Shortcuts {
        config: Store::default(),
        rebind: Rc::default(),
        page: Rc::clone(window) as _,
        is_mac: false,
    }
}

#[test]
fn shortcuts_run() {
    check("shortcuts", |case| {
        let window = Rc::new(FakeWindow::default());
        let shortcuts = shortcuts(&window);
        let wants = Rc::new(Cell::new(true));
        // The shortcut, and what draws it again.
        type Drawn = (Keybinding, Handler, KeybindingOptions);
        let bound: RefCell<Option<Drawn>> = RefCell::default();
        // The ones of other components.
        let others: RefCell<Vec<Drawn>> = RefCell::default();
        let draw = || {
            for (keybinding, handler, options) in bound.borrow().iter().chain(&*others.borrow()) {
                keybinding.update(Rc::clone(handler), options.clone());
            }
        };
        let steps: Vec<Vec<Value>> = case.argument(0);
        play(&window, &steps, |name, values| match name {
            "mount" | "mount too" | "draw" => {
                let options = &values[2];
                let flag = |name: &str, usual: bool| options[name].as_bool().unwrap_or(usual);
                let (label, notes) = (values[1].clone(), Rc::clone(&window));
                let handler: Handler = Rc::new(move |event| {
                    notes.note(json!(["runs", label, input_kind(event).name()]));
                });
                let (label, notes, wants) =
                    (values[1].clone(), Rc::clone(&window), Rc::clone(&wants));
                let when: When = Rc::new(move |event| {
                    notes.note(json!(["asks", label, input_kind(event).name()]));
                    wants.get()
                });
                let options = KeybindingOptions {
                    enabled: flag("enabled", true),
                    capture: flag("capture", false),
                    target: if options["target"] == "document" {
                        InputTarget::Document
                    } else {
                        InputTarget::Window
                    },
                    prevent_default: flag("preventDefault", true),
                    stop_propagation: flag("stopPropagation", true),
                    chorded_press: flag("chordedPress", false),
                    when: flag("asks", false).then_some(when),
                };
                let is_other = name == "mount too";
                let known = if is_other { None } else { bound.take() };
                let known = known.map(|(keybinding, ..)| keybinding);
                let action: &'static str = values[0].as_str().unwrap().to_owned().leak();
                let keybinding =
                    known.unwrap_or_else(|| Keybinding::new(shortcuts.clone(), action));
                let drawn = (keybinding, handler, options);
                if is_other {
                    others.borrow_mut().push(drawn);
                } else {
                    bound.replace(Some(drawn));
                }
                draw();
                window.note_listeners();
            }
            "unmount" => {
                drop(bound.take());
                window.note_listeners();
            }
            "listeners" => window.note_listeners(),
            "keys" => {
                set_global_config(&shortcuts.config, &json!({ "hotkeyOverrides": values[0] }));
                draw();
            }
            "rebinding" => shortcuts.rebind.set_active(values[0].as_bool().unwrap()),
            "wants" => wants.set(values[0].as_bool().unwrap()),
            "send" => window.send(values[0].as_str().unwrap(), &values[1]),
            other => panic!("no step {other}"),
        })
    });
}

#[test]
fn the_keys_of_an_action() {
    check("combos", |case| {
        let config: Store<ConfigState> = Store::default();
        set_global_config(
            &config,
            &json!({ "hotkeyOverrides": case.argument::<Value>(1) }),
        );
        let Some(action) = case.argument::<Option<String>>(0) else {
            return json!(["", null]);
        };
        let combo = combo_of(&config.get(), &action);
        json!([combo, formatted_combo(&combo, false)])
    });
}

#[test]
fn the_pages_over_the_board() {
    check("app-pages", |case| {
        let closed = Rc::new(RefCell::new(Vec::new()));
        let closes = Rc::clone(&closed);
        let pages = AppPages {
            usage: Store::default(),
            monitor: Store::default(),
            knowledge_graph: Store::default(),
            workflows: Store::default(),
            announcements: Store::default(),
            updater: Store::default(),
            pop_outs: Store::default(),
            close: Rc::new(move |page| {
                closes.borrow_mut().push(match page {
                    CrossProjectPage::Usage => "stats",
                    CrossProjectPage::Monitor => "monitor",
                    CrossProjectPage::KnowledgeGraph => "knowledge-graph",
                    CrossProjectPage::Workflows => "workflows",
                });
            }),
        };
        let (open, popped_out): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        for name in open {
            match name.as_str() {
                "stats" => drop(pages.usage.set(|state| state.stats_open = true)),
                "monitor" => drop(pages.monitor.set(|state| state.monitor_open = true)),
                "knowledge-graph" => {
                    drop(pages.knowledge_graph.set(|state| state.graph_open = true))
                }
                "workflows" => drop(pages.workflows.set(|state| state.page_open = true)),
                "announcements" => drop(pages.announcements.set(|state| state.page_open = true)),
                _ => drop(pages.updater.set(|state| state.page_open = true)),
            }
        }
        pages.pop_outs.set(|state| state.set_open(popped_out));
        pages.close_cross_project_pages();
        json!({
            "crossProject": pages.is_cross_project_page_showing(),
            "app": pages.is_app_page_showing(),
            "closed": closed.take(),
        })
    });
}

/// A Browser pane that says what a step says.
pub struct Pane {
    pub window: Rc<FakeWindow>,
    pub name: Value,
    pub says: Value,
}
impl BrowserNavigationTarget for Pane {
    fn is_active(&self) -> bool {
        self.says["active"] == true
    }
    fn web_contents_id(&self) -> Option<i64> {
        self.says["id"].as_i64()
    }
    fn can_go_back(&self) -> bool {
        self.says["back"] == true
    }
    fn can_go_forward(&self) -> bool {
        self.says["forward"] == true
    }
    fn go_back(&self) {
        self.window.note(json!(["back", self.name]));
    }
    fn go_forward(&self) {
        self.window.note(json!(["forward", self.name]));
    }
}

fn mouse_navigation(window: &Rc<FakeWindow>) -> MouseNavigation {
    MouseNavigation {
        config: Store::default(),
        rebind: Rc::<RebindCapture>::default(),
        panes: Rc::<BrowserNavigationTargets>::default(),
        pages: Rc::<PageBacks>::default(),
        page: Rc::clone(window) as _,
    }
}

#[test]
fn the_buttons_of_a_mouse() {
    check("mouse-navigation", |case| {
        let window = Rc::new(FakeWindow::default());
        let navigation = mouse_navigation(&window);
        let follows = Rc::clone(&window);
        let running = navigation.clone().start(Box::new(move |hear| {
            follows.follow(
                "browser.onGuestMouseButton",
                Rc::new(move |event| hear(&read::<GuestMouseButtonEvent>(event))),
            )
        }));
        window.note_listeners();
        let running = RefCell::new(Some(running));
        let held: RefCell<Vec<Box<dyn std::any::Any>>> = RefCell::default();
        let steps: Vec<Vec<Value>> = case.argument(0);
        play(&window, &steps, |name, values| match name {
            "pane" => {
                let pane = Pane {
                    window: Rc::clone(&window),
                    name: values[0].clone(),
                    says: values[1].clone(),
                };
                held.borrow_mut()
                    .push(Box::new(navigation.panes.register(Rc::new(pane))));
            }
            "page" => {
                let (window, name, goes) =
                    (Rc::clone(&window), values[0].clone(), values[1] == true);
                let back = navigation.pages.register(Rc::new(move || {
                    window.note(json!(["page back", name]));
                    goes
                }));
                held.borrow_mut().push(Box::new(back));
            }
            "talk" => set_global_config(
                &navigation.config,
                &json!({ "dictation": values[0], "hotkeyOverrides": values[1] }),
            ),
            "rebinding" => navigation.rebind.set_active(values[0] == true),
            "send" => window.send(values[0].as_str().unwrap(), &values[1]),
            "guest" => window.push("browser.onGuestMouseButton", &values[0]),
            "end" => {
                drop(running.take());
                held.take();
                window.note_listeners();
            }
            other => panic!("no step {other}"),
        })
    });
}

/// The description field of a scene.
struct Field {
    window: Rc<FakeWindow>,
    value: RefCell<String>,
    is_gone: Cell<bool>,
}
impl MentionField for Field {
    fn change(&self, text: &str) {
        self.window.note(json!(["change", text]));
        self.value.replace(text.to_owned());
    }
    fn focus(&self) {
        if !self.is_gone.get() {
            self.window.note(json!(["focus"]));
        }
    }
    fn set_cursor(&self, place: usize) {
        if !self.is_gone.get() {
            self.window.note(json!(["cursor", place, place]));
        }
    }
}

fn mention_page(window: &Rc<FakeWindow>) -> MentionPage {
    let searches = Rc::clone(window);
    MentionPage {
        search: Rc::new(move |input| searches.call("projects.searchEntries", &[json!(input)])),
        timers: Rc::clone(window) as _,
        frames: Rc::clone(window) as _,
        spawn: Rc::clone(window) as _,
        page: Rc::clone(window) as _,
    }
}

/// With a question that never gets an answer, the menu waits as the original always does.
#[test]
fn the_menu_of_files() {
    check("mentions", |case| {
        let window = Rc::new(FakeWindow::default());
        let page = mention_page(&window);
        let field = Rc::new(Field {
            window: Rc::clone(&window),
            value: RefCell::default(),
            is_gone: Cell::new(false),
        });
        let props = RefCell::new(json!({}));
        let mounted: RefCell<Option<DescriptionMentions>> = RefCell::default();
        let inputs = || {
            let props = props.borrow();
            MentionInputs {
                value: field.value.borrow().clone(),
                search_cwd: maybe_text(&props["mentionSearchCwd"]),
                disabled: props["disabled"] == true,
                field: Rc::clone(&field) as _,
            }
        };
        let menu = || mounted.borrow().clone().unwrap();
        let draw = || {
            menu().take_inputs(inputs());
            menu().follow_up();
        };
        let units = |text: &str| text.encode_utf16().count();
        let steps: Vec<Vec<Value>> = case.argument(0);
        play(&window, &steps, |name, values| {
            let place = |at: usize| values[at].as_u64().unwrap() as usize;
            match name {
                "mount" => {
                    props.replace(values[0].clone());
                    field
                        .value
                        .replace(values[0]["value"].as_str().unwrap().to_owned());
                    mounted.replace(Some(DescriptionMentions::new(page.clone(), inputs())));
                    menu().on_selection("@held", 5, 5);
                    menu().reset();
                    window.forget_calls();
                    window.take_lines();
                    draw();
                }
                "draw" => {
                    for (key, value) in values[0].as_object().unwrap() {
                        props.borrow_mut()[key] = value.clone();
                    }
                    draw();
                }
                "type" => {
                    let text = values[0].as_str().unwrap();
                    field.value.replace(text.to_owned());
                    let start = values.get(1).map_or(units(text), |_| place(1));
                    menu().on_selection(text, start, start);
                    draw();
                }
                "select" => {
                    let end = place(values.len() - 1);
                    let text = field.value.borrow().clone();
                    menu().on_selection(&text, place(0), end);
                }
                "blur" | "reset" => menu().reset(),
                "key" => {
                    // The field writes these down before the menu acts. Here the answer comes after.
                    let before = window.take_lines();
                    let is_taken = menu().on_key(values[0].as_str().unwrap());
                    let during = window.take_lines();
                    window.put_lines(before);
                    if is_taken {
                        window.note(json!(["prevented"]));
                        window.note(json!(["stopped"]));
                    }
                    window.put_lines(during);
                    draw();
                }
                "press" => {
                    let key = json!({
                        "key": values[0], "code": values[0], "ctrlKey": false, "metaKey": false,
                        "altKey": false, "shiftKey": false, "repeat": false,
                    });
                    window.send("keydown", &key);
                }
                "active" => menu().set_active_index(place(0)),
                "pick" => {
                    let entry = menu().menu().items[place(0)].clone();
                    menu().select_item(&entry);
                    draw();
                }
                "gone" => field.is_gone.set(true),
                "unmount" => {
                    drop(mounted.take());
                    window.note_listeners();
                }
                "menu" => {
                    let menu = menu().menu();
                    let paths: Vec<&str> =
                        menu.items.iter().map(|entry| entry.path.as_str()).collect();
                    let text = menu.helper_text.show();
                    window.note(json!([
                        menu.is_open,
                        paths,
                        menu.is_loading,
                        text,
                        menu.active_index
                    ]));
                    window.note_listeners();
                }
                other => panic!("no step {other}"),
            }
        })
    });
}

/// A window with no session, so a task's links have a Browser pane only when one says so.
struct NoSessions;
impl TaskBrowserStores for NoSessions {
    fn is_pop_out_window(&self) -> bool {
        false
    }
    fn is_browser_enabled(&self) -> bool {
        true
    }
    fn has_open_project(&self) -> bool {
        false
    }
    fn running_session_project_id(&self, _task_id: &str) -> Option<String> {
        None
    }
    fn is_popped_out(&self, _instance_key: &str) -> bool {
        false
    }
    fn set_detail_task_id(&self, _task_id: &str) {}
}
impl PopOutBrowsers for NoSessions {
    fn navigate_pop_out(
        &self,
        _project_id: &str,
        _owner_key: &str,
        _url: &str,
    ) -> futures_util::future::LocalBoxFuture<
        'static,
        Result<bool, kangentic_error_reporting::handled_error_copy::CaughtError>,
    > {
        Box::pin(async { Ok(false) })
    }
}

struct TaskPane(Rc<FakeWindow>, Value);
impl TerminalLinkBrowser for TaskPane {
    fn open(&self, url: &str) {
        self.0.note(json!(["pane", self.1, url]));
    }
}

fn links(window: &Rc<FakeWindow>) -> Links {
    let opens = Rc::clone(window);
    Links {
        browsers: TaskLinkBrowsers::new(
            Rc::new(NoSessions),
            Rc::new(NoSessions),
            Rc::clone(window) as _,
            Rc::clone(window) as _,
            Rc::new(RendererFailures::new(String::new)),
        ),
        config: Store::default(),
        sessions: Store::default(),
        pop_outs: Store::default(),
        projects: Store::default(),
        open_external: Rc::new(move |url| {
            drop(opens.call::<()>("shell.openExternal", &[json!(url)]));
        }),
        is_mac: false,
    }
}

#[test]
fn the_links_of_a_task() {
    check("links", |case| {
        let window = Rc::new(FakeWindow::default());
        let links = links(&window);
        let task: RefCell<Option<String>> = RefCell::default();
        let opener = || LinkOpener::new(&links, task.borrow().as_deref());
        let panes = RefCell::new(HashMap::new());
        let steps: Vec<Vec<Value>> = case.argument(0);
        play(&window, &steps, |name, values| match name {
            "mount" | "draw" => drop(task.replace(maybe_text(&values[0]))),
            "setting" => set_global_config(&links.config, &json!({ "linkClickTarget": values[0] })),
            "pane" => {
                let pane = TaskPane(Rc::clone(&window), values[0].clone());
                let task_id = values[0].as_str().unwrap();
                let held = links.browsers.register(task_id, Rc::new(pane));
                panes.borrow_mut().insert(task_id.to_owned(), held);
            }
            "pane gone" => drop(panes.borrow_mut().remove(values[0].as_str().unwrap())),
            "rows" => window.note(json!([opener().rows()])),
            "open" => {
                let held: IndexMap<String, bool> = read(&values[1]);
                let click = ClickModifiers {
                    ctrl_key: held["ctrlKey"],
                    meta_key: held["metaKey"],
                    alt_key: held["altKey"],
                    shift_key: held["shiftKey"],
                };
                opener().open(values[0].as_str().unwrap(), &click);
            }
            other => panic!("no step {other}"),
        })
    });
}

/// Keeps the trait in use for a reader of this file: an event of a test has no page behind it.
#[test]
fn an_event_of_a_test_has_no_page() {
    let window = Rc::new(FakeWindow::default());
    let shortcuts = shortcuts(&window);
    let keybinding = Keybinding::new(shortcuts, "browser.reload");
    let heard = Rc::new(Cell::new(false));
    let hears = Rc::clone(&heard);
    keybinding.update(
        Rc::new(move |event: &dyn InputEvent| {
            hears.set(event.page_event().is_none() && event.is_repeat());
        }),
        KeybindingOptions::default(),
    );
    window.send(
        "keydown",
        &json!({
            "key": "F5", "code": "F5", "ctrlKey": false, "metaKey": false, "altKey": false,
            "shiftKey": false, "repeat": true,
        }),
    );
    assert!(heard.get());
}

/// The original reads once, as it loads, whether it runs on a Mac, so no recording can change it.
#[test]
fn a_mac_has_its_own_keys() {
    let window = Rc::new(FakeWindow::default());
    let mut keys = shortcuts(&window);
    keys.is_mac = true;
    let own = json!({ "hotkeyOverrides": { "commandBar.toggle": "Mod+J" } });
    set_global_config(&keys.config, &own);
    let keybinding = Keybinding::new(keys.clone(), "commandBar.toggle");
    let notes = Rc::clone(&window);
    keybinding.update(
        Rc::new(move |_| notes.note(json!(["runs"]))),
        KeybindingOptions::default(),
    );
    let press = |held: &str| {
        let mut event = json!({
            "key": "j", "code": "KeyJ", "ctrlKey": false, "metaKey": false, "altKey": false,
            "shiftKey": false, "repeat": false,
        });
        event[held] = true.into();
        window.send("keydown", &event);
        window.take_lines()
    };
    assert!(press("ctrlKey").is_empty());
    assert_eq!(press("metaKey").last(), Some(&json!(["runs"])));
    draw_twice(
        |dom| dom.with_root_context(keys),
        || assert_eq!(use_formatted_combo("commandBar.toggle"), "\u{2318}J"),
    );
}

#[test]
fn the_hooks_of_keys_are_drawn() {
    let window = Rc::new(FakeWindow::default());
    let keys = shortcuts(&window);
    draw_twice(
        |dom| dom.with_root_context(keys),
        || {
            use_keybinding("browser.reload", |_| {}, KeybindingOptions::default());
            assert_eq!(use_effective_combo(None), "");
            assert_eq!(use_effective_combo(Some("browser.reload")), "F5");
            assert_eq!(use_formatted_combo("browser.reload"), "F5");
        },
    );

    let pages = pages_of(&window);
    draw_twice(
        |dom| dom,
        move || {
            assert!(!use_cross_project_page_showing(&pages));
            assert!(!use_app_page_showing(&pages));
        },
    );

    let navigation = mouse_navigation(&window);
    draw_twice(
        |dom| dom,
        move || {
            let guest_buttons = || Box::new(|_| kangentic_ui_stores::Subscription::new(|| {})) as _;
            use_browser_mouse_navigation(|| navigation.clone(), guest_buttons);
        },
    );

    let page = mention_page(&window);
    let inputs = MentionInputs {
        value: String::new(),
        search_cwd: None,
        disabled: false,
        field: Rc::new(Field {
            window: Rc::clone(&window),
            value: RefCell::default(),
            is_gone: Cell::new(false),
        }),
    };
    draw_twice(
        |dom| dom,
        move || {
            assert!(
                !use_description_mentions(&page, inputs.clone())
                    .menu()
                    .is_open
            )
        },
    );

    let links = links(&window);
    draw_twice(|dom| dom, move || drop(use_link_opener(&links, Some("t1"))));

    window.take_lines();
    window.note_listeners();
    assert_eq!(window.take_lines(), [json!(["listeners", []])]);
}
