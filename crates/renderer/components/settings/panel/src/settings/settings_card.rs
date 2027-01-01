//! The cards every settings tab is made of, and the rows that stand in them.

use dioxus::core::{DynamicNode, TemplateNode, current_scope_id};
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::fields::setting_text::{SETTING_DESCRIPTION_CLASS, SETTING_LABEL_CLASS};
use kangentic_ui_common::page::{self, ElementRef, WebEvent as _};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CHECK, CHEVRON_DOWN, EXTERNAL_LINK, INFO, TRIANGLE_EXCLAMATION_POINT,
};
use wasm_bindgen::JsCast as _;

use super::settings_search::{use_any_setting_visible, use_setting_visible};
use super::shared::ToggleSwitch;
use crate::number::text;

/// From the edge of a card to its tiles.
const CARD_BODY_INSET: &str = "12px";
const TILE_GAP: &str = "6px";
const TILE_INSET: &str = "16px";
const NESTED_TILE_INDENT: &str = "30px";
const TABLE_SIDE_TILE_INSET: &str = "10px";

/// What does something of its own when it is clicked, so the row around it does nothing.
const OWN_CLICK_SELECTOR: &str = "button, a, input, select, textarea, [role=\"switch\"]";

/// A bar in the place of a text that is not there yet.
pub const SKELETON_BAR_CLASS: &str = "rounded-sm bg-fg/[0.08]";

/// Whether a click in this row was on the row, and not on a control in it.
fn is_on_the_row(event: &MouseEvent, row: &ElementRef) -> bool {
    let target = event.web().and_then(|event| page::target_node(&event));
    let target = target.and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    let control = target.and_then(|target| target.closest(OWN_CLICK_SELECTOR).ok().flatten());
    !control.is_some_and(|control| row.contains(Some(&control)))
}

/// Whether anything was given to draw: `Children.toArray(children).length > 0`. A component counts, whatever it
/// draws.
fn has_content(children: &Element) -> bool {
    fn any(node: &VNode) -> bool {
        node.template.roots.iter().any(|root| match root {
            TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
                DynamicNode::Placeholder(_) => false,
                DynamicNode::Fragment(parts) => parts.iter().any(any),
                DynamicNode::Component(_) | DynamicNode::Text(_) => true,
            },
            TemplateNode::Element { .. } | TemplateNode::Text { .. } => true,
        })
    }
    children.as_ref().is_ok_and(any)
}

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

fn row_test_id(search_id: Option<&String>) -> Option<String> {
    search_id.map(|search_id| format!("setting-row-{search_id}"))
}

