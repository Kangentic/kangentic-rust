//! Each component as HTML beside what the original draws with the same props, and the plain functions.
//! `fixtures/record.ts` has the same cases by the same names.

use crate::pieces;

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::{Mutation, NoOpMutations, generation};
use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{SshConfigHost, Swimlane};
use kangentic_ui_common::Pill;
use kangentic_ui_common::backlog::priority_meter::{
    PriorityMeter, priority_meter_bars, priority_meter_width, snap_to_device_pixels,
};
use kangentic_ui_common::badges::count_badge::{
    CountBadge, CountBadgeSize, CountBadgeTone, CountBadgeVariant,
};
use kangentic_ui_common::badges::icon_badge::{IconBadge, IconBadgeKind, IconBadgePlacement};
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::badges::pill::{PillElement, PillJustify, PillShape, PillSize};
use kangentic_ui_common::badges::stack_chevron::StackChevron;
use kangentic_ui_common::column_picker::{ColumnPicker, ColumnPickerChoice};
use kangentic_ui_common::controls::button_group::{
    ButtonGroup, ButtonGroupOption, ButtonGroupSize,
};
use kangentic_ui_common::controls::external_link_button::ExternalLinkButton;
use kangentic_ui_common::controls::header_action_button::{HeaderActionButton, HeaderActionSize};
use kangentic_ui_common::controls::segmented_control::{
    SegmentedControl, SegmentedControlGround, SegmentedControlOption,
};
use kangentic_ui_common::controls::tabs::{TabItem, Tabs, TabsFit};
use kangentic_ui_common::fields::field::Field;
use kangentic_ui_common::fields::setting_text::SettingText;
use kangentic_ui_common::host_address::{describe_config_host, matching_config_hosts};
use kangentic_ui_common::layout::centered_spinner::CenteredSpinner;
use kangentic_ui_common::layout::disclosure_section::DisclosureSection;
use kangentic_ui_common::marks::ACTIVITY_MARK_NAMES;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::marks::swimlane_icons::{ColumnGlyph, ColumnIcon};
use kangentic_ui_common::marks::vendor_mark::{AgentLogo, ArtifactPlatformLogo};
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_common::overlays::image_preview_overlay::ImagePreviewOverlay;
use kangentic_ui_common::overlays::move_to_rows::{MoveRowLook, MoveToRows};
use kangentic_ui_common::toggle_card::{ToggleCard, ToggleIndicator};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INBOX;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores_board::{MoveTargets, OtherBoard, rows};
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;
use serde::Deserialize;

use pieces::pieces;

fn small_icon() -> Element {
    rsx! {
        Icon { icon: INBOX, size: 14.0 }
    }
}

fn seven() -> Element {
    rsx! {
        CountBadge { count: 7 }
    }
}

fn views() -> Vec<SegmentedControlOption<&'static str>> {
    vec![
        SegmentedControlOption {
            icon: Some(small_icon()),
            test_id: Some("view-board".to_owned()),
            tip: Some("The columns".to_owned()),
            ..SegmentedControlOption::new("board", "Board")
        },
        SegmentedControlOption {
            aria_label: Some("Backlog, 7".to_owned()),
            trailing: Some(seven()),
            ..SegmentedControlOption::new("backlog", "Backlog")
        },
        SegmentedControlOption {
            disabled: true,
            disabled_reason: Some("Not now".to_owned()),
            ..SegmentedControlOption::new("off", "Off")
        },
    ]
}

fn tab_items() -> Vec<TabItem> {
    let tab = |id: &str, label: &str| TabItem {
        id: id.to_owned(),
        label: label.to_owned(),
        ..TabItem::default()
    };
    vec![
        TabItem {
            icon: Some(small_icon()),
            ..tab("one", "One")
        },
        TabItem {
            badge: Some(seven()),
            ..tab("two", "Two")
        },
        tab("three", "Three"),
    ]
}

