//! A pull request's pill, in its two sizes, and its button.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::platforms::artifact_platform_of;
use kangentic_shared_types::{Number, OrUnknown, PRMergeReadiness, PRState};
use kangentic_ui_kit::icon::EXTERNAL_LINK;
use kangentic_ui_kit::{Icon, IconData};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlElement;

use crate::Tooltip;
use crate::badges::link_pill_classes::{CARD_FULL_ROW_SLOT_CLASS, CARD_SLOT_CLASS};
use crate::badges::pill::{Pill, PillShape, PillSize};
use crate::marks::vendor_mark::ArtifactPlatformLogo;
use crate::marks::{ARTIFACT_PLATFORM_MARKS, mark_of};
use crate::outside::{LinkOpener, PrPillFit, PrPillForm, use_outside};
use crate::page::{self, ElementRef, SizeWatch, use_element_ref};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrLinkVariant {
    #[default]
    Default,
    /// On a board card.
    Card,
}

/// How a pill stands on its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrCardRow {
    /// Beside other pills.
    #[default]
    Share,
    /// In a row of its own.
    Full,
}

/// The mark of the host a pull request is on, when there is one to draw.
#[must_use]
pub fn pr_host_mark_id(pr_url: &str) -> Option<&'static str> {
    let platform = artifact_platform_of(pr_url)?;
    mark_of(&ARTIFACT_PLATFORM_MARKS, platform.id).map(|_| platform.id)
}

/// What the tooltip of a pull request says, however it is drawn.
#[derive(Clone, PartialEq)]
struct OpenTip {
    label: String,
    detail: Option<String>,
    head_icon: Option<Element>,
    note: Option<String>,
    recheck: Callback<()>,
}

type State = Option<OrUnknown<PRState>>;
type Readiness = Option<OrUnknown<PRMergeReadiness>>;

fn use_pr_open_tip(
    pr_url: &str,
    pr_number: Option<Number>,
    state: &State,
    readiness: &Readiness,
) -> OpenTip {
    let outside = use_outside();
    let label = pr_number.map_or_else(
        || t!("Pull request"),
        |number| t!("PR #{prNumber}", prNumber = number.to_string()),
    );
    let (known_state, known_readiness) = (known(state), known(readiness));
    let state_label = outside.pr_state_label(known_state, known_readiness);
    let detail = outside.pr_merge_readiness_tooltip(known_state, known_readiness);
    let head_icon = pr_host_mark_id(pr_url).map(|id| {
        rsx! {
            ArtifactPlatformLogo { platform_id: id.to_owned(), size: 12.0 }
        }
    });
    let host = outside.missing_pr_sign_in(pr_url);
    let url = pr_url.to_owned();
    use_effect({
        let outside = Rc::clone(&outside);
        use_reactive!(|url| outside.request_pr_sign_in(&url))
    });
    let url = pr_url.to_owned();
    OpenTip {
        label,
        detail: detail.or_else(|| Some(state_label).filter(|label| !label.is_empty())),
        head_icon,
        note: host.map(|host| {
            t!(
                "Connect {hostName} in Backlog > Import Tasks",
                hostName = host
            )
        }),
        recheck: use_callback(move |()| outside.recheck_pr_sign_in(&url)),
    }
}

fn known<Value: kangentic_shared_types::StringEnum>(
    value: &Option<OrUnknown<Value>>,
) -> Option<Value> {
    value.as_ref().and_then(OrUnknown::known)
}

fn text_of<Value: kangentic_shared_types::StringEnum>(
    value: &Option<OrUnknown<Value>>,
    fallback: &str,
) -> String {
    value
        .as_ref()
        .map_or(fallback, OrUnknown::as_str)
        .to_owned()
}

/// A pull request as a pill that opens it.
#[component]
pub fn PrLink(
    #[props(into)] pr_url: String,
    pr_number: Option<Number>,
    pr_state: State,
    #[props(default)] pr_merge_readiness: Readiness,
    /// The task whose Browser pane a link may open in.
    task_id: Option<String>,
    #[props(default)] variant: PrLinkVariant,
    #[props(default)] card_row: PrCardRow,
    #[props(into)] test_id: String,
    #[props(default)] class: String,
) -> Element {
    match variant {
        PrLinkVariant::Card => rsx! {
            CardPrLink { pr_url, pr_number, pr_state, pr_merge_readiness, task_id, card_row, test_id }
        },
        PrLinkVariant::Default => rsx! {
            DefaultPrLink { pr_url, pr_number, pr_state, pr_merge_readiness, task_id, test_id, class }
        },
    }
}

/// Starts the ring's animation where every other ring is.
fn join_the_others(event: &MountedEvent) {
    if let Some(ring) = page::mounted(event) {
        page::start_animations_together(&ring);
    }
}

