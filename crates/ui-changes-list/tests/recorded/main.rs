//! Everything here beside recordings of the original: `fixtures/record.ts`.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{PRChecks, PRMergeReadiness, PRState, Task};
use kangentic_ui_changes_list::outside::{Outside, use_outside_provider};
use kangentic_ui_common::outside::{self as common, LinkOpener};
use kangentic_ui_common::tooltip::TooltipRow;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::pr_state;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::Subscription;

#[path = "../../../ui-common/tests/pieces/mod.rs"]
mod pieces;

#[path = "../../../ui-task-detail/tests/shared/mod.rs"]
mod shared;

/// The window of the example pages too.
#[path = "../shared/mod.rs"]
mod silence;

mod dictation;
#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../ui-helpers-board/tests/recorded/fake_page.rs"]
mod fake_page;
#[path = "../../../ui-hooks/tests/recorded/fakes.rs"]
mod fakes;
mod files;
mod graph;
mod logic;
mod sections;

/// Draws until nothing is left to do.
fn settle(dom: &mut VirtualDom) {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    while std::pin::pin!(dom.wait_for_work()).poll(&mut context).is_ready() {
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
}

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

/// What the parts of other crates answer in a case.
#[derive(Clone, Copy, Default)]
struct Around {
    pr_fixes: usize,
}

impl Outside for Around {
    fn pr_fix_count(&self, _: &Task, _: Option<&PRChecks>) -> usize {
        self.pr_fixes
    }

    fn on_diff_changed(&self, _: Box<dyn Fn()>) -> Subscription {
        Subscription::new(|| {})
    }

    /// `NOW` of `fixtures/record/graph.tsx`: 2026-01-02T03:04:05.000Z.
    fn local_time(&self) -> LocalTime {
        LocalTime::at(1_767_323_045_000.0)
    }
}

/// An app where a link opens in the default browser.
impl common::Outside for Around {
    fn pr_state_label(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> String {
        let label = pr_state::pr_state_presentation(state, readiness).label;
        label.map(|label| label.show()).unwrap_or_default()
    }

    fn pr_merge_readiness_tooltip(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> Option<String> {
        pr_state::pr_merge_readiness_tooltip(state, readiness).map(|tip| tip.show())
    }

    fn use_link_opener(&self, _: Option<&str>) -> LinkOpener {
        let row = TooltipRow {
            label: "Open in default browser".to_owned(),
            keys: vec!["Click".to_owned()],
            ..TooltipRow::default()
        };
        LinkOpener {
            rows: vec![row],
            open: use_callback(|_| {}),
        }
    }
}

#[derive(Clone, Props)]
struct DrawnProps {
    around: Around,
    draw: Rc<dyn Fn() -> Element>,
}

impl PartialEq for DrawnProps {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

#[expect(non_snake_case, reason = "a component")]
fn Drawn(props: DrawnProps) -> Element {
    let around = props.around;
    use_core_provider(|| Core::new(FakeCore::default()));
    common::use_outside_provider(move || Rc::new(around));
    use_outside_provider(move || Rc::new(around));
    (props.draw)()
}

/// What a component draws first, taken apart as the recording is.
fn drawn_in(around: Around, draw: impl Fn() -> Element + 'static) -> Vec<String> {
    let props = DrawnProps {
        around,
        draw: Rc::new(draw),
    };
    let mut page = VirtualDom::new_with_props(Drawn, props);
    page.rebuild_in_place();
    // HTML reads `viewBox` and `viewbox` alike, and React and Dioxus do not write the same one.
    let lower = |piece: String| {
        let parts = piece.split(" | ").map(|part| match part.split_once('=') {
            Some((name, value)) if piece.starts_with('<') => format!("{}={value}", name.to_lowercase()),
            _ => part.to_owned(),
        });
        parts.collect::<Vec<_>>().join(" | ")
    };
    pieces::pieces(&dioxus_ssr::render(&page))
        .into_iter()
        .map(lower)
        .collect()
}

fn drawn(draw: impl Fn() -> Element + 'static) -> Vec<String> {
    drawn_in(Around::default(), draw)
}