fn badge_kind(name: &str) -> IconBadgeKind {
    use IconBadgeKind::{Attention, Idle, Problems, Ready, Running, Uncommitted, Unpushed};
    [
        Problems,
        Ready,
        Uncommitted,
        Unpushed,
        Running,
        Idle,
        Attention,
    ]
    .into_iter()
    .find(|kind| kind.as_str() == name)
    .expect("a kind of badge")
}

fn pill_size(name: &str) -> PillSize {
    match name {
        "icon" => PillSize::Icon,
        "xs" => PillSize::Xs,
        "sm" => PillSize::Sm,
        "md" => PillSize::Md,
        "lg" => PillSize::Lg,
        "card" => PillSize::Card,
        other => panic!("no pill {other}"),
    }
}

/// The cases with a name for each member of a list.
fn one_of_many(name: &str) -> Element {
    if let Some(kind) = name.strip_prefix("badge tip ") {
        return rsx! {
            IconBadge { kind: badge_kind(kind), placement: IconBadgePlacement::Tip }
        };
    }
    if let Some(kind) = name.strip_prefix("badge ") {
        return rsx! {
            IconBadge { kind: badge_kind(kind), test_id: "badge" }
        };
    }
    if let Some(agent) = name.strip_prefix("agent ") {
        return rsx! {
            AgentLogo { agent, label: "An agent" }
        };
    }
    if let Some(platform_id) = name.strip_prefix("platform ") {
        return rsx! {
            ArtifactPlatformLogo { platform_id: platform_id.to_owned(), size: 12.0 }
        };
    }
    if let Some(agent) = name.strip_prefix("bare agent ") {
        return rsx! {
            AgentLogo { agent }
        };
    }
    if let Some(platform_id) = name.strip_prefix("named platform ") {
        return rsx! {
            ArtifactPlatformLogo { platform_id: platform_id.to_owned(), label: "A platform" }
        };
    }
    let size = name
        .strip_prefix("pill ")
        .unwrap_or_else(|| panic!("no case {name}"));
    rsx! {
        Pill { size: pill_size(size), "data-testid": "pill", {"Text \"here\" & there"} }
    }
}

fn small_parts(name: &str) -> Element {
    match name {
        "pill square button" => rsx! {
            Pill { shape: PillShape::Square, justify: PillJustify::Start, onclick: |_| {}, class: "extra",
                Icon { icon: INBOX, size: 14.0 }
                {"Go"}
            }
        },
        "pill disabled" => rsx! {
            Pill { onclick: |_| {}, disabled: true, {"Go"} }
        },
        "pill texts" => rsx! {
            Pill {
                {"Go "}
                {"on"}
                Icon { icon: INBOX, size: 14.0 }
                {"now"}
            }
        },
        "pill div" => rsx! {
            Pill { element: PillElement::Div, {"Go"} }
        },
        "count" => rsx! {
            CountBadge { count: 21 }
        },
        "count solid" => rsx! {
            CountBadge {
                count: 3,
                variant: CountBadgeVariant::Solid,
                size: CountBadgeSize::Xs,
                class: "ml-1",
                test_id: "count",
            }
        },
        "count danger" => rsx! {
            CountBadge { count: 12, variant: CountBadgeVariant::Solid, tone: CountBadgeTone::Danger }
        },
        "icon slot" => rsx! {
            IconSlot { size: 18.0, class: "shrink-0", {small_icon()} }
        },
        "icon slot grow" => rsx! {
            IconSlot { size: 18.0, grow: true, {seven()} }
        },
        "spinner" => rsx! {
            CenteredSpinner { test_id: "wait" }
        },
        "stack chevron" => rsx! {
            StackChevron {}
        },
        "meter" => rsx! {
            PriorityMeter { level: 2, level_count: 5, color: "#f59e0b" }
        },
        "meter none" => rsx! {
            PriorityMeter { level: 0, level_count: 3, color: "red" }
        },
        "toggle indicator" => rsx! {
            ToggleIndicator { checked: true, class: "ml-2" }
        },
        "setting text" => rsx! {
            SettingText { label: "Name", description: "What it is", label_trailing: small_icon(), class: "flex-1" }
        },
        "setting text bare" => rsx! {
            SettingText { label: "Name" }
        },
        "field hint" => rsx! {
            Field { label: rsx! { "Name" }, hint: rsx! { "Short" }, class: "mt-2", "control" }
        },
        "field error" => rsx! {
            Field { label: rsx! { "Name" }, hint: rsx! { "Short" }, error: "Too long", "control" }
        },
        other => one_of_many(other),
    }
}