#[component]
fn DefaultPrLink(
    pr_url: String,
    pr_number: Option<Number>,
    pr_state: State,
    pr_merge_readiness: Readiness,
    task_id: Option<String>,
    test_id: String,
    class: String,
) -> Element {
    let outside = use_outside();
    let open_tip = use_pr_open_tip(&pr_url, pr_number, &pr_state, &pr_merge_readiness);
    let LinkOpener { rows, open } = outside.use_link_opener(task_id.as_deref());
    let look = outside.pr_pill(known(&pr_state), known(&pr_merge_readiness));
    let label = pr_number.map_or_else(
        || t!("PR"),
        |number| t!("PR #{prNumber}", prNumber = number.to_string()),
    );
    let tone = look.tone_class;
    let class = format!("relative transition-colors {tone} hover:brightness-125 {class}");
    let recheck = open_tip.recheck;
    rsx! {
        Tooltip {
            label: open_tip.label,
            detail: open_tip.detail,
            head_icon: open_tip.head_icon,
            note: open_tip.note,
            rows,
            draw: move |tip: Vec<Attribute>| {
                let url = pr_url.clone();
                rsx! {
                    Pill {
                        shape: PillShape::Square,
                        size: PillSize::Xs,
                        onarrive: recheck,
                        onclick: move |event: MouseEvent| {
                            page::stop(&event);
                            open.call((url.clone(), page::click_modifiers(&event)));
                        },
                        class: class.clone(),
                        "data-testid": test_id.clone(),
                        "data-pr-state": text_of(&pr_state, "unknown"),
                        "data-pr-readiness": text_of(&pr_merge_readiness, ""),
                        attributes: tip,
                        Icon { icon: look.glyph.clone(), size: 13.0, class: "flex-shrink-0" }
                        {label.clone()}
                        Icon { icon: EXTERNAL_LINK, size: 11.0, class: "flex-shrink-0 opacity-60" }
                        if look.pulse {
                            span {
                                onmounted: move |event| join_the_others(&event),
                                "aria-hidden": "true",
                                "data-testid": "{test_id}-pulse",
                                class: "kng-pr-pulse pointer-events-none absolute inset-0 rounded-[inherit] ring-1 ring-inset ring-current",
                            }
                        }
                    }
                }
            },
        }
    }
}

/// What stands in a card's pill, in one of its forms.
#[component]
fn CardContent(
    glyph: IconData,
    state_icon: Option<IconData>,
    word: String,
    label: String,
    form: PrPillForm,
) -> Element {
    let state_icon = state_icon.filter(|_| form != PrPillForm::Bare);
    rsx! {
        Icon { icon: glyph, size: 13.0, class: "flex-shrink-0" }
        span { {label} }
        if form == PrPillForm::Word {
            span { "aria-hidden": "true", class: "mx-px block h-3 w-px flex-shrink-0 bg-current opacity-35" }
        }
        if let Some(icon) = state_icon {
            Icon { icon, size: 12.0, class: "flex-shrink-0" }
        }
        if form == PrPillForm::Word {
            span { class: "text-[11px] opacity-65", {word} }
        }
    }
}

fn width_of(element: &ElementRef) -> Option<f64> {
    let element = element.get()?.dyn_into::<HtmlElement>().ok()?;
    Some(f64::from(element.offset_width()))
}

