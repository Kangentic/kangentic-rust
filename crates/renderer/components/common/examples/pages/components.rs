//! Every component of the crate on one page. `../original/main.tsx` is the same page made of the original's
//! components: each `Case` has its name, its order and its data there.

use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use futures_util::FutureExt;
use indexmap::{IndexMap, IndexSet};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AgentSummarizeResult, AppConfigBacklogPriority, Is, IssueTracker, Number, OrUnknown,
    PRMergeReadiness, PRState, SshConfigHost, SwimlaneRole, TaskIssueLink,
};
use kangentic_ui_common::backlog::priority_badge::{PriorityBadge, PriorityBadgeVariant};
use kangentic_ui_common::backlog::priority_meter::PriorityMeter;
use kangentic_ui_common::backlog::task_pills::{TaskPills, TaskPillsSize};
use kangentic_ui_common::badges::count_badge::{
    CountBadge, CountBadgeSize, CountBadgeTone, CountBadgeVariant,
};
use kangentic_ui_common::badges::icon_badge::{IconBadge, IconBadgeKind, IconBadgePlacement};
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::badges::isolated_badge::{IsolatedBadge, IsolatedIcon};
use kangentic_ui_common::badges::optional_tag::OptionalTag;
use kangentic_ui_common::badges::pill::{
    LabelPillItems, LabelPillSize, PillJustify, PillShape, PillSize,
};
use kangentic_ui_common::badges::pr_link::{PrCardRow, PrLink, PrLinkVariant, PrOpenButton};
use kangentic_ui_common::badges::stack_chevron::StackChevron;
use kangentic_ui_common::choice_card::ChoiceCard;
use kangentic_ui_common::column_picker::{ColumnPicker, ColumnPickerChoice, LeadingOption};
use kangentic_ui_common::controls::button_group::{
    ButtonGroup, ButtonGroupOption, ButtonGroupSize,
};
use kangentic_ui_common::controls::external_link_button::ExternalLinkButton;
use kangentic_ui_common::controls::header_action_button::{HeaderActionButton, HeaderActionSize};
use kangentic_ui_common::controls::kebab_menu::{
    KebabMenu, KebabMenuCheckItem, KebabMenuDivider, KebabMenuItem,
};
use kangentic_ui_common::controls::number_stepper::NumberStepper;
use kangentic_ui_common::controls::segmented_control::{
    SegmentedControl, SegmentedControlGround, SegmentedControlOption,
};
use kangentic_ui_common::controls::tabs::{TabItem, Tabs, TabsFit};
use kangentic_ui_common::dialogs::attachment_chip_strip::{
    AttachmentChipItem, AttachmentChipStrip,
};
use kangentic_ui_common::dialogs::base_dialog::{
    BaseDialog, DialogFooterActions as PlainFooterActions, DialogSaveAction,
};
use kangentic_ui_common::dialogs::confirm_dialog::{
    ConfirmDialog, ConfirmVariant, SecondaryAction,
};
use kangentic_ui_common::dialogs::dialog_footer_actions::DialogFooterActions;
use kangentic_ui_common::dialogs::dialog_maximize::MaximizeToggleButton;
use kangentic_ui_common::dialogs::image_compress::{
    compress_clipboard_image, encode_image_file_as_png,
};
use kangentic_ui_common::dialogs::maximize_on_double_click::MaximizeOnDoubleClick;
use kangentic_ui_common::dialogs::priority_labels_row::PriorityLabelsRow;
use kangentic_ui_common::failures::error_boundary::ErrorBoundary;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_common::failures::root_restart_failure::RootRestartFailure;
use kangentic_ui_common::fields::field::Field;
use kangentic_ui_common::fields::label_input::LabelInput;
use kangentic_ui_common::fields::setting_text::SettingText;
use kangentic_ui_common::fields::template_text_field::TemplateTextField;
use kangentic_ui_common::fields::template_variable_picker::{
    TemplateVariable, TemplateVariablePicker,
};
use kangentic_ui_common::host_address_input::HostAddressInput;
use kangentic_ui_common::issue_links::issue_chip::{IssueChip, IssueChipVariant};
use kangentic_ui_common::layout::centered_spinner::CenteredSpinner;
use kangentic_ui_common::layout::data_table::{
    ColumnAlign, DataTable, DataTableColumn, DataTableColumnGroup, SortValue, TableFn,
};
use kangentic_ui_common::layout::disclosure_section::DisclosureSection;
use kangentic_ui_common::marks::ACTIVITY_MARK_NAMES;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::marks::brand_mark::BrandMark;
use kangentic_ui_common::marks::swimlane_icons::{
    ColumnGlyph, ColumnIcon, RegistryIcon, ShortcutGlyph,
};
use kangentic_ui_common::marks::vendor_mark::{AgentLogo, ArtifactPlatformLogo};
use kangentic_ui_common::messages::{OpenExternal, SetFocused, Summarize, TrackRendererError};
use kangentic_ui_common::outside::{use_outside, use_outside_provider};
use kangentic_ui_common::overlays::launch_overlay::LaunchOverlay;
use kangentic_ui_common::overlays::tooltip::{TooltipHeader, TooltipRow};
use kangentic_ui_common::page::{self, WebEvent};
use kangentic_ui_common::pickers::glyph_picker::{GlyphPicker, GlyphPickerChoice};
use kangentic_ui_common::pickers::multi_select_dropdown::{
    MultiSelectAlign, MultiSelectDropdown, MultiSelectOption,
};
use kangentic_ui_common::pickers::projects_picker::{ProjectsPicker, ProjectsPickerItem};
use kangentic_ui_common::pickers::toolbar_search_filter::{
    ToolbarControlCollapse, ToolbarSearchFilter,
};
use kangentic_ui_common::qr_image::QrImage;
use kangentic_ui_common::tab_focus::tab_focus;
use kangentic_ui_common::text::description_editor::DescriptionEditor;
use kangentic_ui_common::text::markdown_renderer::{
    Answer, ColorScheme, MarkdownDocumentOptions, MarkdownRenderer,
};
use kangentic_ui_common::text::name_from_prompt_button::NameFromPromptButton;
use kangentic_ui_common::toggle_card::{ToggleCard, ToggleIndicator};
use kangentic_ui_common::{Draw, Pill, Tooltip};
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{
    Direction, DragArea, DragEvent, DragHelp, DragId, DragNews, DragOverlay, Over, SortableList,
    provide_drag_help,
};
use kangentic_ui_kit::icon::{INBOX, PENCIL, TRASH_2};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_utils_board::input::dnd_accessibility::{
    DRAG_START_DISTANCE_PX, DragOver, drag_cancelled_text, drag_dropped_text, drag_instructions,
    drag_moved_text, drag_started_text, sortable_role_description,
};
use kangentic_ui_utils_text::tasks::template_vars::SHORTCUT_TEMPLATE_VARS;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use crate::outside::Example;