fn controls(name: &str) -> Element {
    match name {
        "button group" => rsx! {
            ButtonGroup {
                options: vec![
                    ButtonGroupOption { value: "a", label: "A".to_owned() },
                    ButtonGroupOption { value: "b", label: "B".to_owned() },
                ],
                value: "b",
                onchange: |_| {},
                label: "Group by",
                icon: small_icon(),
            }
        },
        "button group small" => rsx! {
            ButtonGroup {
                options: vec![ButtonGroupOption { value: "a", label: "A".to_owned() }],
                value: "b",
                onchange: |_| {},
                size: ButtonGroupSize::Sm,
                aria_label: "Letters",
                label: "Group by",
            }
        },
        "segmented" => rsx! {
            SegmentedControl { options: views(), value: "backlog", onchange: |_| {} }
        },
        "segmented raised" => rsx! {
            SegmentedControl {
                options: views(),
                value: "backlog",
                onchange: |_| {},
                ground: SegmentedControlGround::Raised,
                tight: true,
                aria_label: "View",
                test_id: "view",
                class: "mt-1",
            }
        },
        "segmented quiet" => rsx! {
            SegmentedControl {
                options: views(),
                value: "backlog",
                onchange: |_| {},
                quiet: true,
                full_width: true,
                label_class: "hidden",
            }
        },
        "segmented off" => rsx! {
            SegmentedControl {
                options: views(),
                value: "backlog",
                onchange: |_| {},
                disabled: true,
                option_spacing_class: "px-2 gap-1",
            }
        },
        "tabs" => rsx! {
            Tabs {
                tabs: tab_items(),
                selected_id: "two",
                onselect: |_| {},
                aria_label: "Places",
                id_prefix: "places",
                test_id: "tabs",
                trailing: rsx! { "End" },
            }
        },
        "tabs fit" => rsx! {
            Tabs {
                tabs: tab_items(),
                selected_id: "one",
                onselect: |_| {},
                aria_label: "Places",
                id_prefix: "places",
                fit: TabsFit::IconsThenScroll,
            }
        },
        "toggle" => rsx! {
            ToggleCard {
                label: "Sound",
                description: "Plays one",
                checked: true,
                onchange: |_| {},
                icon: small_icon(),
                info: "Longer",
                test_id: "sound",
            }
        },
        "toggle off" => rsx! {
            ToggleCard {
                label: "Sound",
                description: "Plays one",
                checked: false,
                onchange: |_| {},
                aria_label: "Play a sound",
                disabled: true,
            }
        },
        "disclosure" => rsx! {
            DisclosureSection { title: rsx! { "Advanced" }, test_id: "advanced", "Inside" }
        },
        "disclosure open" => rsx! {
            DisclosureSection {
                title: rsx! { "Advanced" },
                test_id: "advanced",
                open: true,
                disabled: true,
                "Inside"
            }
        },
        "external link" => rsx! {
            ExternalLinkButton { label: "Docs", url: "https://example.com", test_id: "docs" }
        },
        "external link wide" => rsx! {
            ExternalLinkButton { label: "Docs", url: "https://example.com", full_width: true }
        },
        "header button" => rsx! {
            HeaderActionButton { icon: INBOX, onclick: |_| {}, tip: "Open the inbox", test_id: "inbox" }
        },
        "header button active" => rsx! {
            HeaderActionButton {
                icon: INBOX,
                onclick: |_| {},
                tip: "Open the inbox",
                label: "Inbox",
                active: true,
                expanded: false,
            }
        },
        "header button small" => rsx! {
            HeaderActionButton {
                icon: INBOX,
                onclick: |_| {},
                tip: "Open",
                aria_label: "Inbox",
                size: HeaderActionSize::Small,
                disabled: true,
                disabled_reason: "Empty",
                class: "ml-1",
            }
        },
        other => small_parts(other),
    }
}