/// A group of settings under a title. With `checked` and `onchange` the title is a switch.
#[component]
pub fn SettingsCard(
    icon: Element,
    #[props(into)] label: String,
    #[props(into)] description: Option<String>,
    #[props(into)] search_id: Option<String>,
    /// The settings in it. A search that finds one of them shows the card.
    #[props(default)]
    search_ids: Vec<String>,
    checked: Option<bool>,
    onchange: Option<EventHandler<bool>>,
    #[props(into)] info: Option<String>,
    /// Why it cannot be used now. The title is then paler.
    #[props(into)]
    requirement: Option<String>,
    #[props(into)] tag: Option<String>,
    children: Element,
    header_action: Option<Element>,
    title_adornment: Option<Element>,
    /// Bars in place of the icon and the title, until what they say is known.
    #[props(default)]
    placeholder: bool,
    #[props(into)] test_id: Option<String>,
) -> Element {
    let ids: Vec<&str> = search_id
        .iter()
        .chain(&search_ids)
        .map(String::as_str)
        .collect();
    let is_visible = use_any_setting_visible(&ids);
    let row = page::use_element_ref();
    if !is_visible {
        return rsx! {};
    }
    let switch = checked.zip(onchange);
    let dimmed = if requirement.is_some() {
        "opacity-50"
    } else {
        ""
    };
    let look = if switch.is_some() {
        "cursor-pointer select-none transition-colors hover:bg-surface-hover/40"
    } else {
        ""
    };
    let own_test_id = search_id
        .as_ref()
        .map(|search_id| format!("settings-card-{search_id}"));
    let clicked = row.clone();
    let has_body = has_content(&children);
    rsx! {
        section {
            class: "rounded-lg border border-edge",
            "data-testid": test_id.or(own_test_id),
            aria_label: label.clone(),
            aria_busy: placeholder.then_some("true"),
            div { style: "padding:{TILE_GAP} {CARD_BODY_INSET}",
                div {
                    onmounted: move |event| row.keep(&event),
                    onclick: move |event| {
                        if let Some((checked, onchange)) = switch.filter(|_| is_on_the_row(&event, &clicked)) {
                            onchange.call(!checked);
                        }
                    },
                    style: "padding-left:{TILE_INSET};padding-right:{TILE_INSET};padding-top:8px;padding-bottom:8px;column-gap:12px",
                    class: "flex items-center rounded-md {look}",
                    span {
                        class: "flex flex-shrink-0 justify-center text-fg-muted {dimmed}",
                        style: "width:16px",
                        aria_hidden: "true",
                        if placeholder {
                            span { class: "block h-4 w-4 {SKELETON_BAR_CLASS}" }
                        } else {
                            {icon}
                        }
                    }
                    div { class: "min-w-0 flex-1",
                        div { class: "flex items-center gap-1.5",
                            h3 { class: "{SETTING_LABEL_CLASS} font-semibold {dimmed}",
                                if placeholder {
                                    span { class: "my-1 block h-3 w-[84px] {SKELETON_BAR_CLASS}", aria_hidden: "true" }
                                    span { class: "sr-only", {label.clone()} }
                                } else {
                                    {label.clone()}
                                }
                            }
                            {title_adornment}
                            if let Some(info) = filled(info) {
                                InfoTip { label: label.clone(), text: info }
                            }
                            if let Some(requirement) = filled(requirement) {
                                SettingTag { {requirement} }
                            }
                            if let Some(tag) = filled(tag) {
                                SettingTag { {tag} }
                            }
                        }
                        if let Some(description) = filled(description) {
                            p { class: "{SETTING_DESCRIPTION_CLASS} mt-0.5 {dimmed}", {description} }
                        }
                    }
                    if let Some((checked, onchange)) = switch {
                        ToggleSwitch {
                            checked,
                            onchange,
                            aria_label: label.clone(),
                            test_id: row_test_id(search_id.as_ref()),
                        }
                    } else if let Some(header_action) = header_action {
                        div { class: "flex flex-shrink-0", {header_action} }
                    }
                }
            }
            if has_body {
                div {
                    class: "flex flex-col",
                    style: "padding-left:{CARD_BODY_INSET};padding-right:{CARD_BODY_INSET};padding-bottom:{CARD_BODY_INSET};row-gap:{TILE_GAP}",
                    {children}
                }
            }
        }
    }
}

/// The icon whose tooltip explains a setting.
#[component]
pub fn InfoTip(label: String, text: String) -> Element {
    rsx! {
        Tooltip {
            label: text,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    aria_label: t!("About {label}", label = &label),
                    class: "flex flex-shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                    ..tip,
                    Icon { icon: INFO, size: 13.0 }
                }
            },
        }
    }
}

/// A short word in a frame, after a label.
#[component]
pub fn SettingTag(children: Element) -> Element {
    rsx! {
        span { class: "flex-shrink-0 rounded border border-edge px-1.5 text-[11px] leading-[18px] text-fg-muted",
            {children}
        }
    }
}

/// The box a row stands in.
#[component]
pub fn CardTile(
    children: Element,
    #[props(into, default)] class: String,
    #[props(into)] test_id: Option<String>,
    /// For a tile that is dragged: what the drag needs, and its style. In the order of their names.
    #[props(extends = GlobalAttributes)]
    attributes: Vec<Attribute>,
) -> Element {
    rsx! {
        div {
            class: "rounded-md bg-surface-hover/40 py-3 {class}",
            padding_left: TILE_INSET,
            padding_right: TILE_INSET,
            "data-testid": test_id,
            ..attributes,
            {children}
        }
    }
}

