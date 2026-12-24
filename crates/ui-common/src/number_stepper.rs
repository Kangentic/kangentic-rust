use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{MINUS, PLUS};

const STEP_BUTTON_CLASS: &str = "flex h-[30px] w-[30px] cursor-pointer select-none items-center justify-center text-fg-muted transition-colors hover:text-fg-secondary disabled:cursor-default disabled:text-fg-disabled";

/// The digits of a field as a number, or `None` for an empty one. More digits than fit are the largest, up to
/// where JavaScript reads them as infinite, which is none.
fn number_of(digits: &str) -> Option<i64> {
    digits.parse::<f64>().ok().filter(|number| number.is_finite())?;
    Some(digits.parse().unwrap_or(i64::MAX))
}

/// A whole number with a button on each side. What is typed counts from Enter or when the field is left.
#[component]
pub fn NumberStepper(
    value: i64,
    onchange: EventHandler<i64>,
    #[props(default = 1)] min: i64,
    #[props(default = 999)] max: i64,
    #[props(default)] disabled: bool,
    #[props(into)] aria_label: String,
    test_id: Option<String>,
) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let clamped = move |next: i64| next.max(min).min(max);
    let mut commit_typed = move || {
        let digits = typed.peek().clone();
        let Some(digits) = digits else {
            return;
        };
        typed.set(None);
        if let Some(number) = number_of(&digits) {
            onchange.call(clamped(number));
        }
    };
    let mut step_by = move |delta: i64| {
        let number = typed.peek().as_deref().and_then(number_of);
        typed.set(None);
        onchange.call(clamped(number.unwrap_or(value).saturating_add(delta)));
    };
    let part = |part: &str| test_id.as_ref().map(|test_id| format!("{test_id}-{part}"));
    let dimmed = if disabled { "opacity-50" } else { "" };
    rsx! {
        span {
            "data-testid": test_id.clone(),
            class: "inline-flex h-8 flex-shrink-0 items-center rounded border border-edge-input bg-surface-control text-sm text-fg-tertiary {dimmed}",
            button {
                r#type: "button",
                "aria-label": t!("Fewer: {ariaLabel}", ariaLabel = aria_label.as_str()),
                "data-testid": part("decrement"),
                disabled: disabled || value <= min,
                onclick: move |_| onchange.call(clamped(value.saturating_sub(1))),
                class: STEP_BUTTON_CLASS,
                Icon { icon: MINUS, size: 14.0 }
            }
            input {
                r#type: "text",
                inputmode: "numeric",
                "aria-label": aria_label.clone(),
                "data-testid": part("value"),
                disabled,
                value: typed().unwrap_or_else(|| value.to_string()),
                oninput: move |event| {
                    typed.set(Some(event.value().chars().filter(char::is_ascii_digit).collect()));
                },
                onfocusout: move |_| commit_typed(),
                onkeydown: move |event| match event.key() {
                    Key::Enter => commit_typed(),
                    Key::ArrowUp => {
                        event.prevent_default();
                        step_by(1);
                    }
                    Key::ArrowDown => {
                        event.prevent_default();
                        step_by(-1);
                    }
                    _ => {}
                },
                class: "h-[30px] w-9 border-x border-edge-input bg-transparent text-center tabular-nums text-fg-secondary focus:outline-none disabled:cursor-default",
            }
            button {
                r#type: "button",
                "aria-label": t!("More: {ariaLabel}", ariaLabel = aria_label.as_str()),
                "data-testid": part("increment"),
                disabled: disabled || value >= max,
                onclick: move |_| onchange.call(clamped(value.saturating_add(1))),
                class: STEP_BUTTON_CLASS,
                Icon { icon: PLUS, size: 14.0 }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::number_of;

    /// `Number.isFinite(parsed)` of the original turns away what reads as infinity.
    #[test]
    fn a_number_too_long_to_read_is_none() {
        assert_eq!(number_of(""), None);
        assert_eq!(number_of("0042"), Some(42));
        assert_eq!(number_of(&"9".repeat(300)), Some(i64::MAX));
        assert_eq!(number_of(&"9".repeat(309)), None);
    }
}
