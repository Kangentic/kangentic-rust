//! A small rounded label or button.

use std::rc::Rc;

use dioxus::core::{DynamicNode, TemplateNode};
use dioxus::prelude::*;
use indexmap::IndexMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PillSize {
    /// A round button of one icon, as tall as a `Sm` pill beside it.
    Icon,
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    /// What a board card has room for.
    Card,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PillShape {
    #[default]
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PillJustify {
    #[default]
    Center,
    Start,
}

/// The element of a pill. Without one it is a button when it has an `onclick`, and a `span` when not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillElement {
    Button,
    Span,
    Div,
}

pub const PILL_CARD_SIZE_CLASS: &str = "gap-1 min-h-[22px] px-1.5 py-[3px] text-xs";

/// The padding left and right of a `Sm` pill.
pub const PILL_SM_PADDING_X_PX: f64 = 10.0;
pub const PILL_SM_MIN_WIDTH_PX: f64 = 32.0;

/// The fill and the edge of a pill in its own text's color.
pub const TINTED_PILL_FILL: &str = "color-mix(in srgb, currentColor 14%, transparent)";
pub const TINTED_PILL_EDGE: &str = "color-mix(in srgb, currentColor 35%, transparent)";

const fn size_class(size: PillSize) -> &'static str {
    match size {
        PillSize::Icon => "min-h-6 min-w-6 p-1",
        PillSize::Xs => "gap-1.5 min-h-[22px] px-2.5 py-[3px] text-xs",
        PillSize::Sm => "gap-1 min-h-6 min-w-[32px] px-2.5 py-1 text-xs",
        PillSize::Md => "gap-1.5 min-h-7 min-w-[40px] px-3 py-1.5 text-xs",
        PillSize::Lg => "gap-2 min-h-9 min-w-[48px] px-4 py-2 text-sm",
        PillSize::Card => PILL_CARD_SIZE_CLASS,
    }
}

/// Puts each run of text among the children in a `span` that is as tall as its capitals, so it stands in the
/// middle of the pill.
fn trim_text_children(children: &VNode) -> VNode {
    let mut nodes = children.dynamic_nodes.clone();
    // The first text of a run takes in the ones right after it.
    let mut run: Option<(usize, String)> = None;
    let close = |nodes: &mut Box<[DynamicNode]>, run: &mut Option<(usize, String)>| {
        if let Some((place, text)) = run.take()
            && !text.trim().is_empty()
            && let Ok(trimmed) = rsx! {
                span { class: "[text-box:trim-both_cap_alphabetic]", "{text}" }
            }
        {
            nodes[place] = DynamicNode::Fragment(vec![trimmed]);
        }
    };
    for root in children.template.roots {
        let TemplateNode::Dynamic { id } = root else {
            if let TemplateNode::Text { text } = root
                && !text.trim().is_empty()
            {
                tracing::error!(
                    "Pill: write the text {text:?} as {{\"...\"}}, or it is not in the middle"
                );
            }
            close(&mut nodes, &mut run);
            continue;
        };
        match &children.dynamic_nodes[*id] {
            DynamicNode::Text(text) => match &mut run {
                Some((_, together)) => {
                    together.push_str(&text.value);
                    // Never an empty fragment: Dioxus panics when it draws one again or takes it away.
                    nodes[*id] = DynamicNode::default();
                }
                None => run = Some((*id, text.value.clone())),
            },
            DynamicNode::Fragment(parts) => {
                close(&mut nodes, &mut run);
                nodes[*id] = DynamicNode::Fragment(parts.iter().map(trim_text_children).collect());
            }
            DynamicNode::Component(_) => close(&mut nodes, &mut run),
            DynamicNode::Placeholder(_) => {}
        }
    }
    close(&mut nodes, &mut run);
    VNode::new(
        children.key.clone(),
        children.template,
        nodes,
        children.dynamic_attrs.clone(),
    )
}

/// Text in a [`Pill`] that the original writes as `<Trans>`. The pill leaves it as it is, and it stands a
/// little lower than other text.
#[component]
pub fn Trans(children: Element) -> Element {
    children
}

