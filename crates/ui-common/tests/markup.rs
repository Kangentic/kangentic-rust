//! Each component as HTML beside what the original draws with the same props, and the plain functions.
//! `fixtures/record.ts` has the same cases by the same names.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a case that does not read as expected fails its test"
)]

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::load;
use kangentic_shared_types::SshConfigHost;
use kangentic_ui_common::Pill;
use kangentic_ui_common::backlog::priority_meter::{
    PriorityMeter, priority_meter_bars, priority_meter_width, snap_to_device_pixels,
};
use kangentic_ui_common::button_group::{ButtonGroup, ButtonGroupOption, ButtonGroupSize};
use kangentic_ui_common::centered_spinner::CenteredSpinner;
use kangentic_ui_common::count_badge::{CountBadge, CountBadgeSize, CountBadgeTone, CountBadgeVariant};
use kangentic_ui_common::disclosure_section::DisclosureSection;
use kangentic_ui_common::external_link_button::ExternalLinkButton;
use kangentic_ui_common::field::Field;
use kangentic_ui_common::header_action_button::{HeaderActionButton, HeaderActionSize};
use kangentic_ui_common::host_address::{describe_config_host, matching_config_hosts};
use kangentic_ui_common::icon_badge::{IconBadge, IconBadgeKind, IconBadgePlacement};
use kangentic_ui_common::icon_slot::IconSlot;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_common::pill::{PillElement, PillJustify, PillShape, PillSize};
use kangentic_ui_common::segmented_control::{
    SegmentedControl, SegmentedControlGround, SegmentedControlOption,
};
use kangentic_ui_common::setting_text::SettingText;
use kangentic_ui_common::stack_chevron::StackChevron;
use kangentic_ui_common::tabs::{TabItem, Tabs, TabsFit};
use kangentic_ui_common::toggle_card::{ToggleCard, ToggleIndicator};
use kangentic_ui_common::vendor_mark::{AgentLogo, ArtifactPlatformLogo};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INBOX;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};

const CLOSED_BY_THEMSELVES: [&str; 11] = [
    "path", "rect", "circle", "line", "polyline", "polygon", "ellipse", "input", "img", "br", "col",
];

fn plain(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&#60;", "<")
        .replace("&gt;", ">")
        .replace("&#62;", ">")
        .replace("&#38;", "&")
        .replace("&amp;", "&")
}

/// The attributes of a tag, sorted. Dioxus writes `disabled=true` where React writes `disabled=""`.
fn attributes(mut rest: &str) -> Vec<String> {
    let mut found = Vec::new();
    while let Some((name, after)) = rest.split_once('=') {
        let name = name.trim();
        if let Some(quoted) = after.strip_prefix('"') {
            let (value, after) = quoted.split_once('"').expect("a closed value");
            let value = if name == "class" {
                plain(value).split_whitespace().collect::<Vec<_>>().join(" ")
            } else {
                plain(value)
            };
            found.push(format!("{name}={value}"));
            rest = after;
        } else {
            let end = after.find([' ', '/']).unwrap_or(after.len());
            if &after[..end] != "false" {
                found.push(format!("{name}="));
            }
            rest = &after[end..];
        }
    }
    found.sort_unstable();
    found
}

/// The markup as a list of tags and texts, as `pieces` in `record.ts` does it.
fn pieces(html: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut ends_in_text = false;
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.split_once("-->").expect("a closed comment").1;
            continue;
        }
        if let Some(tag) = rest.strip_prefix('<') {
            let (tag, after) = tag.split_once('>').expect("a closed tag");
            rest = after;
            let end = tag.find([' ', '>']).unwrap_or(tag.len());
            let (name, more) = tag.split_at(end);
            let name = name.trim_end_matches(|letter| letter == '/' && name.len() > 1);
            if name
                .strip_prefix('/')
                .is_some_and(|name| CLOSED_BY_THEMSELVES.contains(&name))
            {
                continue;
            }
            let mut piece = vec![format!("<{name}")];
            piece.extend(attributes(more));
            found.push(piece.join(" | "));
            ends_in_text = false;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = plain(&rest[..end]);
            match found.last_mut().filter(|_| ends_in_text) {
                Some(last) => last.push_str(&text),
                None => found.push(text),
            }
            ends_in_text = true;
            rest = &rest[end..];
        }
    }
    found
}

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
    [Problems, Ready, Uncommitted, Unpushed, Running, Idle, Attention]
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