#[component]
fn CardPrLink(
    pr_url: String,
    pr_number: Option<Number>,
    pr_state: State,
    pr_merge_readiness: Readiness,
    task_id: Option<String>,
    card_row: PrCardRow,
    test_id: String,
) -> Element {
    let outside = use_outside();
    let open_tip = use_pr_open_tip(&pr_url, pr_number, &pr_state, &pr_merge_readiness);
    let LinkOpener { rows, open } = outside.use_link_opener(task_id.as_deref());
    let look = outside.pr_card(known(&pr_state), known(&pr_merge_readiness));
    let slot = use_element_ref();
    let word_copy = use_element_ref();
    let icon_copy = use_element_ref();
    let has_state_icon = look.state_icon.is_some();
    let mut form = use_signal(|| {
        if has_state_icon {
            PrPillForm::Icon
        } else {
            PrPillForm::Bare
        }
    });
    let watch = use_hook(|| Rc::new(RefCell::new(None::<SizeWatch>)));
    let (state_icon, word) = (look.state_icon.clone(), look.word.clone());
    use_effect({
        let (slot, word_copy, icon_copy) = (slot.clone(), word_copy.clone(), icon_copy.clone());
        let outside = Rc::clone(&outside);
        use_reactive!(|state_icon, word, pr_number| {
            let _ = pr_number;
            let (slot, word_copy, icon_copy) = (slot.clone(), word_copy.clone(), icon_copy.clone());
            let outside = Rc::clone(&outside);
            let element = slot.get();
            let measure = move || {
                let available_width = width_of(&slot)?;
                let next = outside.choose_pr_pill_form(PrPillFit {
                    available_width,
                    word_form_width: width_of(&word_copy).unwrap_or(f64::INFINITY),
                    icon_form_width: width_of(&icon_copy).unwrap_or(f64::INFINITY),
                    has_state_icon: state_icon.is_some(),
                    has_word: !word.is_empty(),
                });
                (*form.peek() != next).then_some(next)
            };
            // Shown once every card has measured, as React does. Showing it here would draw this card before the
            // next one measures, and the browser would lay out the whole board again for each card.
            if let Some(next) = measure() {
                spawn(async move { form.set(next) });
            }
            let mut choose = move || {
                if let Some(next) = measure() {
                    form.set(next);
                }
            };
            let size = SizeWatch::new(choose.clone());
            if let Some((size, element)) = size.as_ref().zip(element) {
                size.watch(&element);
            }
            *watch.borrow_mut() = size;
            // A font that comes later has other widths.
            spawn(async move {
                let ready = page::document().map(|document| document.fonts().ready());
                if let Some(Ok(ready)) = ready
                    && JsFuture::from(ready).await.is_ok()
                {
                    choose();
                }
            });
        })
    });
    let label = pr_number.map_or_else(|| t!("PR"), |number| format!("#{number}"));
    let content = move |form: PrPillForm| {
        rsx! {
            CardContent {
                glyph: look.glyph.clone(),
                state_icon: look.state_icon.clone(),
                word: look.word.clone(),
                label: label.clone(),
                form,
            }
        }
    };
    let tone = look.tone_class;
    let class =
        format!("w-full min-w-0 whitespace-nowrap transition-colors {tone} hover:brightness-125");
    let recheck = open_tip.recheck;
    let name = open_tip.label.clone();
    let (word_form, icon_form) = (content(PrPillForm::Word), content(PrPillForm::Icon));
    let slot_class = match card_row {
        PrCardRow::Full => CARD_FULL_ROW_SLOT_CLASS,
        PrCardRow::Share => CARD_SLOT_CLASS,
    };
    rsx! {
        span { onmounted: move |event| slot.keep(&event), class: slot_class,
            Tooltip {
                label: open_tip.label,
                detail: open_tip.detail,
                head_icon: open_tip.head_icon,
                note: open_tip.note,
                rows,
                trigger_name: name.clone(),
                draw: move |tip: Vec<Attribute>| {
                    let url = pr_url.clone();
                    rsx! {
                        Pill {
                            shape: PillShape::Square,
                            size: PillSize::Card,
                            "aria-label": name.clone(),
                            onarrive: recheck,
                            onclick: move |event: MouseEvent| {
                                page::stop(&event);
                                open.call((url.clone(), page::click_modifiers(&event)));
                            },
                            class: class.clone(),
                            "data-testid": test_id.clone(),
                            "data-pr-state": text_of(&pr_state, "unknown"),
                            "data-pr-readiness": text_of(&pr_merge_readiness, ""),
                            "data-pr-form": form().as_str(),
                            attributes: tip,
                            {content(form())}
                        }
                    }
                },
            }
            // The two longer forms, drawn where nobody sees them, to know how wide they are.
            span {
                "aria-hidden": "true",
                class: "pointer-events-none invisible absolute left-0 top-0 h-0 w-0 overflow-hidden",
                span {
                    onmounted: move |event| word_copy.keep(&event),
                    "data-pr-measure": "true",
                    class: "absolute left-0 top-0 w-max inline-flex items-center whitespace-nowrap gap-1 min-h-[22px] px-1.5 py-[3px] text-xs",
                    {word_form}
                }
                span {
                    onmounted: move |event| icon_copy.keep(&event),
                    "data-pr-measure": "true",
                    class: "absolute left-0 top-0 w-max inline-flex items-center whitespace-nowrap gap-1 min-h-[22px] px-1.5 py-[3px] text-xs",
                    {icon_form}
                }
            }
        }
    }
}

/// The button that opens a pull request, beside its number in a row of facts.
#[component]
pub fn PrOpenButton(
    #[props(into)] pr_url: String,
    pr_number: Option<Number>,
    pr_state: State,
    #[props(default)] pr_merge_readiness: Readiness,
    task_id: Option<String>,
    #[props(into)] test_id: String,
    #[props(default)] class: String,
) -> Element {
    let outside = use_outside();
    let open_tip = use_pr_open_tip(&pr_url, pr_number, &pr_state, &pr_merge_readiness);
    let LinkOpener { rows, open } = outside.use_link_opener(task_id.as_deref());
    let recheck = open_tip.recheck;
    let class = format!(
        "flex items-center text-fg-muted hover:bg-surface-hover hover:text-fg transition-colors {class}"
    );
    rsx! {
        Tooltip {
            label: open_tip.label,
            detail: open_tip.detail,
            head_icon: open_tip.head_icon,
            note: open_tip.note,
            rows,
            draw: move |tip: Vec<Attribute>| {
                let url = pr_url.clone();
                rsx! {
                    button {
                        r#type: "button",
                        "aria-label": t!("Open pull request"),
                        onpointerenter: move |_| recheck.call(()),
                        onfocusin: move |_| recheck.call(()),
                        onclick: move |event| open.call((url.clone(), page::click_modifiers(&event))),
                        class: class.clone(),
                        "data-testid": test_id.clone(),
                        "data-pr-state": text_of(&pr_state, "unknown"),
                        "data-pr-readiness": text_of(&pr_merge_readiness, ""),
                        ..tip,
                        Icon { icon: EXTERNAL_LINK, size: 14.0, class: "flex-shrink-0" }
                    }
                }
            },
        }
    }
}