const MARKDOWN: &str = "# Heading

Some **bold**, *leaning* and `code` text with [a link](https://example.com).

- one
- two
  1. inner

- [x] done
- [ ] open

> A quote

| Name | Count |
| :--- | ---: |
| a | 1 |

```ts
const answer = 42;
```

---

~~gone~~ https://example.com/path.";

const DOCUMENT: &str = r##"<h1 align="center">Sample</h1>

<p align="center"><a href="#a-list">To the list</a> and <img src="images/shot.png" alt="A shot" width="16"></p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/dark.png">
  <img src="images/light.png" alt="Of the theme" width="16">
</picture>

## A list

- [listed](docs/menu.md#top), [not listed](docs/other.md) and [on the web](https://example.com)
- ![gone](images/gone.png) with a note[^1]

> [!NOTE]
> Worth knowing.

> [!WARNING]
> Worth more.

<details><summary>More</summary><div>Inside <kbd>Ctrl</kbd> H<sub>2</sub>O</div></details>

```ts
const answer = 42;
```

```
plain
```

[^1]: The note."##;

const TOOLBAR_ROW_CLASS: &str = "@container group/toolbar";
const FILTER_CONTROL: ToolbarControlCollapse = ToolbarControlCollapse {
    button: "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:w-9 group-data-[collapse-filters]/toolbar:h-[34px] group-data-[collapse-filters]/toolbar:px-0",
    label: "group-data-[collapse-filters]/toolbar:hidden",
    button_with_count: Some(
        "shrink-0 justify-center px-3 group-data-[collapse-filters]/toolbar:h-[34px] group-data-[collapse-filters]/toolbar:px-2",
    ),
};

fn texts(list: &[&str]) -> Vec<String> {
    list.iter().map(|text| (*text).to_owned()).collect()
}

fn label_colors() -> IndexMap<String, String> {
    [("bug", "#ef4444"), ("docs", "#3b82f6")]
        .map(|(label, color)| (label.to_owned(), color.to_owned()))
        .into()
}

fn all_labels() -> Vec<String> {
    texts(&["bug", "design", "docs", "performance"])
}

fn small() -> Element {
    small_icon(INBOX)
}

fn small_icon(icon: IconData) -> Element {
    rsx! {
        Icon { icon, size: 14.0 }
    }
}

/// One component or a few of a kind.
#[component]
fn Case(name: &'static str, #[props(default = 640)] width: u32, children: Element) -> Element {
    rsx! {
        section { "data-case": name, style: "position: relative; width: {width}px; padding: 16px;", {children} }
    }
}

#[component]
fn Row(children: Element) -> Element {
    rsx! {
        div { style: "display: flex; flex-wrap: wrap; align-items: center; gap: 8px;", {children} }
    }
}

/// What a component said last, as text.
#[component]
fn Said(text: String) -> Element {
    rsx! {
        output { style: "display: block;", {text} }
    }
}

#[component]
fn Document() -> Element {
    let mut said = use_signal(String::new);
    let address = page::window().and_then(|window| window.location().search().ok());
    let is_dark = !address.is_some_and(|address| address.contains("theme=light"));
    let document_options = MarkdownDocumentOptions {
        base_file_path: "README.md".to_owned(),
        color_scheme: if is_dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        },
        is_file_listed: use_callback(|path: String| path == "docs/menu.md"),
        open_file: use_callback(move |(path, anchor): (String, Option<String>)| {
            said.set(format!(
                "open {path} {}",
                anchor.as_deref().unwrap_or("null")
            ));
        }),
        scroll_to_anchor: use_callback(move |anchor: String| said.set(format!("scroll {anchor}"))),
        load_image: use_callback(|path: String| -> Answer {
            async move { Ok((path != "images/gone.png").then(|| PIXEL.to_owned())) }.boxed_local()
        }),
        highlight: use_callback(|(code, language): (String, String)| -> Answer {
            let html = format!("<span style=\"color: #3b82f6\">{code}</span>");
            async move { Ok((language == "ts").then_some(html)) }.boxed_local()
        }),
    };
    rsx! {
        Case { name: "document",
            MarkdownRenderer { content: DOCUMENT, document_options }
            Said { text: said() }
        }
    }
}

/// What becomes of a picture that is picked.
#[component]
fn Pictures() -> Element {
    let mut said = use_signal(String::new);
    let outside = use_outside();
    let onchange = move |event: FormEvent| {
        let field = event.web().and_then(|event| event.target());
        let field = field.and_then(|field| field.dyn_into::<HtmlInputElement>().ok());
        let Some(file) = field.and_then(|field| field.files()?.get(0)) else {
            return;
        };
        let outside = outside.clone();
        spawn(async move {
            let kept = compress_clipboard_image(&*outside, file.clone()).await;
            let png = encode_image_file_as_png(&file).await;
            let png = png.map_or("none none".to_owned(), |png| {
                let sum: u64 = png.iter().map(|byte| u64::from(*byte)).sum();
                format!("{} {sum}", png.len())
            });
            let (file, compressed) = (kept.file, kept.compressed);
            said.set(format!(
                "{} {} {} {compressed} {png}",
                file.name(),
                file.type_(),
                file.size()
            ));
        });
    };
    rsx! {
        Case { name: "pictures",
            input { r#type: "file", "data-testid": "picture", onchange }
            Said { text: said() }
        }
    }
}

#[component]
fn Marks() -> Element {
    let sizes = [
        PillSize::Xs,
        PillSize::Sm,
        PillSize::Md,
        PillSize::Lg,
        PillSize::Card,
    ];
    let kinds = [
        IconBadgeKind::Problems,
        IconBadgeKind::Ready,
        IconBadgeKind::Uncommitted,
        IconBadgeKind::Unpushed,
        IconBadgeKind::Running,
        IconBadgeKind::Idle,
        IconBadgeKind::Attention,
    ];
    let column = |icon: Option<&str>, role: Option<SwimlaneRole>| ColumnIcon {
        icon: icon.map(str::to_owned),
        role: role.map(OrUnknown::Known),
    };
    rsx! {
        Case { name: "marks",
            Row {
                for mark in ACTIVITY_MARK_NAMES {
                    ActivityMark { key: "{mark.as_str()}", mark, size: 20.0, class: "text-active" }
                }
                ActivityMark { mark: ACTIVITY_MARK_NAMES[0], label: "Idle" }
                BrandMark { class: "w-8 h-8" }
                BrandMark { class: "w-8 h-8", mono: true }
                AgentLogo { agent: "claude", label: "An agent" }
                AgentLogo { agent: "codex" }
                AgentLogo { agent: "nobody" }
                ArtifactPlatformLogo { platform_id: "github" }
                ArtifactPlatformLogo { platform_id: "figma", size: 20.0, label: "Figma" }
                ArtifactPlatformLogo {}
            }
        }
        Case { name: "column-icons",
            Row {
                ColumnGlyph { column: column(Some("rocket"), None), size: 18.0, color: "#f97316" }
                ColumnGlyph { column: column(None, Some(SwimlaneRole::Todo)), size: 18.0 }
                ColumnGlyph { column: column(None, None), size: 18.0, color: "#22c55e" }
                ColumnGlyph { column: column(None, None), size: 12.0 }
                RegistryIcon { name: "circle-check-big", size: 16.0 }
                RegistryIcon { name: "no-such-icon", fallback: INBOX, size: 16.0 }
                ShortcutGlyph { size: 16.0 }
                ShortcutGlyph { name: "play", size: 16.0, class: "text-accent-fg" }
            }
        }
        Case { name: "badges",
            Row {
                CountBadge { count: 21 }
                CountBadge { count: 3, variant: CountBadgeVariant::Solid, size: CountBadgeSize::Xs }
                CountBadge { count: 12, variant: CountBadgeVariant::Solid, tone: CountBadgeTone::Danger }
                for kind in kinds {
                    span { key: "{kind.as_str()}", style: "position: relative; width: 20px; height: 20px;",
                        IconBadge { kind }
                    }
                }
                IconBadge { kind: IconBadgeKind::Ready, placement: IconBadgePlacement::Tip }
                IconSlot { size: 18.0, {small()} }
                StackChevron {}
                OptionalTag {}
                IsolatedIcon { size: 14.0 }
                IsolatedBadge {}
                ToggleIndicator { checked: true }
                ToggleIndicator { checked: false }
            }
        }
        Case { name: "pills",
            Row {
                for (place, size) in sizes.into_iter().enumerate() {
                    Pill { key: "{place}", size, class: "bg-surface-hover", {"Text"} }
                }
                Pill { size: PillSize::Icon, class: "bg-surface-hover", {small()} }
                Pill { shape: PillShape::Square, justify: PillJustify::Start, onclick: |_| {}, class: "bg-surface-hover",
                    {small()}
                    {"Go"}
                }
                Pill { onclick: |_| {}, disabled: true, class: "bg-surface-hover", {"Off"} }
                LabelPillItems { labels: texts(&["bug", "design"]), label_colors: label_colors() }
                LabelPillItems { labels: texts(&["bug", "design"]), label_colors: label_colors(), size: LabelPillSize::Card }
            }
        }
        Case { name: "priorities",
            Row {
                for priority in [0, 1, 2, 3, 4, 9] {
                    PriorityBadge { key: "{priority}", priority, show_none: true }
                }
                PriorityBadge { priority: 3, variant: PriorityBadgeVariant::Bare }
                PriorityBadge { priority: 3, variant: PriorityBadgeVariant::Inline }
                PriorityMeter { level: 2, level_count: 5, color: "#f59e0b" }
                TaskPills { priority: 2, labels: texts(&["bug", "design"]), label_colors: label_colors() }
                TaskPills { priority: 4, labels: texts(&["docs"]), label_colors: label_colors(), size: TaskPillsSize::Card }
            }
        }
        Case { name: "waiting",
            CenteredSpinner { class: "h-20" }
        }
        Case { name: "launch",
            div { style: "position: relative; height: 160px;",
                LaunchOverlay { label: "Starting the agent" }
            }
        }
        Case { name: "markdown",
            MarkdownRenderer { content: MARKDOWN }
        }
        Document {}
        Case { name: "qr",
            QrImage { value: "https://example.com/pair?code=123456", alt: "A code", test_id: "qr" }
        }
    }
}

fn views() -> Vec<SegmentedControlOption<&'static str>> {
    vec![
        SegmentedControlOption {
            icon: Some(small()),
            test_id: Some("view-board".to_owned()),
            tip: Some("The columns".to_owned()),
            ..SegmentedControlOption::new("board", "Board")
        },
        SegmentedControlOption {
            aria_label: Some("Backlog, 7".to_owned()),
            trailing: Some(rsx! {
                CountBadge { count: 7 }
            }),
            test_id: Some("view-backlog".to_owned()),
            ..SegmentedControlOption::new("backlog", "Backlog")
        },
        SegmentedControlOption {
            disabled: true,
            disabled_reason: Some("Not now".to_owned()),
            test_id: Some("view-off".to_owned()),
            ..SegmentedControlOption::new("off", "Off")
        },
    ]
}

fn tabs() -> Vec<TabItem> {
    let tab = |id: &str, label: &str, badge: Option<Element>| TabItem {
        id: id.to_owned(),
        label: label.to_owned(),
        icon: Some(small()),
        badge,
    };
    let count = rsx! {
        CountBadge { count: 7 }
    };
    vec![
        tab("one", "Overview", None),
        tab("two", "Changes", Some(count)),
        tab("three", "Artifacts", None),
    ]
}

fn letters() -> Vec<ButtonGroupOption<&'static str>> {
    ["a", "b"]
        .map(|value| ButtonGroupOption {
            value,
            label: value.to_uppercase(),
        })
        .into()
}