/// A page that has only just begun to wait.
struct Early;

impl Outside for Early {
    fn use_spinner_wait(&self) -> bool {
        false
    }
}

#[component]
fn Shows(name: String) -> Element {
    use_outside_provider(|| Rc::new(Early));
    use_core_provider(|| Core::new(FakeCore::default()));
    controls(&name)
}

#[test]
fn a_component_draws_what_the_original_draws() {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), "markup") {
        let mut page = VirtualDom::new_with_props(
            Shows,
            ShowsProps {
                name: case.argument(0),
            },
        );
        page.rebuild_in_place();
        let drawn = pieces(&dioxus_ssr::render(&page));
        // Every case that differs is printed, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}

/// A handler can be made only inside a component.
#[component]
fn Picture(url: String, filename: String) -> Element {
    rsx! {
        ImagePreviewOverlay { url, filename, onclose: |()| {} }
    }
}

/// As the desktop app draws it after 0.74.0.
#[test]
fn a_picture_at_full_size_is_drawn_as_in_the_newer_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "newer/image-preview-overlay") {
        let (url, filename): (String, String) = (case.argument(0), case.argument(1));
        let mut page = VirtualDom::new_with_props(Picture, PictureProps { url, filename });
        page.rebuild_in_place();
        case.assert_returns(&pieces(&dioxus_ssr::render(&page)));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedBoard {
    board_id: String,
    board_name: String,
    lanes: Vec<Swimlane>,
}

#[derive(Deserialize)]
struct RecordedTargets {
    own: Vec<Swimlane>,
    others: Vec<RecordedBoard>,
}

#[component]
fn Moves(
    targets: MoveTargets,
    refusals: HashMap<String, String>,
    look: MoveRowLook,
    in_menu: bool,
) -> Element {
    use_outside_provider(|| Rc::new(Early));
    rsx! {
        MoveToRows { targets, refusals, look, in_menu, onpick: |_| {}, row_test_id: "moves" }
    }
}

/// Two boards often have a column of the same name, so each other board is a row of its own.
#[test]
fn the_columns_to_move_to_are_drawn_as_in_the_newer_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "newer/move-to-rows") {
        let RecordedTargets { own, others } = case.argument(0);
        let others = others.into_iter().map(|board| OtherBoard {
            board_id: board.board_id,
            board_name: board.board_name,
            lanes: rows(board.lanes),
        });
        let props = MovesProps {
            targets: MoveTargets {
                own: rows(own),
                others: others.collect(),
            },
            refusals: case.argument(1),
            look: match case.argument::<String>(2).as_str() {
                "menu" => MoveRowLook::Menu,
                _ => MoveRowLook::Compact,
            },
            in_menu: case.argument::<Option<String>>(3).is_some(),
        };
        let mut page = VirtualDom::new_with_props(Moves, props);
        page.rebuild_in_place();
        case.assert_returns(&pieces(&dioxus_ssr::render(&page)));
    }
}

/// Dioxus panics when it draws an empty fragment again or takes it away.
#[test]
fn a_pill_of_two_texts_is_drawn_again_and_taken_away() {
    let mut page = VirtualDom::new(|| {
        let texts = [("one ", "two"), ("three ", "four")]
            .get(generation())
            .copied();
        rsx! {
            if let Some((first, second)) = texts {
                Pill { {first} {second} }
            }
        }
    });
    page.rebuild_in_place();
    assert!(dioxus_ssr::render(&page).contains("one two"));
    page.mark_dirty(ScopeId::APP);
    page.render_immediate(&mut NoOpMutations);
    assert!(dioxus_ssr::render(&page).contains("three four"));
    page.mark_dirty(ScopeId::APP);
    page.render_immediate(&mut NoOpMutations);
    assert_eq!(dioxus_ssr::render(&page), "");
}

