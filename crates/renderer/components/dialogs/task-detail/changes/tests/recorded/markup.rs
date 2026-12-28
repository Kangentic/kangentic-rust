//! What the parts without a viewer draw first, beside `fixtures/record/markup.tsx`.

#![expect(
    clippy::expect_used,
    reason = "a case that does not read as expected fails its test"
)]

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{AppConfigDiffViewMode, OrUnknown};
use kangentic_ui_changes::app::{ChangesApp, ChangesParts, Elsewhere, use_changes_app_provider};
use kangentic_ui_changes::diff_content::{BrowserImages, ImageCompareMode};
use kangentic_ui_changes::diff_view_options_menu::DiffViewOptionsMenu;
use kangentic_ui_changes::image_diff_view::ImageDiffView;
use kangentic_ui_changes::line_comment_field::LineCommentField;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::open::{DiffImageContent, DiffImageSide};

use crate::shared::{FakeApp, Queue};

#[path = "../../../../../common/tests/pieces/mod.rs"]
mod pieces;

/// Nothing fails in a first drawing.
struct Nowhere;

impl Elsewhere for Nowhere {}

fn app() -> ChangesApp {
    app_over(Rc::default())
}

/// An app whose work waits in `work`.
pub fn app_over(work: Rc<Queue>) -> ChangesApp {
    let fake = FakeApp::new(work);
    ChangesApp::new(ChangesParts {
        core: Core::new(fake.core.clone()),
        window: fake.window.clone(),
        configs: fake.configs.clone(),
        images: Rc::new(BrowserImages),
        scrolls: Default::default(),
        elsewhere: Rc::new(Nowhere),
    })
}

#[derive(Clone, Props)]
struct DrawnProps {
    draw: Rc<dyn Fn() -> Element>,
}

impl PartialEq for DrawnProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Drawn(props: DrawnProps) -> Element {
    use_changes_app_provider(app);
    (props.draw)()
}

/// One part of a tag, as React writes it: names in small letters, and no blanks between the properties of a style. A
/// property without a value is one Dioxus takes away in a page.
fn as_react(part: &str) -> String {
    match part.split_once('=') {
        Some(("style", style)) => {
            let properties = style
                .split(';')
                .map(|property| property.trim().replace(": ", ":"));
            let set: Vec<String> = properties
                .filter(|property| !property.ends_with(':'))
                .collect();
            format!("style={}", set.join(";"))
        }
        Some((name, value)) => format!("{}={value}", name.to_lowercase()),
        None => part.to_owned(),
    }
}

/// What a component draws first, taken apart as the recording is.
fn drawn(draw: impl Fn() -> Element + 'static) -> Vec<String> {
    let mut page = VirtualDom::new_with_props(
        Drawn,
        DrawnProps {
            draw: Rc::new(draw),
        },
    );
    page.rebuild_in_place();
    let pieces = pieces::pieces(&dioxus_ssr::render(&page)).into_iter();
    pieces
        .map(|piece| {
            if !piece.starts_with('<') {
                return piece;
            }
            let is_area = piece.starts_with("<textarea");
            // React writes the text of an area into it, and an empty one not at all.
            let parts = piece
                .split(" | ")
                .filter(|part| !(is_area && *part == "value="));
            parts.map(as_react).collect::<Vec<_>>().join(" | ")
        })
        .collect()
}

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn draws_two_pictures_as_the_original_does() {
    for case in cases("image-diff-view") {
        let side = |index: usize| {
            case.argument::<Option<DiffImageSide>>(index)
                .map(Shared::new)
        };
        let image = DiffImageContent {
            original: side(0),
            modified: side(1),
            fingerprints: Default::default(),
        };
        let layout: OrUnknown<AppConfigDiffViewMode> = case.argument(2);
        let mode: ImageCompareMode = case.argument(3);
        let scalable: bool = case.argument(4);
        case.assert_returns(&drawn(move || {
            rsx! {
                ImageDiffView {
                    image: image.clone(),
                    layout: layout.clone(),
                    mode,
                    onmodechange: |_| {},
                    scalable,
                }
            }
        }));
    }
}

#[test]
fn draws_the_field_for_a_comment_as_the_original_does() {
    for case in cases("line-comment-field") {
        let (top, left): (u32, u32) = (case.argument(0), case.argument(1));
        case.assert_returns(&drawn(move || {
            rsx! {
                LineCommentField {
                    style: "top: {top}px; left: {left}px;",
                    onsend: |_: String| async { true }.boxed_local(),
                    onclose: |()| {},
                    focus_token: 0,
                }
            }
        }));
    }
}

#[test]
fn draws_the_closed_options_menu_as_the_original_does() {
    for case in cases("diff-view-options-menu") {
        case.assert_returns(&drawn(|| {
            rsx! {
                DiffViewOptionsMenu {}
            }
        }));
    }
}