/// A pill. Write a text in it as a value, `{t!("Optional")}` or `{"git"}`, and never as a bare literal.
#[component]
pub fn Pill(
    #[props(default)] size: PillSize,
    #[props(default)] shape: PillShape,
    #[props(default)] justify: PillJustify,
    /// `as` in the original.
    element: Option<PillElement>,
    #[props(default)] class: String,
    #[props(default)] disabled: bool,
    onclick: Option<EventHandler<MouseEvent>>,
    /// The pointer or the focus came to it: `onPointerEnter` and `onFocus` in the original.
    onarrive: Option<EventHandler<()>>,
    /// What a [`Tooltip`](crate::Tooltip) puts on it goes here too.
    #[props(extends = GlobalAttributes)]
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let element = element.unwrap_or(if onclick.is_some() {
        PillElement::Button
    } else {
        PillElement::Span
    });
    let justify = match justify {
        PillJustify::Center => "justify-center",
        PillJustify::Start => "justify-start",
    };
    let shape = match shape {
        PillShape::Round => "rounded-full",
        PillShape::Square => "rounded-lg",
    };
    let size = size_class(size);
    let interactive = if element == PillElement::Button {
        "cursor-pointer"
    } else {
        ""
    };
    let class = format!(
        "inline-flex items-center {justify} select-none {size} {shape} {interactive} {class}"
    );
    let children = trim_text_children(&children?);
    let press = move |event: MouseEvent| {
        if let Some(onclick) = onclick {
            onclick.call(event);
        }
    };
    let arrive = move || {
        if let Some(onarrive) = onarrive {
            onarrive.call(());
        }
    };
    match element {
        PillElement::Button => rsx! {
            button { r#type: "button", class, disabled, onclick: press, onpointerenter: move |_| arrive(), onfocusin: move |_| arrive(), ..attributes, {children} }
        },
        PillElement::Span => rsx! {
            span { class, onclick: press, onpointerenter: move |_| arrive(), onfocusin: move |_| arrive(), ..attributes, {children} }
        },
        PillElement::Div => rsx! {
            div { class, onclick: press, onpointerenter: move |_| arrive(), onfocusin: move |_| arrive(), ..attributes, {children} }
        },
    }
}

/// The size of the pills of labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LabelPillSize {
    #[default]
    Sm,
    Card,
}

/// One pill for each label.
#[component]
pub fn LabelPillItems(
    labels: Vec<String>,
    #[props(into)] label_colors: Rc<IndexMap<String, String>>,
    #[props(default)] size: LabelPillSize,
) -> Element {
    label_pill_items(labels, &label_colors, size)
}

/// [`LabelPillItems`] inside the component that calls it. A board has hundreds of these.
pub(crate) fn label_pill_items(
    labels: Vec<String>,
    label_colors: &IndexMap<String, String>,
    size: LabelPillSize,
) -> Element {
    let size = match size {
        LabelPillSize::Sm => PillSize::Sm,
        LabelPillSize::Card => PillSize::Card,
    };
    rsx! {
        for label in labels {
            {
                let look = label_pill_look(label_colors.get(&label).map(String::as_str));
                rsx! {
                    Pill { size, class: look.class, style: look.style, {label.clone()} }
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelPillLook {
    pub class: &'static str,
    pub style: Option<String>,
}

/// How a label's pill looks in its color, or without one.
#[must_use]
pub fn label_pill_look(color: Option<&str>) -> LabelPillLook {
    match color.filter(|color| !color.is_empty()) {
        None => LabelPillLook {
            class: "bg-surface-hover/60 text-fg-muted",
            style: None,
        },
        Some(color) => LabelPillLook {
            class: "font-medium border",
            style: Some(tinted_pill_style(color)),
        },
    }
}

/// The style of a pill in one color.
#[must_use]
pub fn tinted_pill_style(color: &str) -> String {
    let color = one_value(color);
    format!("color:{color};background-color:{TINTED_PILL_FILL};border-color:{TINTED_PILL_EDGE}")
}

/// A color as one property of a `style` text. A color comes from settings a team shares, so it can be any
/// text. React sets each property by itself, and the browser refuses one with more than a value in it.
#[must_use]
pub(crate) fn one_value(color: &str) -> &str {
    if color.contains(';') { "" } else { color }
}
