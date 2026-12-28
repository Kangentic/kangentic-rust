//! Draws a part of the layout in the fake app.

use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigAutomation};
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_hooks::input::{Handler, InputKind, InputPage, InputTarget};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_board::page::Clock;
use serde_json::json;

use crate::pieces::pieces;
use crate::shared::dialogs::{Queue, StillPage};
use crate::shared::{Build, FakeLayout, Page};

struct Around(FakeLayout);

impl Outside for Around {
    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.0.app.configs.get().agent_list.to_vec()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.0.app.configs.get().global_config.automation.clone()
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        _: &CaughtError,
    ) {
        let asked = &self.0.dialogs.window.asked;
        asked
            .borrow_mut()
            .push(("report", json!([area, operation])));
    }
}

/// Nobody presses a key.
struct NoKeys;

impl InputPage for NoKeys {
    fn listen(&self, _: InputTarget, _: InputKind, _: bool, _: Handler) -> Subscription {
        Subscription::new(|| {})
    }
}

struct NoFrames;

impl kangentic_ui_utils_text::page::Frames for NoFrames {
    fn request_frame(&self, _: Box<dyn FnOnce(f64)>) {}
}

/// When a recording was made: 2026-10-04T12:00:00.000Z.
const NOW: i64 = 1_791_115_200_000;

struct HeldClock;

impl Clock for HeldClock {
    fn now(&self) -> i64 {
        NOW
    }
}

type Draw = Rc<dyn Fn() -> Element>;

#[derive(Clone, Props)]
pub struct ShowsProps {
    pub app: FakeLayout,
    pub draw: Draw,
}

impl PartialEq for ShowsProps {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[expect(non_snake_case, reason = "a component")]
pub fn Shows(props: ShowsProps) -> Element {
    use_outside_provider(|| Rc::new(Around(props.app.clone())));
    use_core_provider(|| Core::new(FakeCore::default()));
    props.app.provide();
    (props.draw)()
}

pub fn app(build: Build) -> FakeLayout {
    let page = Page {
        timers: Rc::new(StillPage),
        frames: Rc::new(NoFrames),
        clock: Rc::new(HeldClock),
        input: Rc::new(NoKeys),
    };
    let app = FakeLayout::new(Queue::default().app(), &page, build);
    app.elsewhere.now.set(1_791_115_200_000.0);
    app
}

/// What `draw` shows first in `app`.
pub fn first_drawing(app: FakeLayout, draw: impl Fn() -> Element + 'static) -> Vec<String> {
    let draw = Rc::new(draw);
    let mut page = VirtualDom::new_with_props(Shows, ShowsProps { app, draw });
    page.rebuild_in_place();
    // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
    page.mark_all_dirty();
    page.render_immediate(&mut NoOpMutations);
    // Dioxus takes an empty attribute away, so the port writes `true`. Both mean that it is on.
    let drawn = pieces(&dioxus_ssr::render(&page));
    // The original asks a library for the picture of a code, so its first drawing has none. The port has it at once.
    let drawn = drawn
        .into_iter()
        .filter(|piece| !piece.starts_with("<img | alt=QR code: "));
    drawn
        .map(|piece| piece.replace("| inert=true", "| inert="))
        .collect()
}