#[component]
fn Controls() -> Element {
    let mut letter = use_signal(|| "b");
    let mut view = use_signal(|| "board");
    let mut tab = use_signal(|| "one".to_owned());
    let mut checked = use_signal(|| false);
    let mut count = use_signal(|| 2_i64);
    let mut said = use_signal(String::new);
    rsx! {
        Case { name: "button-group",
            Row {
                ButtonGroup { options: letters(), value: letter(), onchange: move |next| letter.set(next), label: "Group by", icon: small() }
                ButtonGroup { options: letters(), value: letter(), onchange: move |next| letter.set(next), size: ButtonGroupSize::Sm, aria_label: "Letters" }
            }
        }
        Case { name: "segmented",
            Row {
                SegmentedControl { options: views(), value: view(), onchange: move |next| view.set(next), aria_label: "View", test_id: "view" }
                SegmentedControl { options: views(), value: view(), onchange: move |next| view.set(next), ground: SegmentedControlGround::Raised, tight: true }
                SegmentedControl { options: views(), value: view(), onchange: move |next| view.set(next), quiet: true }
                SegmentedControl { options: views(), value: view(), onchange: move |next| view.set(next), disabled: true }
            }
            SegmentedControl { options: views(), value: view(), onchange: move |next| view.set(next), full_width: true }
        }
        Case { name: "tabs",
            Tabs {
                tabs: tabs(),
                selected_id: tab(),
                onselect: move |next| tab.set(next),
                aria_label: "Places",
                id_prefix: "places",
                test_id: "tabs",
                trailing: small(),
            }
            div { style: "width: 180px;",
                Tabs {
                    tabs: tabs(),
                    selected_id: tab(),
                    onselect: move |next| tab.set(next),
                    aria_label: "Places",
                    id_prefix: "narrow",
                    test_id: "narrow",
                    fit: TabsFit::IconsThenScroll,
                }
            }
        }
        Case { name: "cards",
            ToggleCard {
                label: "Sound",
                description: "Plays one when an agent needs you",
                checked: checked(),
                onchange: move |next| checked.set(next),
                icon: small(),
                info: "Longer",
                test_id: "sound",
            }
            ToggleCard { label: "Sound", description: "Plays one", checked: true, onchange: |_| {}, disabled: true }
            ChoiceCard {
                label: "View",
                description: "Where the app starts",
                options: views(),
                value: view(),
                onchange: move |next| view.set(next),
                info: "Longer",
                test_id: "choice",
            }
            SettingText { label: "Name", description: "What it is", label_trailing: small() }
            NumberStepper { value: count(), onchange: move |next| count.set(next), min: 1, max: 4, aria_label: "Agents", test_id: "stepper" }
            NumberStepper { value: count(), onchange: move |next| count.set(next), disabled: true, aria_label: "Agents" }
        }
        Case { name: "fields",
            Field { label: rsx! { "Name" }, hint: rsx! { "Short" },
                input { class: "w-full", "data-testid": "plain-input" }
            }
            Field { label: rsx! { "Name" }, error: "Too long",
                input { class: "w-full" }
            }
            DisclosureSection { title: rsx! { "Advanced" }, test_id: "advanced", "Inside" }
            DisclosureSection { title: rsx! { "Advanced" }, default_open: true, disabled: true, "Inside" }
            ExternalLinkButton { label: "Docs", url: "https://example.com", test_id: "docs" }
            ExternalLinkButton { label: "Docs", url: "https://example.com", full_width: true }
        }
        Case { name: "header-buttons",
            Row {
                HeaderActionButton { icon: INBOX, onclick: move |_| said.set("inbox".to_owned()), tip: "Open the inbox", keys: "taskDetail.save", detail: "All of it", test_id: "inbox" }
                HeaderActionButton { icon: INBOX, onclick: move |_| said.set("labeled".to_owned()), tip: "Open the inbox", label: "Inbox", active: true }
                HeaderActionButton { icon: INBOX, onclick: |_| {}, tip: "Open", aria_label: "Inbox", size: HeaderActionSize::Small, disabled: true, disabled_reason: "Empty", test_id: "inbox-off" }
                MaximizeToggleButton { is_maximized: checked(), ontoggle: move |()| checked.toggle() }
            }
            MaximizeOnDoubleClick { ontoggle: move |()| said.set("maximize".to_owned()), class: "p-2 bg-surface-raised",
                span { "data-testid": "head", "Head" }
            }
            Said { text: said() }
        }
        Case { name: "footers",
            DialogFooterActions { oncancel: |()| {}, submit_label: "Save", onsubmit: |()| {}, leading: small() }
            DialogFooterActions { oncancel: |()| {}, submit_label: "Save", onsubmit: |()| {}, busy: true }
            DialogFooterActions { oncancel: |()| {}, submit_label: "Save", onsubmit: |()| {}, disabled: true, disabled_reason: "Nothing to save", submit_test_id: "save-off" }
            PlainFooterActions { oncancel: |()| {}, onconfirm: |()| {}, confirm_label: "Go" }
        }
    }
}

