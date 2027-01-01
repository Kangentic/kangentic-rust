//! What the components of `ui-common` ask, for a scene in a browser: the answers of the recorded scenes, and where
//! a browser matters the small versions of `ui-common`'s own example page.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigAutomation, PRMergeReadiness, PRState};
use kangentic_ui_common::outside::{
    KeybindingOptions, LinkOpener, Outside, PrPillLook, SuggestionMenuOptions, SuggestionMenuState,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_utils_board::open::{FailureFields, TimedToastInput};
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;

use crate::common::Example;
use crate::stage::SceneOutside;

pub struct PageOutside {
    pub scene: SceneOutside,
    pub page: Example,
}

impl Outside for PageOutside {
    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        self.scene.icon_catalog()
    }

    fn add_toast(&self, toast: TimedToastInput) {
        self.scene.add_toast(toast);
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.scene.agent_list()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.scene.automation_config()
    }

    fn current_project_id(&self) -> Option<String> {
        self.scene.current_project_id()
    }

    fn failure_toast_fields(&self, error: &CaughtError, reason_fallback: &str) -> FailureFields {
        self.scene.failure_toast_fields(error, reason_fallback)
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        self.scene.report_renderer_failure(area, operation, error);
    }

    fn as_sentence(&self, reason: &str) -> String {
        self.scene.as_sentence(reason)
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> LinkOpener {
        self.scene.use_link_opener(task_id)
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        self.page.use_keybinding(action_id, options, handle);
    }

    fn use_spinner_wait(&self) -> bool {
        self.page.use_spinner_wait()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        self.page.place_popover(trigger, popover, options)
    }

    fn use_suggestion_menu(&self, options: SuggestionMenuOptions) -> SuggestionMenuState {
        self.page.use_suggestion_menu(options)
    }

    fn pr_state_label(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> String {
        self.page.pr_state_label(state, readiness)
    }

    fn pr_pill(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrPillLook {
        self.page.pr_pill(state, readiness)
    }
}
