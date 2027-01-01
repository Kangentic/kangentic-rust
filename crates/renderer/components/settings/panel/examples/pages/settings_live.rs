//! The controls of the settings with something behind them: `examples/original/settings-live.tsx`. What they save shows in
//! `data-saved` of the page's element.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_shared_content::keybindings::registry::get_keybinding;
use kangentic_ui_common::controls::segmented_control::SegmentedControlOption;
use kangentic_ui_common::outside::{KeybindingOptions, Outside};
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{
    Direction, DragArea, DragEvent, DragHelp, DragId, DragNews, SortableList, provide_drag_help,
};
use kangentic_ui_kit::icon::BELL;
use kangentic_ui_settings_panel::settings::keybindings::hotkey_row::HotkeyRow;
use kangentic_ui_settings_panel::settings::keybindings::key_capture_input::SaveCombo;
use kangentic_ui_settings_panel::settings::saved_list::{
    IconSquareButton, SavedItemRow, SavedItemTag, SavedListFooter,
};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardChoiceRow, CardGroupTile, CardRow, CardTile, CardToggleRow, InfoTip, SettingsCard,
};
use kangentic_ui_settings_panel::settings::settings_editor_dialog::SettingsEditorDialog;
use kangentic_ui_settings_panel::settings::shared::{
    INPUT_CLASS, Select, SelectOption, SettingTextInput,
};
use kangentic_ui_utils_board::input::dnd_accessibility::{
    DRAG_START_DISTANCE_PX, drag_instructions, sortable_role_description,
};
use kangentic_ui_utils_board::input::keybindings::{ComboEvent, matches_combo};
use wasm_bindgen::JsCast as _;

/// The shortcuts and the fields that `ui-common` takes from the app.
pub struct PageOutside;

impl Outside for PageOutside {
    fn input_class(&self) -> &'static str {
        INPUT_CLASS
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        rsx! {
            InfoTip { label, text }
        }
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        let listener = use_hook(|| Rc::new(RefCell::new(None::<Listener>)));
        let combo = self.effective_combo(action_id);
        use_effect(use_reactive!(|options, combo| {
            let hear = move |event: web_sys::Event| {
                let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else {
                    return;
                };
                let state = ComboKeyState {
                    key: key.key(),
                    code: key.code(),
                    ctrl_key: key.ctrl_key(),
                    meta_key: key.meta_key(),
                    alt_key: key.alt_key(),
                    shift_key: key.shift_key(),
                };
                if matches_combo(ComboEvent::Key(&state), &combo, false) {
                    event.prevent_default();
                    event.stop_propagation();
                    handle.call(event);
                }
            };
            let target: Option<web_sys::EventTarget> = if options.on_document {
                page::document().map(Into::into)
            } else {
                page::window().map(Into::into)
            };
            *listener.borrow_mut() = target.filter(|_| options.enabled).map(|target| {
                if options.capture {
                    Listener::capture(&target, "keydown", hear)
                } else {
                    Listener::bubble(&target, "keydown", hear)
                }
            });
        }));
    }
}

struct Help;

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, _: &DragNews) -> String {
        String::new()
    }

    fn reached_by_keyboard(&self, _: &web_sys::Element) -> bool {
        false
    }
}

/// Writes down that a control saved something.
fn save(what: &str) {
    if let Some(root) = page::document().and_then(|document| document.document_element()) {
        let saved = root.get_attribute("data-saved").unwrap_or_default();
        let _ = root.set_attribute("data-saved", &format!("{saved}[{what}]"));
    }
}

#[component]
fn Items() -> Element {
    provide_drag_help(Rc::new(Help));
    let mut names = use_signal(|| ["Review", "Fix", "Test"].map(str::to_owned).to_vec());
    let mut open = use_signal(|| None::<String>);
    let items: Vec<DragId> = names
        .read()
        .iter()
        .map(|name| name.as_str().into())
        .collect();
    let drop = move |event: DragEvent| {
        let place = |id: &DragId| names.peek().iter().position(|name| **name == **id);
        let over = event.over.and_then(|over| place(&over.id));
        if let Some((from, to)) = place(&event.active.id).zip(over)
            && from != to
        {
            let moved = array_move(&names.peek(), from, to);
            save(&moved.join(","));
            names.set(moved);
        }
    };
    rsx! {
        DragArea { collision: |input| closest_center(&input), press_distance: DRAG_START_DISTANCE_PX, on_end: drop,
            SortableList { items, direction: Direction::Vertical,
                for (index , name) in names().into_iter().enumerate() {
                    SavedItemRow {
                        key: "{name}",
                        sortable_id: name.clone(),
                        name: name.clone(),
                        glyph: rsx! {
                            Icon { icon: BELL, size: 16.0 }
                        },
                        tag: SavedItemTag::Personal,
                        open: open() == Some(name.clone()),
                        ontoggle: {
                            let name = name.clone();
                            move |()| {
                                let shown = (open() != Some(name.clone())).then(|| name.clone());
                                open.set(shown);
                            }
                        },
                        onduplicate: {
                            let name = name.clone();
                            move |()| save(&format!("duplicate {name}"))
                        },
                        onremove: {
                            let name = name.clone();
                            move |()| {
                                save(&format!("remove {name}"));
                                names.write().retain(|kept| *kept != name);
                            }
                        },
                        test_id_prefix: "prompt",
                        test_id_suffix: "{index}",
                        IconSquareButton {
                            glyph: rsx! {
                                Icon { icon: BELL, size: 16.0 }
                            },
                            selected_icon: "bell",
                            onselect: |icon| save(&format!("icon {icon}")),
                            test_id: "icon",
                        }
                    }
                }
            }
        }
        SavedListFooter {
            add_label: "Add",
            add_icon: rsx! {
                Icon { icon: BELL, size: 16.0 }
            },
            onadd: move |()| {
                let name = format!("New {}", names.peek().len());
                names.write().push(name);
            },
            add_test_id: "add",
        }
    }
}

