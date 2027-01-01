//! What the settings are made of, by the names of `fixtures/record/settings-pieces.tsx`. The tests use it too.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::keybindings::registry::get_keybinding;
use kangentic_ui_common::controls::segmented_control::SegmentedControlOption;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{
    Direction, DragArea, DragHelp, DragId, DragNews, SortableList, provide_drag_help,
};
use kangentic_ui_kit::icon::BELL;
use kangentic_ui_settings_panel::settings::keybindings::hotkey_row::HotkeyRow;
use kangentic_ui_settings_panel::settings::keybindings::key_capture_input::{
    KeyCaptureInput, SaveCombo,
};
use kangentic_ui_settings_panel::settings::keybindings::key_combo::KeyCombo;
use kangentic_ui_settings_panel::settings::keybindings::os_hotkey_banner::OsHotkeyBanner;
use kangentic_ui_settings_panel::settings::saved_list::{
    IconSquareButton, SavedItemRow, SavedItemTag, SavedListFooter,
};
use kangentic_ui_settings_panel::settings::settings_card::{
    CardAddRow, CardAttachedLine, CardChoiceRow, CardGroupTile, CardLink, CardLinkRow, CardRow,
    CardSource, CardSourceList, CardSourceToggle, CardSourceTone, CardStatusRow, CardStatusTone,
    CardTableHeads, CardTableRow, CardTile, CardToggleRow, SettingsCard,
};
use kangentic_ui_settings_panel::settings::settings_editor_dialog::SettingsEditorDialog;
use kangentic_ui_settings_panel::settings::settings_search::SettingsSearchProvider;
use kangentic_ui_settings_panel::settings::shared::{
    NoSearchResults, ReportedError, Select, SelectOption, SettingTextInput, SettingTextInputKind,
    ToggleSwitch,
};
use kangentic_ui_utils_board::input::dnd_accessibility::{
    drag_instructions, sortable_role_description,
};

/// The words of the app's drags, `DND_ACCESSIBILITY`.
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

/// How a hotkey of the list differs from an untouched one.
#[derive(Clone, Copy, PartialEq, Default)]
struct State {
    effective: Option<&'static str>,
    is_custom: bool,
    conflict: bool,
    terminal_warn: bool,
    taken: bool,
}

#[component]
fn Hotkey(id: &'static str, #[props(default)] state: State) -> Element {
    let Some(definition) = get_keybinding(id) else {
        return rsx! { "no such hotkey" };
    };
    rsx! {
        HotkeyRow {
            definition,
            effective: state.effective.unwrap_or(definition.default_combo),
            is_custom: state.is_custom,
            conflict: state.conflict,
            terminal_warn: state.terminal_warn,
            taken: state.taken,
            oncommit: |_| Box::new(|| {}) as SaveCombo,
            onreset: |()| {},
        }
    }
}

#[component]
fn Saved(
    name: &'static str,
    tag: SavedItemTag,
    #[props(default)] open: bool,
    #[props(default)] disabled: bool,
    #[props(default)] unsaved: bool,
) -> Element {
    provide_drag_help(Rc::new(Help));
    rsx! {
        DragArea { collision: |input| closest_center(&input), press_distance: 5.0,
            SortableList { items: vec![DragId::from("first")], direction: Direction::Vertical,
                SavedItemRow {
                    sortable_id: "first",
                    name,
                    name_placeholder: "New prompt",
                    glyph: bell(),
                    tag,
                    open,
                    disabled,
                    unsaved,
                    ontoggle: |()| {},
                    onduplicate: |()| {},
                    onremove: |()| {},
                    test_id_prefix: "prompt",
                    test_id_suffix: "0",
                    p { "Its fields" }
                }
            }
        }
    }
}

/// The search for "font", which found this one setting.
#[component]
fn Search(found: &'static str, children: Element) -> Element {
    rsx! {
        SettingsSearchProvider { query: "font", matching_ids: Rc::new([found].into()), {children} }
    }
}

