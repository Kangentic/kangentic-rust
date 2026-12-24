//! The scripts the page runs, beside the text of the original's, letter for letter. No test here runs them.

use kangentic_port_fixtures::{Case, load};
use kangentic_ui_browser::annotations::annotation_layer_script::{
    AnnotationLayerHover, AnnotationLayerState, after_paint, cancel_badge_wait, clear,
    hover_annotation_layer_script, next_badge_click, render_annotation_layer_script, scroll,
};
use kangentic_ui_browser::inspect_script::{
    MARK_CAPTURE_HOLD_SCRIPT, MARK_CAPTURE_RELEASE_SCRIPT, MARK_HOVER_CLEAR_SCRIPT, hover_at_point_script,
    pick_at_point_script,
};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// A recorded number. One that is not finite reads as nothing.
fn number(case: &Case, index: usize) -> f64 {
    case.argument::<Option<f64>>(index).unwrap_or(f64::NAN)
}

/// What follows the part that installs the layer, which every call begins with.
fn after_installer(script: &str) -> String {
    let case = cases("layer-source").remove(0);
    let installed = script.find("\nwindow.__kangenticAnnotations.").unwrap_or(0);
    let (installer, call) = script.split_at(installed);
    case.assert_returns(&installer);
    call.to_owned()
}

#[test]
fn each_call_of_the_layer() {
    for case in cases("layer-calls") {
        let script = match case.argument::<String>(0).as_str() {
            "scroll" => scroll(),
            "nextBadgeClick" => next_badge_click(),
            "cancelBadgeWait" => cancel_badge_wait(),
            "clear" => clear(),
            "afterPaint" => after_paint(),
            other => panic!("no call {other}"),
        };
        case.assert_returns(&after_installer(&script));
    }
}

#[test]
fn what_the_layer_is_told_to_draw() {
    for case in cases("layer-render") {
        let state: AnnotationLayerState = case.argument(0);
        case.assert_returns(&after_installer(&render_annotation_layer_script(&state)));
    }
    for case in cases("layer-hover") {
        let hover: AnnotationLayerHover = case.argument(0);
        case.assert_returns(&hover_annotation_layer_script(&hover));
    }
}

#[test]
fn the_scripts_of_mark_mode() {
    for case in cases("mark-scripts") {
        case.assert_returns(&match case.argument::<String>(0).as_str() {
            "clear" => MARK_HOVER_CLEAR_SCRIPT,
            "hold" => MARK_CAPTURE_HOLD_SCRIPT,
            "release" => MARK_CAPTURE_RELEASE_SCRIPT,
            other => panic!("no script {other}"),
        });
    }
    for case in cases("pick-at-point") {
        case.assert_returns(&pick_at_point_script(number(&case, 0), number(&case, 1)));
    }
    for case in cases("hover-at-point") {
        case.assert_returns(&hover_at_point_script(number(&case, 0), number(&case, 1)));
    }
}