#[component]
fn Shortcut(id: &'static str) -> Element {
    let mut own = use_signal(|| None::<String>);
    let Some(definition) = get_keybinding(id) else {
        return rsx! { "no such hotkey" };
    };
    rsx! {
        HotkeyRow {
            definition,
            effective: own().unwrap_or_else(|| definition.default_combo.to_owned()),
            is_custom: own().is_some(),
            conflict: false,
            terminal_warn: false,
            taken: false,
            oncommit: move |combo: String| {
                Box::new(move || {
                    save(&format!("{id} {combo}"));
                    own.set(Some(combo));
                }) as SaveCombo
            },
            onreset: move |()| {
                save(&format!("{id} reset"));
                own.set(None);
            },
        }
    }
}

#[component]
pub fn LiveSettings() -> Element {
    let mut is_on = use_signal(|| true);
    let mut wraps = use_signal(|| false);
    let mut group = use_signal(|| false);
    let mut size = use_signal(|| "one".to_owned());
    let mut pick = use_signal(|| "b".to_owned());
    let mut branch = use_signal(|| "main".to_owned());
    let mut edits = use_signal(|| false);
    let mut guide = use_signal(|| "Text".to_owned());
    let mut draft = use_signal(String::new);
    let bell = || {
        rsx! {
            Icon { icon: BELL, size: 16.0 }
        }
    };
    rsx! {
        div { class: "h-screen overflow-y-auto bg-surface p-4", "data-live": "true",
            div { class: "space-y-4", style: "width: 600px",
                SettingsCard {
                    icon: bell(),
                    label: "Branch",
                    checked: is_on(),
                    onchange: move |value| {
                        save(&format!("card {value}"));
                        is_on.set(value);
                    },
                    test_id: "branch-card",
                    CardRow { label: "Base", description: "Where it starts",
                        SettingTextInput {
                            value: branch(),
                            oncommit: move |value: String| {
                                save(&format!("branch {value}"));
                                branch.set(value);
                            },
                            test_id: "branch",
                            aria_label: "Base branch",
                        }
                    }
                }
                SettingsCard { icon: bell(), label: "Look", info: "More of it",
                    CardRow { label: "Pick", description: "One of two",
                        Select {
                            value: pick(),
                            options: vec![SelectOption::new("a", "A"), SelectOption::new("b", "B")],
                            onchange: move |value: String| {
                                save(&format!("pick {value}"));
                                pick.set(value);
                            },
                            "data-testid": "pick",
                        }
                    }
                    CardChoiceRow {
                        label: "Size",
                        description: "How big",
                        options: vec![
                            SegmentedControlOption::new("one".to_owned(), "One"),
                            SegmentedControlOption::new("two".to_owned(), "Two"),
                        ],
                        value: size(),
                        onchange: move |value: String| {
                            save(&format!("size {value}"));
                            size.set(value);
                        },
                        test_id: "size",
                    }
                    CardToggleRow {
                        label: "Wrap",
                        description: "Long lines",
                        checked: wraps(),
                        onchange: move |value| {
                            save(&format!("wrap {value}"));
                            wraps.set(value);
                        },
                    }
                    CardGroupTile {
                        label: "Tasks",
                        count: 2,
                        open: group(),
                        ontoggle: move |()| group.toggle(),
                        test_id: "group",
                        p { "Inside" }
                    }
                }
                SettingsCard { icon: bell(), label: "Prompts", Items {} }
                SettingsCard { icon: bell(), label: "Hotkeys",
                    Shortcut { id: "settings.toggle" }
                    Shortcut { id: "stats.toggle" }
                }
                CardTile {
                    button {
                        "data-testid": "edit",
                        onclick: move |_| {
                            draft.set(guide());
                            edits.set(true);
                        },
                        "Edit"
                    }
                }
                if edits() {
                    SettingsEditorDialog {
                        title: "Guide",
                        icon: bell(),
                        discard_message: "It is lost.",
                        dirty: draft() != guide(),
                        onsave: move |()| {
                            save(&format!("guide {draft}"));
                            guide.set(draft());
                        },
                        onclose: move |()| {
                            save("closed");
                            edits.set(false);
                        },
                        test_id: "guide",
                        textarea {
                            "data-testid": "guide-text",
                            value: "{draft}",
                            oninput: move |event| draft.set(event.value()),
                        }
                    }
                }
            }
        }
    }
}