fn bell() -> Element {
    rsx! {
        Icon { icon: BELL, size: 16.0 }
    }
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

fn choices() -> Vec<SegmentedControlOption<String>> {
    vec![
        SegmentedControlOption::new("one".to_owned(), "One"),
        SegmentedControlOption::new("two".to_owned(), "Two"),
    ]
}

fn links(count: usize) -> Vec<CardLink> {
    let links = [
        ("Docs", "https://example.com/docs"),
        ("Terms", "https://example.com/terms"),
    ];
    let links = links.map(|(label, href)| CardLink {
        label: label.to_owned(),
        href: href.to_owned(),
    });
    links.into_iter().take(count).collect()
}

#[component]
fn Sources() -> Element {
    let onchange = use_callback(|_: bool| {});
    let line = |label: &str, value: Option<&str>, tone| CardSource {
        label: label.to_owned(),
        value: value.map(str::to_owned),
        tone,
        ..CardSource::default()
    };
    let toggle = |checked, test_id: Option<&str>| CardSourceToggle {
        checked,
        onchange,
        test_id: test_id.map(str::to_owned),
    };
    let lines = vec![
        CardSource {
            info: some("What it reads"),
            test_id: some("tasks"),
            ..line("Tasks", Some("12 found"), CardSourceTone::Neutral)
        },
        CardSource {
            toggle: Some(toggle(true, Some("commits-toggle"))),
            test_id: some("commits"),
            ..line("Commits", Some("Done"), CardSourceTone::Ready)
        },
        CardSource {
            toggle: Some(toggle(false, None)),
            ..line("Files", Some("Off"), CardSourceTone::Muted)
        },
        CardSource {
            problem: some("2 failed"),
            percent: Some(66.6),
            progress_label: some("Pages"),
            ..line("Pages", Some("3 left"), CardSourceTone::Caution)
        },
        CardSource {
            problem: some("2 failed"),
            ..line("Mails", None, CardSourceTone::Caution)
        },
        line("Calls", Some("5 left"), CardSourceTone::Caution),
        CardSource {
            problem: some("x"),
            percent: Some(4.0),
            requirement: some("Needs an index"),
            ..line("Chats", Some("1"), CardSourceTone::Caution)
        },
    ];
    rsx! {
        CardSourceList { test_id: "sources", lines }
    }
}

#[component]
fn SourcesToRead() -> Element {
    let onchange = use_callback(|_: bool| {});
    let lines = vec![
        CardSource {
            label: "Tasks".to_owned(),
            value: some("12 found"),
            ..CardSource::default()
        },
        CardSource {
            label: "Files".to_owned(),
            toggle: Some(CardSourceToggle {
                checked: false,
                onchange,
                test_id: None,
            }),
            ..CardSource::default()
        },
    ];
    rsx! {
        CardSourceList { read_only: true, lines }
    }
}

/// A line that says 80, for a toggle.
fn at(search_id: Option<&str>) -> CardAttachedLine {
    CardAttachedLine {
        label: "At".to_owned(),
        search_id: search_id.map(str::to_owned),
        control: rsx! { u { "80" } },
    }
}

/// A card or something for one.
#[component]
fn CardPiece(name: String) -> Element {
    match name.as_str() {
        "card" => rsx! { SettingsCard { icon: bell(), label: "Sounds" } },
        "card with all" => rsx! {
            SettingsCard {
                icon: bell(),
                label: "Sounds",
                description: "Plays one.",
                search_id: "sounds",
                info: "More of it",
                requirement: "Needs a speaker",
                tag: "Beta",
                header_action: rsx! { b { "Go" } },
                title_adornment: rsx! { i { "new" } },
                CardTile { class: "flex", test_id: "tile", "Inside" }
            }
        },
        "card with a switch" => rsx! {
            SettingsCard {
                icon: bell(),
                label: "Sounds",
                search_id: "sounds",
                checked: true,
                onchange: |_| {},
                header_action: rsx! { b { "Go" } },
                test_id: "own",
                p { "Inside" }
            }
        },
        "card with a switch that is off" => rsx! {
            SettingsCard { icon: bell(), label: "Sounds", checked: false, onchange: |_| {} }
        },
        "card that waits" => {
            rsx! { SettingsCard { icon: bell(), label: "Sounds", placeholder: true } }
        }
        "card found by a setting in it" => rsx! {
            Search { found: "b",
                SettingsCard { icon: bell(), label: "Sounds", search_id: "a", search_ids: vec!["b".to_owned()] }
            }
        },
        "card that is not found" => rsx! {
            Search { found: "c",
                SettingsCard { icon: bell(), label: "Sounds", search_id: "a", search_ids: vec!["b".to_owned()] }
            }
        },
        "add row" => rsx! { CardAddRow { onclick: |()| {}, test_id: "add", "Add one" } },
        "add row that is off" => {
            rsx! { CardAddRow { onclick: |()| {}, disabled: true, "Add one" } }
        }
        "group open" => rsx! {
            CardGroupTile { label: "Tasks", count: 12, open: true, ontoggle: |()| {}, test_id: "group", p { "Inside" } }
        },
        "group shut" => rsx! {
            CardGroupTile { label: "Tasks", count: 0, open: false, ontoggle: |()| {}, p { "Inside" } }
        },
        "status" => rsx! { CardStatusRow { label: "Model", value: "Not there", test_id: "model" } },
        "status ready" => rsx! {
            CardStatusRow {
                label: "Model",
                value: "Ready",
                tone: CardStatusTone::Ready,
                percent: 100.0,
                progress_label: "Loading",
                test_id: "model",
                value_test_id: "own",
            }
        },
        "status caution" => rsx! {
            CardStatusRow { label: "Model", value: "Slow", tone: CardStatusTone::Caution, percent: 33.4 }
        },
        "status failure" => rsx! {
            CardStatusRow { label: "Model", value: "Gone", tone: CardStatusTone::Failure, percent: -3.0 }
        },
        "one link" => {
            rsx! { CardLinkRow { label: "Read", links: links(1), onopen: |_| {}, test_id: "links" } }
        }
        "two links" => rsx! { CardLinkRow { label: "Read", links: links(2), onopen: |_| {} } },
        "sources" => rsx! { Sources {} },
        "sources to read" => rsx! { SourcesToRead {} },
        _ => rsx! { RowPiece { name } },
    }
}

/// A row of a card.
#[component]
fn RowPiece(name: String) -> Element {
    match name.as_str() {
        "row" => rsx! {
            CardRow { label: "Shell", description: "Which one", search_id: "shell", input { r#type: "text" } }
        },
        "row in one line" => rsx! {
            CardRow {
                label: "Shell",
                description: "Which one",
                label_trailing: rsx! { i { "new" } },
                trailing: rsx! { b { "Go" } },
                inline: true,
                u { "Pick" }
            }
        },
        "row that is not found" => rsx! {
            Search { found: "font",
                CardRow { label: "Shell", description: "Which one", search_id: "shell", u { "Pick" } }
            }
        },
        "table heads" => rsx! {
            CardTableHeads {
                label: "Event",
                switch_columns: vec!["Desktop".to_owned(), "Toast".to_owned()],
                side: "Sound",
            }
        },
        "table row" => rsx! {
            CardTableRow {
                label: "Crash",
                description: "When it ends",
                search_id: "crash",
                switches: vec![rsx! { b { "1" } }, rsx! { b { "2" } }],
                side: rsx! { u { "None" } },
                footer: rsx! { p { "Below" } },
            }
        },
        "choice" => rsx! {
            CardChoiceRow {
                label: "Size",
                description: "How big",
                search_id: "size",
                options: choices(),
                value: "two".to_owned(),
                onchange: |_| {},
                test_id: "size-choice",
            }
        },
        "choice with its words" => rsx! {
            CardChoiceRow {
                label: "Size",
                description: "How big",
                inline_description: true,
                options: choices(),
                value: "one".to_owned(),
                onchange: |_| {},
                p { "Below" }
            }
        },
        "toggle" => rsx! {
            CardToggleRow { label: "Wrap", description: "Long lines", search_id: "wrap", checked: true, onchange: |_| {} }
        },
        "toggle with its words" => rsx! {
            CardToggleRow {
                label: "Wrap",
                description: "Long lines",
                checked: false,
                onchange: |_| {},
                inline_description: true,
                nested: true,
                label_trailing: rsx! { i { "new" } },
            }
        },
        "toggle that is off" => rsx! {
            CardToggleRow { label: "Wrap", description: "Long lines", checked: true, onchange: |_| {}, disabled: true }
        },
        "toggle with a line" => rsx! {
            CardToggleRow {
                label: "Wrap",
                description: "Long lines",
                search_id: "wrap",
                checked: true,
                onchange: |_| {},
                attached: at(Some("at")),
            }
        },
        "toggle with a line, further in" => rsx! {
            CardToggleRow {
                label: "Wrap",
                description: "Long lines",
                checked: true,
                onchange: |_| {},
                nested: true,
                disabled: true,
                attached: at(None),
            }
        },
        "toggle found by its line" => rsx! {
            Search { found: "at",
                CardToggleRow {
                    label: "Wrap",
                    description: "Long lines",
                    search_id: "wrap",
                    checked: true,
                    onchange: |_| {},
                    attached: at(Some("at")),
                }
            }
        },
        _ => rsx! { HotkeyPiece { name } },
    }
}

/// A shortcut, or an item of a list.
#[component]
fn HotkeyPiece(name: String) -> Element {
    match name.as_str() {
        "hotkey" => rsx! { Hotkey { id: "settings.toggle" } },
        "hotkey of the user" => rsx! {
            Hotkey {
                id: "settings.toggle",
                state: State { effective: Some("Mouse:Middle+Mouse:Back"), is_custom: true, ..State::default() },
            }
        },
        "hotkey in conflict" => rsx! {
            Hotkey {
                id: "settings.toggle",
                state: State { effective: None, is_custom: true, conflict: true, taken: true, terminal_warn: true },
            }
        },
        "hotkey of another app" => rsx! {
            Hotkey {
                id: "stats.toggle",
                state: State { is_custom: true, taken: true, terminal_warn: true, ..State::default() },
            }
        },
        "hotkey the terminal takes" => rsx! {
            Hotkey {
                id: "stats.toggle",
                state: State { effective: Some(""), is_custom: true, terminal_warn: true, ..State::default() },
            }
        },
        "hotkey that stays" => rsx! { Hotkey { id: "description.bold" } },
        "no combo" => rsx! { KeyCombo { combo: "" } },
        "combo with an arrow" => rsx! { KeyCombo { combo: "Mod+Alt+ArrowLeft" } },
        "capture" => {
            rsx! { KeyCaptureInput { combo: "Mod+K", oncommit: |_| Box::new(|| {}) as SaveCombo } }
        }
        "banner" => rsx! { OsHotkeyBanner {} },
        "banner with all" => rsx! {
            OsHotkeyBanner { action: rsx! { b { "Reset" } }, status: rsx! { p { "2 taken" } } }
        },
        "saved item" => rsx! { Saved { name: "Review", tag: SavedItemTag::BuiltIn } },
        "saved item, open" => rsx! { Saved { name: "", tag: SavedItemTag::Team, open: true } },
        "saved item, new" => {
            rsx! { Saved { name: "Review", tag: SavedItemTag::Personal, unsaved: true } }
        }
        "saved item, off" => {
            rsx! { Saved { name: "Review", tag: SavedItemTag::Personal, disabled: true } }
        }
        "icon button" => rsx! {
            IconSquareButton { glyph: bell(), selected_icon: "bell", onselect: |_| {}, test_id: "icon" }
        },
        "list footer" => rsx! {
            SavedListFooter { add_label: "Add", add_icon: bell(), onadd: |()| {}, add_test_id: "add" }
        },
        "list footer with two" => rsx! {
            SavedListFooter {
                add_label: "Add",
                add_icon: bell(),
                onadd: |()| {},
                add_test_id: "add",
                disabled: true,
                secondary: rsx! { b { "Presets" } },
            }
        },
        _ => rsx! { FieldPiece { name } },
    }
}

/// A field, or a text in the place of one.
#[component]
fn FieldPiece(name: String) -> Element {
    match name.as_str() {
        "editor" => rsx! {
            SettingsEditorDialog {
                title: "Guide",
                icon: bell(),
                discard_message: "It is lost.",
                dirty: true,
                onsave: |()| {},
                onclose: |()| {},
                test_id: "guide",
                textarea { "Text" }
            }
        },
        "select" => rsx! {
            Select {
                value: "b",
                options: vec![SelectOption::new("a", "A"), SelectOption::new("b", "B")],
                onchange: |_| {},
                "data-testid": "pick",
            }
        },
        "select with an icon" => rsx! {
            Select {
                value: "a",
                options: vec![SelectOption::new("a", "A")],
                onchange: |_| {},
                disabled: true,
                class: "own",
                leading_icon: bell(),
                chevron_size: 14.0,
                chevron_class: "right-2",
                wrapper_class: "w-40",
            }
        },
        "switch" => {
            rsx! { ToggleSwitch { checked: true, onchange: |_| {}, aria_label: "Wrap", test_id: "wrap" } }
        }
        "switch that is off" => rsx! {
            ToggleSwitch {
                checked: false,
                onchange: |_| {},
                disabled: true,
                tip: "Why",
                disabled_reason: "Not now",
                read_only: true,
            }
        },
        "text field" => rsx! {
            SettingTextInput {
                value: "main",
                oncommit: |_| {},
                placeholder: "Branch",
                aria_label: "Base branch",
                test_id: "branch",
                class: "font-mono",
            }
        },
        "password field" => rsx! {
            SettingTextInput { value: "", oncommit: |_| {}, kind: SettingTextInputKind::Password, disabled: true }
        },
        "reported error" => rsx! { ReportedError { error: "could not start", test_id: "why" } },
        "nothing found" => rsx! { NoSearchResults { query: "zzz" } },
        _ => rsx! { "no such piece" },
    }
}

/// One of them by its name.
#[component]
pub fn Piece(name: String) -> Element {
    rsx! {
        CardPiece { name }
    }
}