/// The last row of a list, which adds to it.
#[component]
pub fn CardAddRow(
    children: Element,
    onclick: EventHandler<()>,
    #[props(default)] disabled: bool,
    #[props(into)] test_id: Option<String>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| onclick.call(()),
            disabled,
            "data-testid": test_id,
            class: "flex w-full cursor-pointer select-none items-center justify-center gap-1.5 rounded-md border border-dashed border-edge/70 py-2 text-xs text-fg-muted transition-colors hover:border-edge hover:text-fg-tertiary disabled:cursor-default disabled:opacity-50",
            {children}
        }
    }
}

/// A tile that opens under its title, and says how many there are in it.
#[component]
pub fn CardGroupTile(
    #[props(into)] label: String,
    count: usize,
    open: bool,
    ontoggle: EventHandler<()>,
    children: Element,
    #[props(into)] test_id: Option<String>,
) -> Element {
    let body_id = use_hook(|| format!("card-group-{}", current_scope_id().0));
    let turned = if open { "rotate-180" } else { "" };
    let part = |name: &str| test_id.as_ref().map(|test_id| format!("{test_id}-{name}"));
    let (toggle_id, body_test_id) = (part("toggle"), part("body"));
    rsx! {
        section {
            class: "rounded-md bg-surface-hover/40",
            aria_label: label.clone(),
            "data-testid": test_id,
            div { style: "padding:4px",
                button {
                    r#type: "button",
                    onclick: move |_| ontoggle.call(()),
                    aria_expanded: if open { "true" } else { "false" },
                    aria_controls: body_id.clone(),
                    class: "group flex w-full cursor-pointer items-center gap-2 rounded text-left transition-colors hover:bg-surface-hover/50",
                    style: "padding-left:12px;padding-right:12px;padding-top:8px;padding-bottom:8px",
                    "data-testid": toggle_id,
                    span { class: SETTING_LABEL_CLASS, {label.clone()} }
                    CountBadge {
                        count,
                        variant: CountBadgeVariant::Tinted,
                        size: CountBadgeSize::Pill,
                        class: "text-fg-muted",
                    }
                    Icon {
                        icon: CHEVRON_DOWN,
                        size: 16.0,
                        class: "card-group-chevron ml-auto flex-shrink-0 text-fg-muted group-hover:text-fg {turned}",
                    }
                }
            }
            div {
                id: body_id.clone(),
                class: "card-group-body",
                style: if open { "grid-template-rows:1fr;visibility:visible" } else { "grid-template-rows:0fr;visibility:hidden" },
                "data-testid": body_test_id,
                div { class: "min-h-0 overflow-hidden",
                    div { style: "padding-left:{TILE_INSET};padding-right:{TILE_INSET};padding-top:4px;padding-bottom:12px",
                        {children}
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardStatusTone {
    #[default]
    Neutral,
    Ready,
    Caution,
    Failure,
}

/// How something stands: a name, what it is now, and a bar while it goes on.
#[component]
pub fn CardStatusRow(
    #[props(into)] label: String,
    #[props(into)] value: String,
    #[props(default)] tone: CardStatusTone,
    /// Of 100.
    percent: Option<f64>,
    #[props(into)] progress_label: Option<String>,
    #[props(into)] test_id: Option<String>,
    #[props(into)] value_test_id: Option<String>,
) -> Element {
    let label_tone = match tone {
        CardStatusTone::Caution => "text-warning",
        CardStatusTone::Failure => "text-danger",
        CardStatusTone::Neutral | CardStatusTone::Ready => "text-fg",
    };
    let part = |name: &str| test_id.as_ref().map(|test_id| format!("{test_id}-{name}"));
    let label_id = part("label");
    let value_id = value_test_id.or_else(|| part("text"));
    rsx! {
        CardTile { class: "flex flex-col gap-2", test_id,
            div { class: "flex items-center justify-between gap-3",
                span { class: "flex flex-shrink-0 items-center gap-1.5",
                    if matches!(tone, CardStatusTone::Caution | CardStatusTone::Failure) {
                        Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 14.0, class: label_tone }
                    }
                    span { class: "text-sm font-medium {label_tone}", "data-testid": label_id, {label} }
                }
                Tooltip {
                    label: value.clone(),
                    describe: false,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "flex min-w-0 items-center gap-1.5 whitespace-nowrap text-[13px] tabular-nums text-fg-secondary",
                            "data-testid": value_id.clone(),
                            ..tip,
                            if tone == CardStatusTone::Ready {
                                Icon { icon: CHECK, size: 14.0, class: "flex-shrink-0 text-emerald-500" }
                            }
                            span { class: "truncate", {value.clone()} }
                        }
                    },
                }
            }
            if let Some(percent) = percent {
                ProgressTrack { percent, label: progress_label }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardLink {
    pub label: String,
    pub href: String,
}

/// A name with one or two links after it.
#[component]
pub fn CardLinkRow(
    #[props(into)] label: String,
    links: Vec<CardLink>,
    onopen: EventHandler<String>,
    #[props(into)] test_id: Option<String>,
) -> Element {
    let link_id = test_id.as_ref().map(|test_id| format!("{test_id}-link"));
    let last = links.len().saturating_sub(1);
    let links = links.into_iter().enumerate().map(|(index, link)| {
        let link_id = link_id.clone();
        rsx! {
            Fragment { key: "{link.href}",
                if index > 0 {
                    span { class: "text-fg-muted", {t!("and", context: "between two links")} }
                }
                Tooltip {
                    label: link.href.clone(),
                    draw: move |tip: Vec<Attribute>| {
                        let href = link.href.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| onopen.call(href.clone()),
                                class: "inline-flex cursor-pointer items-center gap-1 rounded text-accent hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
                                "data-testid": link_id.clone(),
                                ..tip,
                                {link.label.clone()}
                                if index == last {
                                    Icon { icon: EXTERNAL_LINK, size: 12.0 }
                                }
                            }
                        }
                    },
                }
            }
        }
    });
    rsx! {
        CardTile { class: "flex items-center justify-between gap-3", test_id,
            span { class: "flex-shrink-0 text-sm font-medium text-fg", {label} }
            span { class: "flex min-w-0 items-center gap-1.5 whitespace-nowrap text-[13px] text-fg-secondary",
                {links}
            }
        }
    }
}

#[component]
fn ProgressTrack(percent: f64, label: Option<String>) -> Element {
    let width = percent.clamp(0.0, 100.0);
    rsx! {
        div {
            class: "h-1.5 overflow-hidden rounded-full bg-edge",
            role: "progressbar",
            aria_label: label,
            aria_valuenow: text(js::round(width)),
            aria_valuemin: "0",
            aria_valuemax: "100",
            div {
                class: "h-full rounded-full bg-accent transition-[width] duration-300",
                style: "width:{text(width)}%",
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardSourceTone {
    #[default]
    Neutral,
    Ready,
    Muted,
    Caution,
}

/// The switch at the end of a [`CardSource`].
#[derive(Debug, Clone, PartialEq)]
pub struct CardSourceToggle {
    pub checked: bool,
    pub onchange: EventHandler<bool>,
    pub test_id: Option<String>,
}

/// A line of a [`CardSourceList`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CardSource {
    pub label: String,
    pub info: Option<String>,
    pub value: Option<String>,
    pub tone: CardSourceTone,
    /// Drawn before `value` when the tone is [`CardSourceTone::Caution`].
    pub problem: Option<String>,
    /// Of 100.
    pub percent: Option<f64>,
    pub progress_label: Option<String>,
    /// Why it cannot be used now, in place of `value`.
    pub requirement: Option<String>,
    /// Without one it is always on.
    pub toggle: Option<CardSourceToggle>,
    pub test_id: Option<String>,
}

/// Lines in one tile, each with what it holds and a switch.
#[component]
pub fn CardSourceList(
    lines: Vec<CardSource>,
    #[props(into)] test_id: Option<String>,
    /// Without the switches.
    #[props(default)]
    read_only: bool,
) -> Element {
    rsx! {
        CardTile { test_id,
            div { class: "-my-3 flex flex-col divide-y divide-edge/60",
                for line in lines {
                    CardSourceLine { key: "{line.label}", line, read_only }
                }
            }
        }
    }
}

#[component]
fn CardSourceLine(line: CardSource, read_only: bool) -> Element {
    let CardSource {
        label,
        info,
        value,
        tone,
        problem,
        percent,
        progress_label,
        requirement,
        toggle,
        test_id,
    } = line;
    let is_unavailable = requirement.is_some();
    let dimmed = if is_unavailable { "opacity-50" } else { "" };
    let value_tone = if tone == CardSourceTone::Muted {
        "text-fg-muted"
    } else {
        "text-fg-secondary"
    };
    let part = |name: &str| test_id.as_ref().map(|test_id| format!("{test_id}-{name}"));
    let (value_id, locked_id) = (part("value"), part("locked"));
    let problem = filled(problem).filter(|_| tone == CardSourceTone::Caution);
    let always_on = t!("{label}, always on", label = &label);
    rsx! {
        div { class: "flex flex-col gap-2 py-3", "data-testid": test_id,
            div { class: "flex items-center gap-3",
                div { class: "flex min-w-0 flex-1 items-center gap-1.5",
                    if tone == CardSourceTone::Caution && !is_unavailable {
                        Icon {
                            icon: TRIANGLE_EXCLAMATION_POINT,
                            size: 14.0,
                            class: "flex-shrink-0 text-warning",
                        }
                    }
                    span { class: "{SETTING_LABEL_CLASS} {dimmed}", {label.clone()} }
                    if let Some(info) = filled(info) {
                        InfoTip { label: label.clone(), text: info }
                    }
                }
                if let Some(requirement) = requirement {
                    SettingTag { {requirement} }
                } else {
                    span {
                        class: "flex items-center gap-1.5 whitespace-nowrap text-[13px] tabular-nums {value_tone}",
                        "data-testid": value_id,
                        if tone == CardSourceTone::Ready {
                            Icon { icon: CHECK, size: 14.0, class: "flex-shrink-0 text-emerald-500" }
                        }
                        if let Some(problem) = problem {
                            span {
                                span { class: "text-warning", {problem} }
                                if let Some(value) = filled(value) {
                                    ", {value}"
                                }
                            }
                        } else {
                            {value}
                        }
                    }
                }
                if !read_only {
                    if let Some(toggle) = toggle {
                        ToggleSwitch {
                            checked: toggle.checked,
                            onchange: toggle.onchange,
                            aria_label: label,
                            test_id: toggle.test_id,
                        }
                    } else {
                        ToggleSwitch {
                            checked: true,
                            onchange: |_| {},
                            disabled: true,
                            read_only: true,
                            aria_label: always_on,
                            disabled_reason: t!("Always on while the index is on"),
                            test_id: locked_id,
                        }
                    }
                }
            }
            if let Some(percent) = percent.filter(|_| !is_unavailable) {
                ProgressTrack { percent, label: progress_label }
            }
        }
    }
}

/// A setting with its control under its name, or after it with `inline`.
#[component]
pub fn CardRow(
    #[props(into)] label: String,
    #[props(into)] description: String,
    #[props(into)] search_id: Option<String>,
    children: Element,
    label_trailing: Option<Element>,
    /// At the end of the line of the name.
    trailing: Option<Element>,
    #[props(default)] inline: bool,
) -> Element {
    if !use_setting_visible(search_id.as_deref()) {
        return rsx! {};
    }
    rsx! {
        div {
            class: if inline { "flex items-center gap-3 rounded-md bg-surface-hover/40 py-3" } else { "flex flex-col gap-1.5 rounded-md bg-surface-hover/40 py-3" },
            style: "padding-left:{TILE_INSET};padding-right:{TILE_INSET}",
            "data-testid": row_test_id(search_id.as_ref()),
            div { class: if inline { "flex items-center gap-1.5 min-w-0 flex-1" } else { "flex items-center gap-1.5 " },
                span { class: SETTING_LABEL_CLASS, {label.clone()} }
                InfoTip { label, text: description }
                {label_trailing}
                if let Some(trailing) = trailing {
                    div { class: "ml-auto flex min-w-0 items-center", {trailing} }
                }
            }
            {children}
        }
    }
}

/// The names over the columns of [`CardTableRow`]s.
#[component]
pub fn CardTableHeads(
    #[props(into)] label: String,
    switch_columns: Vec<String>,
    #[props(into)] side: String,
) -> Element {
    let count = switch_columns.len();
    rsx! {
        div {
            class: "grid items-center text-xs text-fg-muted",
            style: "grid-template-columns:minmax(0, 1fr) repeat({count}, 56px) 10px 148px;column-gap:{TILE_GAP};padding-left:{TILE_INSET};padding-bottom:2px",
            span { {label} }
            for column in switch_columns {
                span { key: "{column}", class: "text-center", {column.clone()} }
            }
            span {}
            span { style: "padding-left:{TABLE_SIDE_TILE_INSET}", {side} }
        }
    }
}

/// A setting with a switch in each column, and a tile of its own at the side.
#[component]
pub fn CardTableRow(
    #[props(into)] label: String,
    #[props(into)] description: String,
    #[props(into)] search_id: Option<String>,
    switches: Vec<Element>,
    side: Element,
    footer: Option<Element>,
) -> Element {
    if !use_setting_visible(search_id.as_deref()) {
        return rsx! {};
    }
    let count = switches.len();
    rsx! {
        div { "data-testid": row_test_id(search_id.as_ref()),
            div {
                class: "grid",
                style: "grid-template-columns:minmax(0, 1fr) 148px;column-gap:{TILE_GAP}",
                div {
                    class: "grid items-center rounded-md bg-surface-hover/40 py-3",
                    style: "padding-left:{TILE_INSET};padding-right:{TILE_INSET};grid-template-columns:minmax(0, 1fr) repeat({count}, 56px);column-gap:{TILE_GAP}",
                    div { class: "flex min-w-0 items-center gap-1.5",
                        span { class: SETTING_LABEL_CLASS, {label.clone()} }
                        InfoTip { label, text: description }
                    }
                    for (index , cell) in switches.into_iter().enumerate() {
                        div { key: "{index}", class: "flex justify-center", {cell} }
                    }
                }
                div {
                    class: "flex items-center justify-center rounded-md bg-surface-hover/40",
                    style: "padding-left:{TABLE_SIDE_TILE_INSET};padding-right:{TABLE_SIDE_TILE_INSET}",
                    {side}
                }
            }
            {footer}
        }
    }
}

/// A setting with a few fixed choices.
#[component]
pub fn CardChoiceRow<Value: Clone + PartialEq + 'static>(
    #[props(into)] label: String,
    #[props(into)] description: String,
    #[props(into)] search_id: Option<String>,
    options: Vec<SegmentedControlOption<Value>>,
    value: Value,
    onchange: EventHandler<Value>,
    #[props(into)] test_id: Option<String>,
    /// Shows the description under the name and not in a tooltip.
    #[props(default)]
    inline_description: bool,
    children: Element,
) -> Element {
    if !use_setting_visible(search_id.as_deref()) {
        return rsx! {};
    }
    rsx! {
        div {
            class: "flex flex-col gap-1.5 rounded-md bg-surface-hover/40 py-3",
            style: "padding-left:{TILE_INSET};padding-right:{TILE_INSET}",
            "data-testid": row_test_id(search_id.as_ref()),
            div { class: "flex items-center gap-3",
                NameOfRow { label: label.clone(), description, inline_description }
                SegmentedControl {
                    options,
                    value,
                    onchange,
                    aria_label: label,
                    test_id,
                    quiet: true,
                }
            }
            {children}
        }
    }
}

/// The name of a setting, and what it does.
#[component]
fn NameOfRow(
    label: String,
    description: String,
    inline_description: bool,
    label_trailing: Option<Element>,
) -> Element {
    rsx! {
        div { class: "min-w-0 flex-1",
            div { class: "flex items-center gap-1.5",
                span { class: SETTING_LABEL_CLASS, {label.clone()} }
                if !inline_description {
                    InfoTip { label, text: description.clone() }
                }
                {label_trailing}
            }
            if inline_description {
                p { class: "{SETTING_DESCRIPTION_CLASS} mt-0.5", {description} }
            }
        }
    }
}

/// A second line of a [`CardToggleRow`], in the same tile.
#[derive(Debug, Clone, PartialEq)]
pub struct CardAttachedLine {
    pub label: String,
    pub search_id: Option<String>,
    pub control: Element,
}

/// A setting that is on or off. A click anywhere in the row changes it.
#[component]
pub fn CardToggleRow(
    #[props(into)] label: String,
    #[props(into)] description: String,
    #[props(into)] search_id: Option<String>,
    checked: bool,
    onchange: EventHandler<bool>,
    /// Shows the description under the name and not in a tooltip.
    #[props(default)]
    inline_description: bool,
    /// Further in, under the setting it belongs to.
    #[props(default)]
    nested: bool,
    #[props(default)] disabled: bool,
    label_trailing: Option<Element>,
    attached: Option<CardAttachedLine>,
) -> Element {
    let attached_id = attached
        .as_ref()
        .and_then(|attached| attached.search_id.as_ref());
    let ids: Vec<&str> = search_id
        .iter()
        .chain(attached_id)
        .map(String::as_str)
        .collect();
    let is_visible = use_any_setting_visible(&ids);
    let row = page::use_element_ref();
    if !is_visible {
        return rsx! {};
    }
    let clicked = row.clone();
    let click = move |event: MouseEvent| {
        if !disabled && is_on_the_row(&event, &clicked) {
            onchange.call(!checked);
        }
    };
    let look = if disabled {
        ""
    } else {
        "cursor-pointer select-none transition-colors hover:bg-surface-hover/70"
    };
    let line = rsx! {
        NameOfRow {
            label: label.clone(),
            description,
            inline_description,
            label_trailing,
        }
        ToggleSwitch {
            checked,
            onchange,
            disabled,
            aria_label: label,
            test_id: row_test_id(search_id.as_ref()),
        }
    };
    let indent = nested.then_some(NESTED_TILE_INDENT);
    let Some(attached) = attached else {
        return rsx! {
            div {
                onmounted: move |event| row.keep(&event),
                onclick: click,
                padding_left: TILE_INSET,
                padding_right: TILE_INSET,
                margin_left: indent,
                class: "flex items-center gap-3 rounded-md bg-surface-hover/40 py-3 {look}",
                {line}
            }
        };
    };
    rsx! {
        div { class: "rounded-md bg-surface-hover/40", margin_left: indent,
            div {
                onmounted: move |event| row.keep(&event),
                onclick: click,
                style: "padding-left:{TILE_INSET};padding-right:{TILE_INSET}",
                class: "flex items-center gap-3 rounded-t-md py-3 {look}",
                {line}
            }
            div { style: "padding-left:{TILE_INSET};padding-right:{TILE_INSET}",
                div {
                    class: "flex items-center gap-3 border-t border-edge/60 py-3",
                    "data-testid": row_test_id(attached.search_id.as_ref()),
                    span { class: "min-w-0 flex-1 text-sm font-medium text-fg-secondary", {attached.label} }
                    {attached.control}
                }
            }
        }
    }
}