/// The rows after one that goes stay the elements they are, with their focus.
#[test]
fn a_row_that_goes_takes_only_itself_away() {
    let mut page = VirtualDom::new(|| {
        let options = ["a", "b", "c"].into_iter().skip(generation());
        let option = |value: &'static str| ButtonGroupOption {
            value,
            label: value.to_owned(),
        };
        rsx! {
            ButtonGroup {
                options: options.map(option).collect::<Vec<_>>(),
                value: "b",
                onchange: |_| {},
                aria_label: "Letters",
            }
        }
    });
    page.rebuild_in_place();
    page.mark_dirty(ScopeId::APP);
    let edits = page.render_immediate_to_vec().edits;
    let is_removal = |edit: &&Mutation| matches!(edit, Mutation::Remove { .. });
    assert_eq!(edits.iter().filter(is_removal).count(), 1, "{edits:?}");
    assert!(
        !edits
            .iter()
            .any(|edit| matches!(edit, Mutation::SetText { .. })),
        "{edits:?}"
    );
}

/// The cases of `tests/unit/activity-mark-render.test.ts`.
#[test]
fn a_mark_with_a_name_is_a_picture_and_another_is_skipped() {
    let tag = |mark: Element| pieces(&dioxus_ssr::render_element(mark)).swap_remove(0);
    let mark = ACTIVITY_MARK_NAMES[0];
    let without = tag(rsx! {
        ActivityMark { mark }
    });
    assert!(without.contains("aria-hidden=true") && !without.contains("role="));
    // A caller names it with the property or with the plain attribute.
    for named in [
        tag(rsx! {
            ActivityMark { mark, label: "Idle" }
        }),
        tag(rsx! {
            ActivityMark { mark, "aria-label": "Idle" }
        }),
    ] {
        assert!(
            named.contains("role=img") && named.contains("aria-label=Idle"),
            "{named}"
        );
        assert!(!named.contains("aria-hidden"), "{named}");
    }
    let titled = tag(rsx! {
        ActivityMark { mark, title { "Idle for 3m" } }
    });
    assert!(titled.contains("role=img") && !titled.contains("aria-hidden"));
}

/// A page whose icons come after its first drawing.
struct OneIcon;

impl IconCatalogSource for OneIcon {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        let text = "MadeUp\tlucide-made-up\t<path d=\"M1 1\"></path>".to_owned();
        async { Ok(text) }.boxed_local()
    }
}

impl Outside for OneIcon {
    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        Rc::new(Self)
    }
}

#[test]
fn a_column_shows_its_icon_when_the_catalog_has_come() {
    let mut page = VirtualDom::new(|| {
        use_outside_provider(|| Rc::new(OneIcon));
        let icon = Some("made-up".to_owned());
        rsx! {
            ColumnGlyph { column: ColumnIcon { icon, role: None }, size: 16.0 }
        }
    });
    page.rebuild_in_place();
    assert!(dioxus_ssr::render(&page).contains("column-glyph-dot"));
    for _ in 0..4 {
        page.wait_for_work().now_or_never();
        page.render_immediate(&mut NoOpMutations);
    }
    assert!(dioxus_ssr::render(&page).contains("lucide-made-up"));
}

/// An agent can give a column another icon while it is drawn. Nothing else loads the icons then.
#[test]
fn a_column_that_gets_another_icon_loads_the_icons_itself() {
    static NAME: GlobalSignal<&str> = Signal::global(|| "flask-conical");
    let mut page = VirtualDom::new(|| {
        use_outside_provider(|| Rc::new(OneIcon));
        let icon = Some(NAME.read().to_string());
        rsx! {
            ColumnGlyph { column: ColumnIcon { icon, role: None }, size: 16.0 }
        }
    });
    page.rebuild_in_place();
    while page.wait_for_work().now_or_never().is_some() {
        page.render_immediate(&mut NoOpMutations);
    }
    assert!(dioxus_ssr::render(&page).contains("lucide-flask-conical"));

    page.in_scope(ScopeId::ROOT, || *NAME.write() = "made-up");
    page.render_immediate(&mut NoOpMutations);
    // The icons were not there yet, so nothing had loaded them before.
    let changed = dioxus_ssr::render(&page);
    assert!(changed.contains("column-glyph-dot"), "{changed}");
    assert!(!changed.contains("lucide-"), "{changed}");

    while page.wait_for_work().now_or_never().is_some() {
        page.render_immediate(&mut NoOpMutations);
    }
    assert!(dioxus_ssr::render(&page).contains("lucide-made-up"));
}

