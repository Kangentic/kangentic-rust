use std::rc::Rc;

use kangentic_shared_types::LinkClickTarget;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_text::links::link_open::plan_link_actions;
use kangentic_ui_utils_text::look::tooltip::{self, CloseTip, TipSlot};
use kangentic_ui_utils_text::terminal::fit_addon::{
    CellSize, FitBailReason, FitMeasurements, ScrollViewport, TerminalDimensions,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cases;
use crate::page::{Log, close_tip, step_name};

#[test]
fn place_tip() {
    for case in cases("place-tip") {
        let prefers_right = case.argument::<Option<String>>(3).is_some();
        let placed = tooltip::place_tip(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            prefers_right,
        );
        case.assert_returns(&placed);
    }
}

#[test]
fn tip_texts() {
    for case in cases("repeats-trigger-name") {
        let name: Option<String> = case.argument(1);
        let repeats = tooltip::repeats_trigger_name(&case.argument::<String>(0), name.as_deref());
        case.assert_returns(&repeats);
    }
    for case in cases("tip-description") {
        let (label, combo): (String, String) = (case.argument(0), case.argument(2));
        let detail: Option<String> = case.argument(3);
        case.assert_returns(&tooltip::tip_description(
            &label,
            case.argument(1),
            &combo,
            detail.as_deref(),
        ));
    }
    for case in cases("tip-label") {
        let disabled = case.argument(0);
        let (reason, tip): (Option<String>, Option<String>) = (case.argument(1), case.argument(2));
        case.assert_returns(&(
            tooltip::shows_disabled_reason(disabled, reason.as_deref()),
            tooltip::tip_label(disabled, reason.as_deref(), tip.as_deref()),
        ));
    }
}

#[test]
fn tooltip_constants() {
    let constants = json!({
        "KEY_CHIP_CLASS": tooltip::KEY_CHIP_CLASS,
        "LABEL_TIP_CLASS": tooltip::LABEL_TIP_CLASS,
        "LABEL_TIP_ROW_CLASS": tooltip::LABEL_TIP_ROW_CLASS,
        "LABEL_TIP_TEXT_CLASS": tooltip::LABEL_TIP_TEXT_CLASS,
        "STACK_TIP_CLASS": tooltip::STACK_TIP_CLASS,
        "STACK_TIP_DESTINATION_CLASS": tooltip::STACK_TIP_DESTINATION_CLASS,
        "STACK_TIP_FACTS_CLASS": tooltip::STACK_TIP_FACTS_CLASS,
        "STACK_TIP_FACTS_HEAD_CLASS": tooltip::STACK_TIP_FACTS_HEAD_CLASS,
        "STACK_TIP_HEAD_CLASS": tooltip::STACK_TIP_HEAD_CLASS,
        "STACK_TIP_HEAD_WITH_ICON_CLASS": tooltip::STACK_TIP_HEAD_WITH_ICON_CLASS,
        "STACK_TIP_ROWS_CLASS": tooltip::STACK_TIP_ROWS_CLASS,
        "STACK_TIP_ROW_KEYS_CLASS": tooltip::STACK_TIP_ROW_KEYS_CLASS,
        "STACK_TIP_RULE_CLASS": tooltip::STACK_TIP_RULE_CLASS,
        "STACK_TIP_TITLE_CLASS": tooltip::STACK_TIP_TITLE_CLASS,
        "TIP_BASE_CLASS": tooltip::TIP_BASE_CLASS,
        "TIP_KEYS_CLASS": tooltip::TIP_KEYS_CLASS,
        "TIP_OFFSET": tooltip::TIP_OFFSET,
        "TOOLTIP_DWELL_MS": tooltip::TOOLTIP_DWELL_MS,
        "TOOLTIP_WARM_MS": tooltip::TOOLTIP_WARM_MS,
        "VIEWPORT_PADDING": tooltip::VIEWPORT_PADDING,
    });
    for case in cases("tooltip-constants") {
        case.assert_returns(&constants);
    }
}

#[test]
fn tip_slot() {
    for case in cases("tip-slot") {
        let slot = Rc::new(TipSlot::default());
        let now = Rc::new(std::cell::Cell::new(5000.0));
        let log = Log::default();
        let closers: Vec<CloseTip> = (0..3)
            .map(|tip| {
                let (slot, now, log) = (Rc::clone(&slot), Rc::clone(&now), log.clone());
                close_tip(move |close| {
                    log.add(format!("close {tip}"));
                    // The third forgets nothing, so it is still the tip on screen.
                    if tip < 2 {
                        slot.release(close, true, now.get());
                    }
                })
            })
            .collect();
        let run = |step: &Value| {
            let tip = || &closers[usize::try_from(step[1].as_u64().unwrap()).unwrap()];
            match step_name(step) {
                "claim" => slot.claim(tip()),
                "release" => slot.release(tip(), step[2].as_bool().unwrap(), now.get()),
                _ => now.set(now.get() + step[1].as_f64().unwrap()),
            }
            json!({ "closed": log.take(), "warm": slot.is_warm(now.get()) })
        };
        let steps: Vec<Value> = case.argument(0);
        case.assert_returns(&steps.iter().map(run).collect::<Vec<_>>());
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Measured {
    has_element: bool,
    cell: Option<CellSize>,
    styles: std::collections::HashMap<String, String>,
    viewport: Option<ScrollViewport>,
}

impl From<Measured> for FitMeasurements {
    fn from(measured: Measured) -> Self {
        // A style is a number of pixels, or a word that is no number.
        let pixels = |name: &str| -> f64 {
            let style = &measured.styles[name];
            style
                .strip_suffix("px")
                .and_then(|number| number.parse().ok())
                .unwrap_or(f64::NAN)
        };
        Self {
            has_element: measured.has_element,
            cell: measured.cell,
            parent_width: pixels("width"),
            parent_height: pixels("height"),
            padding_vertical: (pixels("inner-padding-top"), pixels("inner-padding-bottom")),
            padding_horizontal: (pixels("inner-padding-left"), pixels("inner-padding-right")),
            viewport: measured.viewport,
        }
    }
}

fn outcome(fit: Result<TerminalDimensions, FitBailReason>) -> Value {
    match fit {
        Ok(grid) => json!({ "applied": true, "cols": grid.cols, "rows": grid.rows }),
        Err(reason) => json!({ "applied": false, "reason": reason }),
    }
}

#[test]
fn fits_a_terminal() {
    for case in cases("fit-dimensions") {
        let measured = FitMeasurements::from(case.argument::<Measured>(0));
        case.assert_returns(&(
            outcome(measured.describe_proposed_dimensions()),
            measured.measure_cell(),
        ));
    }
    for case in cases("fit-font-size") {
        let measured = FitMeasurements::from(case.argument::<Measured>(0));
        let size = measured.propose_font_size_for_grid(
            case.argument(1),
            case.argument(2),
            case.argument(3),
        );
        case.assert_returns(&size);
    }
    for case in cases("fit-dimensions-for-cell") {
        let measured = FitMeasurements::from(case.argument::<Measured>(0));
        case.assert_returns(&measured.propose_dimensions_for_cell(case.argument(1)));
    }
}

#[test]
fn plans_link_actions() {
    let clicks = (0..16_u8).map(|bits| ClickModifiers {
        ctrl_key: bits & 1 != 0,
        meta_key: bits & 2 != 0,
        alt_key: bits & 4 != 0,
        shift_key: bits & 8 != 0,
    });
    for case in cases("plan-link-actions") {
        let plan = plan_link_actions(
            case.argument::<LinkClickTarget>(0),
            case.argument(1),
            case.argument(2),
        );
        let targets: Vec<_> = clicks
            .clone()
            .map(|click| plan.target_for(&click))
            .collect();
        case.assert_returns(&json!({ "actions": plan.actions(), "targets": targets }));
    }
}
