//! The numbers of the Designer's sign that are written down by hand in two stylesheets and in the code. When one of
//! them drifts, the edge and the dots breathe apart, or the dots in the accent color stand beside the gray ones. The
//! cases are those of `artifact-designer-sign.test.ts`, a unit test of the desktop app after 0.74.0.

use std::fs;
use std::path::Path;

use kangentic_shared_content::artifacts::designer_sign::{
    DESIGNER_BREATH_MS, DESIGNER_FADE_OUT_MS,
};
use kangentic_ui_artifacts::artifacts::view::overview::canvas_dots::CANVAS_DOTS;

const APP: &str = "../../kit/styles/app.css";
const CANVAS_PAGE: &str = "../../artifact-page/page/viewer.css";

/// The path of a `@source` holds the two letters that begin a comment.
fn without_comments(css: &str) -> String {
    let css = css.replace("**/*", "**");
    let mut parts = css.split("/*");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |text, part| {
        text + part.split_once("*/").expect("a comment ends").1
    })
}

/// A stylesheet as its rules: what stands before a `{`, and what stands in it.
fn rules(css: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = css;
    while let Some((before, after)) = rest.split_once('{') {
        let mut depth = 1;
        let end = after
            .find(|letter| {
                depth += match letter {
                    '{' => 1,
                    '}' => -1,
                    _ => 0,
                };
                depth == 0
            })
            .expect("a rule ends");
        // An `@import` before it is a statement of its own.
        let name = before.rsplit(';').next().unwrap_or_default();
        found.push((name.trim().to_owned(), after[..end].to_owned()));
        rest = &after[end + 1..];
    }
    found
}

fn stylesheet(path: &str) -> Vec<(String, String)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    rules(&without_comments(
        &fs::read_to_string(path).expect("the stylesheet"),
    ))
}

/// The one value that `selector` gives `property`. None, or more than one, fails, so that a renamed rule is noticed.
fn declared(rules: &[(String, String)], selector: &str, property: &str) -> String {
    let of_selector = rules
        .iter()
        .filter(|(name, _)| name.split(',').any(|one| one.trim() == selector));
    let values: Vec<&str> = of_selector
        .flat_map(|(_, body)| body.split(';'))
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.trim() == property)
        .map(|(_, value)| value.trim())
        .collect();
    assert_eq!(values.len(), 1, "{selector} {{ {property} }}: {values:?}");
    values[0].to_owned()
}

/// What the breath dips to, halfway through.
fn breath_low(styles: &[(String, String)]) -> String {
    let steps = styles
        .iter()
        .find(|(name, _)| name == "@keyframes designer-breathe");
    declared(&rules(&steps.expect("the breath").1), "50%", "opacity")
}

#[test]
fn the_sign_breathes_and_fades_alike_on_both_pages() {
    let (app, canvas) = (stylesheet(APP), stylesheet(CANVAS_PAGE));
    let breathes = format!("designer-breathe {DESIGNER_BREATH_MS}ms ease-in-out infinite");
    let in_app = ".kng-designer-sign[data-breathes='true']::before";
    assert_eq!(declared(&app, in_app, "animation"), breathes);
    let in_canvas = ".designer-dots[data-breathes]::before";
    assert_eq!(declared(&canvas, in_canvas, "animation"), breathes);

    // That of the rule itself is the fade out. `[data-working]` makes it shorter for the fade in.
    let fades = format!("opacity {DESIGNER_FADE_OUT_MS}ms ease-out");
    assert_eq!(declared(&app, ".kng-designer-sign", "transition"), fades);
    assert_eq!(declared(&canvas, ".designer-dots", "transition"), fades);

    assert_eq!(breath_low(&app), "0.65");
    assert_eq!(breath_low(&canvas), "0.65");
}

#[test]
fn the_dots_in_the_accent_color_lie_over_the_gray_ones() {
    let (app, canvas) = (stylesheet(APP), stylesheet(CANVAS_PAGE));
    let grid = "22px 22px";
    let size = CANVAS_DOTS
        .split(';')
        .find_map(|line| line.strip_prefix("background-size:"));
    assert_eq!(size, Some(grid));
    for (styles, selector) in [
        (&app, ".kng-designer-dots::before"),
        (&canvas, ".canvas"),
        (&canvas, ".designer-dots::before"),
    ] {
        assert_eq!(
            declared(styles, selector, "background-size"),
            grid,
            "{selector}"
        );
    }
}

/// The window never says that its person wants less motion, so Animations has to take away each one that the web demo
/// takes away for a browser that does. An animation is taken away by the general rule of `original.css`.
#[test]
fn without_animations_the_sign_comes_and_goes_at_once() {
    let app = stylesheet(APP);
    let off = ".no-motion .kng-designer-sign";
    assert_eq!(declared(&app, off, "transition"), "none");
    let at = |name: &str| app.iter().position(|(rule, _)| rule == name);
    // Each of the two names a class and one thing more, so the later one counts.
    assert!(at(off) > at(".kng-designer-sign[data-working='true']"));
}