/// A name another version saved, and a column that never had one.
#[test]
fn a_column_without_a_known_icon_is_a_dot_in_its_color() {
    let mut page = VirtualDom::new(|| {
        use_outside_provider(|| Rc::new(OneIcon));
        let column = |icon: Option<&str>| ColumnIcon {
            icon: icon.map(str::to_owned),
            role: None,
        };
        rsx! {
            ColumnGlyph { column: column(Some("nonsense")), size: 16.0, color: "#ff0000" }
            ColumnGlyph { column: column(None), size: 16.0, color: "#00ff00" }
        }
    });
    page.rebuild_in_place();
    for _ in 0..4 {
        page.wait_for_work().now_or_never();
        page.render_immediate(&mut NoOpMutations);
    }
    let drawn = dioxus_ssr::render(&page);
    assert_eq!(drawn.matches("column-glyph-dot").count(), 2, "{drawn}");
    assert!(drawn.contains("#ff0000") && drawn.contains("#00ff00"));
}

/// Else the first column would show for a choice that points somewhere else.
#[test]
fn a_column_that_is_not_on_the_board_stays_chosen_and_says_so() {
    let mut page = VirtualDom::new(|| {
        use_outside_provider(|| Rc::new(Early));
        use_core_provider(|| Core::new(FakeCore::default()));
        let review = ColumnPickerChoice {
            value: "Review".to_owned(),
            name: "Review".to_owned(),
            color: None,
            icon: ColumnIcon {
                icon: None,
                role: None,
            },
        };
        rsx! {
            ColumnPicker {
                value: "Shipped",
                columns: vec![review],
                onchange: |_| {},
                test_id: "column",
                aria_label: "Column",
            }
        }
    });
    page.rebuild_in_place();
    let drawn = dioxus_ssr::render(&page);
    assert!(drawn.contains("Shipped (not on this board)"), "{drawn}");
}

#[test]
fn a_meter_has_the_bars_of_its_scale() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "meter-bars") {
        case.assert_returns(&priority_meter_bars(case.argument(0), case.argument(1)));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "meter-width") {
        case.assert_returns(&priority_meter_width(case.argument(0), case.argument(1)));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "device-pixels") {
        case.assert_returns(&snap_to_device_pixels(case.argument(0), case.argument(1)));
    }
}

#[test]
fn a_typed_address_finds_hosts_of_the_ssh_config() {
    let host = |alias: &str, host_name: Option<&str>, user: Option<&str>| SshConfigHost {
        alias: alias.to_owned(),
        host_name: host_name.map(str::to_owned),
        user: user.map(str::to_owned),
    };
    let mut hosts = vec![
        host("build-box", Some("build.example.com"), Some("dev")),
        host("Build-Staging", None, None),
        host("gpu-rig", Some("gpu.example.com"), None),
        host("a", None, Some("ops")),
        host("ops-box", None, Some("ops")),
    ];
    hosts.extend((0..12).map(|index| host(&format!("node-{index}"), None, None)));
    for case in load(env!("CARGO_MANIFEST_DIR"), "config-hosts") {
        let found = matching_config_hosts(&hosts, &case.argument::<String>(0));
        let shown: Vec<[String; 2]> = found
            .iter()
            .map(|host| [host.alias.clone(), describe_config_host(host)])
            .collect();
        case.assert_returns(&shown);
    }
}