#[component]
fn Tips() -> Element {
    let mut log = use_signal(String::new);
    let row = |id: &str, label: &str, keys: &[&str]| TooltipRow {
        id: Some(id.to_owned()),
        label: label.to_owned(),
        keys: texts(keys),
        ..TooltipRow::default()
    };
    rsx! {
        Case { name: "tooltips",
            Row {
                Tooltip {
                    label: "Plain",
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button { r#type: "button", "data-testid": "tip-plain", onclick: move |_| log.write().push('p'), ..tip, "Plain" }
                    },
                }
                Tooltip {
                    label: "Saves",
                    detail: "And stays open",
                    keys: "taskDetail.save",
                    draw: |tip: Vec<Attribute>| rsx! {
                        button { r#type: "button", "data-testid": "tip-keys", ..tip, "Keys" }
                    },
                }
                Tooltip {
                    label: "PR #12",
                    destination: "https://example.com/12",
                    rows: vec![row("a", "Open here", &["Click"]), row("b", "Open there", &["Ctrl", "Click"])],
                    draw: |tip: Vec<Attribute>| rsx! {
                        button { r#type: "button", "data-testid": "tip-rows", ..tip, "Rows" }
                    },
                }
                Tooltip {
                    label: "Rich",
                    header: TooltipHeader { icon: Some(small()), title: "Usage".to_owned() },
                    content: rsx! { div { class: "p-2", "Content" } },
                    footer: rsx! { span { "Foot" } },
                    draw: |tip: Vec<Attribute>| rsx! {
                        button { r#type: "button", "data-testid": "tip-rich", ..tip, "Rich" }
                    },
                }
                Tooltip {
                    label: "Noted",
                    note: "Sign in first",
                    icon: small(),
                    draw: |tip: Vec<Attribute>| rsx! {
                        button { r#type: "button", "data-testid": "tip-note", ..tip, "Note" }
                    },
                }
                Tooltip {
                    label: "Never",
                    enabled: false,
                    draw: |tip: Vec<Attribute>| rsx! {
                        button { r#type: "button", "data-testid": "tip-off", ..tip, "Off" }
                    },
                }
                Tooltip {
                    label: "Outer",
                    draw: |tip: Vec<Attribute>| rsx! {
                        span { class: "p-2 bg-surface-raised", "data-testid": "tip-outer", ..tip,
                            "Around "
                            Tooltip {
                                label: "Inner",
                                draw: |tip: Vec<Attribute>| rsx! {
                                    button { r#type: "button", "aria-label": "Named", "data-testid": "tip-inner", ..tip, "in" }
                                },
                            }
                        }
                    },
                }
            }
            Said { text: log() }
        }
    }
}

fn flip<Value: std::hash::Hash + Eq>(set: &mut IndexSet<Value>, value: Value) {
    if !set.shift_remove(&value) {
        set.insert(value);
    }
}

fn joined<'text>(list: impl IntoIterator<Item = &'text String>, between: &str) -> String {
    let list: Vec<&str> = list.into_iter().map(String::as_str).collect();
    list.join(between)
}

fn shortcut_variables() -> Vec<TemplateVariable> {
    SHORTCUT_TEMPLATE_VARS.map(TemplateVariable::from).into()
}

fn columns() -> Vec<ColumnPickerChoice> {
    let column =
        |value: &str, name: &str, color: &str, icon: Option<&str>, role| ColumnPickerChoice {
            value: value.to_owned(),
            name: name.to_owned(),
            color: Some(color.to_owned()),
            icon: ColumnIcon {
                icon: icon.map(str::to_owned),
                role,
            },
        };
    vec![
        column(
            "todo",
            "To Do",
            "#6b7280",
            None,
            Some(OrUnknown::Known(SwimlaneRole::Todo)),
        ),
        column("review", "Review", "#f97316", Some("eye"), None),
        column("plain", "Plain", "#22c55e", None, None),
    ]
}

fn glyphs() -> Vec<GlyphPickerChoice> {
    let choice = |value: &str, label: &str, glyph: Element, divider_after| GlyphPickerChoice {
        value: value.to_owned(),
        label: label.to_owned(),
        glyph,
        divider_after,
    };
    vec![
        choice("none", "Nothing", VNode::empty(), true),
        choice("one", "One", small(), false),
        choice("two", "Two", small(), false),
    ]
}

fn projects() -> Vec<ProjectsPickerItem> {
    let project = |id: &str, name: &str, last_activity_ms: Option<f64>| ProjectsPickerItem {
        id: id.to_owned(),
        name: name.to_owned(),
        last_activity_ms,
        ..ProjectsPickerItem::default()
    };
    vec![
        ProjectsPickerItem {
            count: Some(3),
            count_tip: Some("Three tasks".to_owned()),
            ..project("a", "Alpha", Some(1000.0))
        },
        project("b", "Beta", Some(3000.0)),
        project("c", "Gamma", None),
        project("d", "Delta", Some(2000.0)),
    ]
}

#[component]
fn Menus() -> Element {
    let mut said = use_signal(String::new);
    let mut is_on = use_signal(|| true);
    let mut column = use_signal(|| "review".to_owned());
    let mut glyph = use_signal(|| "one".to_owned());
    let mut picked = use_signal(|| IndexSet::from(["b".to_owned()]));
    let mut search = use_signal(String::new);
    let mut priorities = use_signal(|| IndexSet::from([2_usize]));
    let mut labels = use_signal(IndexSet::<String>::new);
    let mut chosen = use_signal(|| texts(&["a"]));
    let mut variable = use_signal(String::new);
    let priority_list = [("None", "#6b7280"), ("Low", "#3b82f6"), ("High", "#f97316")];
    let priority_list = priority_list.map(|(label, color)| AppConfigBacklogPriority {
        label: label.to_owned(),
        color: color.to_owned(),
    });
    let options = ["a", "b", "c"].map(|option| MultiSelectOption {
        value: option.to_owned(),
        label: option.to_owned(),
    });
    let levels: Vec<String> = priorities().iter().map(usize::to_string).collect();
    rsx! {
        Case { name: "kebab",
            KebabMenu {
                trigger_test_id: "kebab",
                menu_test_id: "kebab-menu",
                draw: move |close: Callback<()>| rsx! {
                    KebabMenuItem {
                        icon: small_icon(PENCIL),
                        label: "Rename",
                        onclick: move |_| { said.set("rename".to_owned()); close.call(()); },
                        test_id: "kebab-rename",
                    }
                    KebabMenuItem {
                        icon: small(),
                        label: "Archive",
                        onclick: |_| {},
                        disabled: true,
                        disabled_reason: "Still running",
                        test_id: "kebab-archive",
                    }
                    KebabMenuCheckItem { label: "Compact", checked: is_on(), onchange: move |()| is_on.toggle(), test_id: "kebab-check" }
                    KebabMenuDivider {}
                    KebabMenuItem {
                        icon: small_icon(TRASH_2),
                        label: "Delete",
                        onclick: move |_| { said.set("delete".to_owned()); close.call(()); },
                        destructive: true,
                        test_id: "kebab-delete",
                    }
                },
            }
            Said { text: said() }
        }
        Case { name: "pickers", width: 320,
            ColumnPicker {
                value: column(),
                onchange: move |next| column.set(next),
                leading_option: LeadingOption { value: String::new(), label: "Any column".to_owned() },
                columns: columns(),
                test_id: "column",
                aria_label: "Column",
            }
            GlyphPicker {
                value: glyph(),
                onchange: move |next| glyph.set(next),
                choices: glyphs(),
                test_id: "glyph",
                aria_label: "Glyph",
                glyph_slot_width: 16.0,
            }
            Said { text: "{column} {glyph}" }
        }
        Case { name: "multi-select",
            MultiSelectDropdown {
                label: "Status",
                options: options.to_vec(),
                selected: picked(),
                ontoggle: move |value| flip(&mut picked.write(), value),
                onclear: move |()| picked.write().clear(),
                align: MultiSelectAlign::Left,
            }
            Said { text: joined(&picked(), " ") }
        }
        Case { name: "toolbar",
            div { class: TOOLBAR_ROW_CLASS, style: "display: flex; gap: 8px;",
                ToolbarSearchFilter {
                    search_value: search(),
                    onsearchchange: move |next| search.set(next),
                    search_placeholder: "Search tasks",
                    search_test_id: "search",
                    search_clear_test_id: "search-clear",
                    filter_test_id: "filter",
                    priorities: priority_list.to_vec(),
                    priority_filters: priorities(),
                    ontogglepriority: move |level| flip(&mut priorities.write(), level),
                    all_labels: all_labels(),
                    label_colors: label_colors(),
                    label_filters: labels(),
                    ontogglelabel: move |label| flip(&mut labels.write(), label),
                    onclearfilters: move |()| { priorities.write().clear(); labels.write().clear(); },
                    filter_collapse: FILTER_CONTROL,
                }
            }
            Said { text: format!("{search} {} {}", levels.join(","), joined(&labels(), ",")) }
        }
        Case { name: "projects", width: 320,
            ProjectsPicker {
                projects: projects(),
                open_project_id: "d",
                selected_ids: chosen(),
                onchange: move |next| chosen.set(next),
                is_selectable: Draw::from(|project: ProjectsPickerItem| project.id != "c"),
                unselectable_label: "Not here",
                unselectable_tip: "It is on another computer",
                test_id_prefix: "projects",
            }
            Said { text: joined(&chosen(), " ") }
        }
        Case { name: "variables",
            TemplateVariablePicker { oninsert: move |chip| variable.set(chip), variables: shortcut_variables(), test_id: "variable" }
            Said { text: variable() }
        }
    }
}

fn issue(number: u32, tracker: IssueTracker, title: Option<&str>) -> TaskIssueLink {
    TaskIssueLink {
        url: format!("https://example.com/issues/{number}"),
        tracker: OrUnknown::Known(tracker),
        issue_id: number.to_string(),
        display_id: format!("#{number}"),
        repository: Some("owner/repo".to_owned()),
        title: title.map(str::to_owned),
    }
}

const PULL: &str = "https://github.com/owner/repo/pull/12";

#[component]
fn Links() -> Element {
    let mut said = use_signal(String::new);
    let one = vec![issue(12, IssueTracker::Github, Some("It breaks"))];
    let two = vec![one[0].clone(), issue(13, IssueTracker::Jira, None)];
    let number = Some(Number::new(12.0));
    let state = |state: PRState| Some(OrUnknown::Known(state));
    let readiness = |readiness: PRMergeReadiness| Some(OrUnknown::Known(readiness));
    rsx! {
        Case { name: "issues",
            Row {
                IssueChip { task_id: "t", issue_links: one.clone(), variant: IssueChipVariant::Card, test_id: "issue-one" }
                IssueChip { task_id: "t", issue_links: two.clone(), variant: IssueChipVariant::Card, test_id: "issue-card" }
                IssueChip { task_id: "t", issue_links: two, variant: IssueChipVariant::Header, onedit: move |()| said.set("edit".to_owned()), test_id: "issue-header" }
                IssueChip { task_id: "t", issue_links: one.clone(), variant: IssueChipVariant::Metric, test_id: "issue-metric" }
            }
            Said { text: said() }
        }
        Case { name: "pull-requests",
            Row {
                PrLink { pr_url: PULL, pr_number: number, pr_state: state(PRState::Open), pr_merge_readiness: readiness(PRMergeReadiness::Ready), test_id: "pr-ready" }
                PrLink { pr_url: PULL, pr_number: number, pr_state: state(PRState::Open), pr_merge_readiness: readiness(PRMergeReadiness::Running), test_id: "pr-running" }
                PrLink { pr_url: PULL, pr_number: None, pr_state: None, test_id: "pr-unknown" }
                PrOpenButton { pr_url: PULL, pr_number: number, pr_state: state(PRState::Merged), test_id: "pr-open" }
            }
            for width in [300, 110, 70] {
                div { key: "{width}", style: "display: flex; width: {width}px;",
                    PrLink {
                        pr_url: PULL,
                        pr_number: number,
                        pr_state: state(PRState::Open),
                        pr_merge_readiness: readiness(PRMergeReadiness::Failing),
                        variant: PrLinkVariant::Card,
                        card_row: PrCardRow::Full,
                        test_id: "pr-card-{width}",
                    }
                }
            }
            div { style: "display: flex; width: 240px; gap: 4px;",
                PrLink { pr_url: PULL, pr_number: number, pr_state: state(PRState::Draft), variant: PrLinkVariant::Card, test_id: "pr-share" }
                IssueChip { task_id: "t", issue_links: one, variant: IssueChipVariant::Card, test_id: "issue-share" }
            }
        }
    }
}

fn config_hosts() -> Vec<SshConfigHost> {
    let host = |alias: &str, host_name: &str, user: Option<&str>| SshConfigHost {
        alias: alias.to_owned(),
        host_name: Some(host_name.to_owned()),
        user: user.map(str::to_owned),
    };
    vec![
        host("build-box", "build.example.com", Some("dev")),
        host("gpu-rig", "gpu.example.com", None),
    ]
}

#[component]
fn TextFields() -> Element {
    let mut labels = use_signal(|| texts(&["bug"]));
    let mut host = use_signal(String::new);
    let mut priority = use_signal(|| 2_i64);
    let mut template = use_signal(|| "In {{branchName}} do {{nothing}} now".to_owned());
    let mut line = use_signal(|| "one line".to_owned());
    let mut description = use_signal(|| "Some **text**".to_owned());
    let mut title = use_signal(String::new);
    rsx! {
        Case { name: "labels",
            LabelInput { labels: labels(), onchange: move |next| labels.set(next), label_colors: label_colors(), all_existing_labels: all_labels(), test_id: "labels" }
            Said { text: joined(&labels(), " ") }
        }
        Case { name: "host",
            HostAddressInput { value: host(), onchange: move |next| host.set(next), suggestions: config_hosts(), placeholder: "user@host", test_id: "host" }
            Said { text: host() }
        }
        Case { name: "priority-labels",
            PriorityLabelsRow {
                priority: priority(),
                onprioritychange: move |next| priority.set(next),
                labels: labels(),
                onlabelschange: move |next| labels.set(next),
                test_id_prefix: "row",
            }
            Said { text: "{priority}" }
        }
        Case { name: "template",
            TemplateTextField { value: template(), onchange: move |next| template.set(next), variables: shortcut_variables(), test_id: "template" }
            TemplateTextField {
                value: line(),
                onchange: move |next| line.set(next),
                variables: shortcut_variables(),
                test_id: "template-line",
                single_line: true,
                mono: true,
                end_adornment: small(),
            }
            Said { text: "{template}|{line}" }
        }
        Case { name: "description",
            DescriptionEditor { value: description(), onchange: move |next| description.set(next), mention_search_cwd: "/work", placeholder: "Describe the task" }
            Row {
                NameFromPromptButton { description: description(), ontitle: move |next| title.set(next) }
            }
            Said { text: title() }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Person {
    id: String,
    name: String,
    amount: Option<u32>,
}

fn people() -> Vec<Person> {
    let person = |id: &str, name: &str, amount| Person {
        id: id.to_owned(),
        name: name.to_owned(),
        amount,
    };
    vec![
        person("a", "Beta", Some(20)),
        person("b", "alpha", None),
        person("c", "Gamma", Some(100)),
    ]
}

fn many_people() -> Vec<Person> {
    let person = |place: u32| Person {
        id: format!("row-{place}"),
        name: format!("Person {place}"),
        amount: Some(place * 37 % 101),
    };
    (0..500).map(person).collect()
}

fn person_columns() -> Vec<DataTableColumn<Person>> {
    let draw_amount = |person: &Person| {
        let amount = person
            .amount
            .map_or_else(|| "-".to_owned(), |amount| amount.to_string());
        rsx! {
            {amount}
        }
    };
    vec![
        DataTableColumn {
            width: "w-[60%]",
            sort_value: Some(TableFn::new(|person: &Person| {
                Some(SortValue::Text(person.name.clone()))
            })),
            header_tip: Some("Who it is".to_owned()),
            ..DataTableColumn::new("name", "Name", |person: &Person| {
                let name = person.name.clone();
                rsx! {
                    {name}
                }
            })
        },
        DataTableColumn {
            align: ColumnAlign::Right,
            sort_value: Some(TableFn::new(|person: &Person| {
                person.amount.map(|amount| SortValue::Number(amount.into()))
            })),
            ..DataTableColumn::new("amount", "Amount", draw_amount)
        },
    ]
}

struct Help;

fn place(over: Option<&Over>) -> Option<DragOver> {
    over.map(|over| match &over.place {
        Some(place) => DragOver::ListItem {
            index: place.index,
            total: place.total,
        },
        None => DragOver::Area,
    })
}

impl DragHelp for Help {
    fn instructions(&self) -> String {
        drag_instructions()
    }

    fn role_description(&self) -> String {
        sortable_role_description()
    }

    fn announce(&self, news: &DragNews) -> String {
        match news {
            DragNews::PickedUp => drag_started_text(),
            DragNews::Over(over) => drag_moved_text(place(over.as_ref())),
            DragNews::Dropped(over) => drag_dropped_text(place(over.as_ref())),
            DragNews::Cancelled => drag_cancelled_text(),
        }
    }

    fn reached_by_keyboard(&self, _: &web_sys::Element) -> bool {
        tab_focus().focus_came_from_tab()
    }
}

#[component]
fn SortableTable() -> Element {
    provide_drag_help(Rc::new(Help));
    let mut rows = use_signal(people);
    let mut said = use_signal(String::new);
    let columns = use_signal(person_columns);
    let row_key = use_hook(|| TableFn::new(|person: &Person| person.id.clone()));
    let items: Vec<DragId> = rows
        .read()
        .iter()
        .map(|row| row.id.as_str().into())
        .collect();
    let drop = move |event: DragEvent| {
        let place = |id: &DragId| rows.peek().iter().position(|row| *row.id == **id);
        let over = event.over.and_then(|over| place(&over.id));
        if let Some((from, to)) = place(&event.active.id).zip(over)
            && from != to
        {
            let moved = array_move(&rows.peek(), from, to);
            rows.set(moved);
        }
    };
    let held = move |id: DragId| {
        let name = rows
            .read()
            .iter()
            .find(|row| *row.id == *id)
            .map(|row| row.name.clone());
        rsx! {
            div { "data-testid": "held-row", {name} }
        }
    };
    rsx! {
        Case { name: "sortable-table",
            DragArea { collision: |input| closest_center(&input), press_distance: DRAG_START_DISTANCE_PX, on_end: drop,
                SortableList { items, direction: Direction::Vertical,
                    DataTable {
                        columns,
                        data: rows,
                        row_key,
                        row_test_id: "sortable",
                        sortable_enabled: true,
                        onrowclick: move |person: Person| said.set(person.id),
                    }
                }
                DragOverlay { content: held, pointer_events: "none" }
            }
            Said { text: said() }
        }
    }
}

#[component]
fn Tables() -> Element {
    let mut said = use_signal(String::new);
    let columns = use_signal(person_columns);
    let some = use_signal(people);
    let nobody = use_signal(Vec::<Person>::new);
    let many = use_signal(many_people);
    let row_key = use_hook(|| TableFn::new(|person: &Person| person.id.clone()));
    let groups = vec![
        DataTableColumnGroup {
            label: String::new(),
            span: 1,
            icon: None,
        },
        DataTableColumnGroup {
            label: "Numbers".to_owned(),
            span: 1,
            icon: Some(small()),
        },
    ];
    rsx! {
        Case { name: "table",
            DataTable {
                columns,
                column_groups: groups,
                data: some,
                row_key: row_key.clone(),
                row_test_id: "person",
                default_sort_key: "amount",
                onrowclick: move |person: Person| said.set(person.id),
                onrowdoubleclick: move |person: Person| said.set(format!("{} twice", person.id)),
            }
            DataTable { columns, data: nobody, row_key: row_key.clone(), empty_message: "Nobody" }
            Said { text: said() }
        }
        Case { name: "long-table",
            div { style: "height: 240px; overflow-y: auto; display: flex; flex-direction: column;", "data-testid": "long-table",
                DataTable { columns, data: many, row_key, row_test_id: "many", virtualized: true }
            }
        }
        SortableTable {}
    }
}

const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[component]
fn Broken(is_broken: bool) -> Element {
    if is_broken {
        return Err(CapturedError::from_display("It broke").into());
    }
    rsx! {
        span { "Whole" }
    }
}

#[component]
fn Dialogs() -> Element {
    let mut open = use_signal(|| "");
    let mut said = use_signal(String::new);
    let mut text = use_signal(String::new);
    let mut is_broken = use_signal(|| false);
    let mut saves = use_signal(|| 0);
    let mut attachments = use_signal(|| {
        let file = |id: &str, filename: &str, media_type: &str, preview_url: Option<&str>| {
            AttachmentChipItem {
                id: id.to_owned(),
                filename: filename.to_owned(),
                media_type: media_type.to_owned(),
                preview_url: preview_url.map(str::to_owned),
            }
        };
        vec![
            file("one", "picture.png", "image/png", Some(PIXEL)),
            file(
                "two",
                "a rather long name of a file.pdf",
                "application/pdf",
                None,
            ),
        ]
    });
    let mut end = move |what: &str| {
        said.set(what.to_owned());
        open.set("");
    };
    let onsave = use_callback(move |()| {
        saves += 1;
        said.set(format!("saved {saves} {text}"));
    });
    let onlater = use_callback(move |()| end("later"));
    rsx! {
        Case { name: "attachments",
            AttachmentChipStrip {
                attachments: attachments(),
                onopen: move |id| said.set(id),
                onremove: move |id: String| attachments.write().retain(|file| file.id != id),
            }
            AttachmentChipStrip { attachments: attachments(), onopen: |_| {}, test_id: "read-only" }
        }
        Pictures {}
        Case { name: "boundaries",
            button { r#type: "button", "data-testid": "break", onclick: move |_| is_broken.set(true), "Break" }
            PanelErrorBoundary { panel: "panel", label: "The panel", ondismiss: move |()| said.set("dismissed".to_owned()),
                Broken { is_broken: is_broken() }
            }
        }
        Case { name: "dialogs",
            Row {
                for name in ["base", "confirm", "danger", "app-error", "restart"] {
                    button { key: "{name}", r#type: "button", "data-testid": "open-{name}", onclick: move |_| open.set(name), {name} }
                }
            }
            Said { text: said() }
            if open() == "base" {
                BaseDialog {
                    onclose: move |()| end("closed"),
                    title: rsx! { "A dialog" },
                    subtitle: rsx! { "And what it is" },
                    icon: small(),
                    trap_focus: true,
                    test_id: "base",
                    save: DialogSaveAction { onsave, disabled: false },
                    footer: rsx! {
                        DialogFooterActions { oncancel: move |()| open.set(""), submit_label: "Save", onsubmit: move |()| said.set("submitted".to_owned()) }
                    },
                    input { "data-testid": "base-input", "data-initial-focus": "true", value: "{text}", oninput: move |event| text.set(event.value()) }
                    LabelInput { labels: texts(&["bug"]), onchange: |_| {}, label_colors: label_colors(), all_existing_labels: all_labels(), test_id: "dialog-labels" }
                }
            }
            if open() == "confirm" {
                ConfirmDialog {
                    title: "Go on?",
                    message: "It takes a while.",
                    confirm_label: "Go on",
                    show_dont_ask_again: true,
                    test_id: "confirm",
                    secondary_action: SecondaryAction { label: "Later".to_owned(), onclick: onlater, test_id: Some("later".to_owned()) },
                    onconfirm: move |dont_ask: bool| end(&format!("yes {dont_ask}")),
                    oncancel: move |()| end("no"),
                }
            }
            if open() == "danger" {
                ConfirmDialog {
                    title: "Delete it?",
                    message: rsx! { b { "It is gone then." } },
                    variant: ConfirmVariant::Danger,
                    confirm_icon: small_icon(TRASH_2),
                    onconfirm: move |_| end("deleted"),
                    oncancel: move |()| end("kept"),
                }
            }
            if open() == "app-error" {
                ErrorBoundary { Broken { is_broken: true } }
            }
            if open() == "restart" {
                RootRestartFailure { error: CaughtError { name: Some("Error".to_owned()), message: "It broke".to_owned(), ..CaughtError::default() } }
            }
        }
    }
}

/// Answers as the stand-in the original's tests put in place of Electron.
fn example_core() -> Core {
    let core = FakeCore::default();
    core.answer::<OpenExternal>(|_| Ok(()));
    core.answer::<SetFocused>(|_| Ok(()));
    core.answer::<TrackRendererError>(|_| Ok(()));
    core.answer::<Summarize>(|asked| {
        let start: String = asked.input.prompt.trim().chars().take(40).collect();
        let start = start.split_whitespace().collect::<Vec<_>>().join(" ");
        Ok(AgentSummarizeResult::Ok {
            ok: Is::<true>,
            title: format!("Mock Title: {start}"),
        })
    });
    Core::new(core)
}

#[component]
pub fn Components() -> Element {
    use_core_provider(example_core);
    use_outside_provider(|| {
        Rc::new(Example {
            label_colors: label_colors(),
            all_labels: texts(&["bug", "docs"]),
            ..Example::default()
        })
    });
    rsx! {
        main { "data-gallery": "true", style: "height: 100vh; overflow-y: auto;",
            Marks {}
            Controls {}
            Tips {}
            Menus {}
            Links {}
            TextFields {}
            Tables {}
            Dialogs {}
        }
    }
}
