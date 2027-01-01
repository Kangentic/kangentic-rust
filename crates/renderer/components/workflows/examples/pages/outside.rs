//! What the shared components need from outside: that of the board's example, with real shortcuts.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigAutomation, AppConfigBacklogPriority, PRMergeReadiness, PRState,
};
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_common::outside::{
    DescriptionMentions, DescriptionMentionsOptions, KeybindingOptions, LinkOpener, Outside,
    PrCardLook, PrPillFit, PrPillForm, PrPillLook, SplicedText, SuggestionMenuOptions,
    SuggestionMenuState, TemplateSegment, TemplateVariableTrigger,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_hooks::input::use_keybinding;
use kangentic_ui_hooks::input::{InputEvent, InputTarget};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant as ShownVariant};
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;

use super::shared_outside::Example;

pub struct WalkOutside {
    pub under: Rc<dyn Outside>,
    pub overlays: OverlayGate,
    pub page: BoardPage,
    /// Has the fields of the form of a new task.
    pub fields: Example,
}

impl Outside for WalkOutside {
    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        let screens = use_hook(Screens::here);
        let hear = move |event: &dyn InputEvent| {
            if let Some(event) = event.page_event() {
                let _screens = screens.enter();
                handle.call(event.clone());
            }
        };
        let target = if options.on_document {
            InputTarget::Document
        } else {
            InputTarget::Window
        };
        use_keybinding::use_keybinding(
            action_id,
            hear,
            use_keybinding::KeybindingOptions {
                enabled: options.enabled,
                capture: options.capture,
                target,
                ..Default::default()
            },
        );
    }

    fn overlay_gate(&self) -> OverlayGate {
        self.overlays.clone()
    }

    fn use_spinner_wait(&self) -> bool {
        self.fields.use_spinner_wait()
    }

    fn use_suggestion_menu(&self, options: SuggestionMenuOptions) -> SuggestionMenuState {
        self.fields.use_suggestion_menu(options)
    }

    fn use_description_mentions(&self, options: DescriptionMentionsOptions) -> DescriptionMentions {
        self.fields.use_description_mentions(options)
    }

    fn input_class(&self) -> &'static str {
        self.fields.input_class()
    }

    fn template_variable_trigger(
        &self,
        value: &str,
        start: usize,
        end: usize,
    ) -> Option<TemplateVariableTrigger> {
        self.fields.template_variable_trigger(value, start, end)
    }

    fn splice_at_range(
        &self,
        value: &str,
        start: usize,
        end: usize,
        inserted: &str,
    ) -> SplicedText {
        self.fields.splice_at_range(value, start, end, inserted)
    }

    fn split_template_segments(&self, value: &str) -> Vec<TemplateSegment> {
        self.fields.split_template_segments(value)
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        self.fields.info_tip(label, text)
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.page.configs.get().global_config.automation.clone()
    }

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        self.page.window.report_failure(area, operation, error);
    }

    fn add_toast(&self, toast: TimedToastInput) {
        let message = toast.message.unwrap_or_default();
        // Two crates have these kinds, each its own.
        let variant = match toast.variant {
            ShownVariant::Info => ToastVariant::Info,
            ShownVariant::Warning => ToastVariant::Warning,
            ShownVariant::Error => ToastVariant::Error,
        };
        self.page
            .toasts
            .add_toast(NewToast::timed(variant, toast.title, message));
    }

    fn priorities(&self) -> Vec<AppConfigBacklogPriority> {
        self.under.priorities()
    }

    fn label_colors(&self) -> IndexMap<String, String> {
        self.under.label_colors()
    }

    fn all_existing_labels(&self) -> Vec<String> {
        self.under.all_existing_labels()
    }

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        self.under.icon_catalog()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        self.under.place_popover(trigger, popover, options)
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> LinkOpener {
        self.under.use_link_opener(task_id)
    }

    fn pr_state_label(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> String {
        self.under.pr_state_label(state, readiness)
    }

    fn pr_merge_readiness_tooltip(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> Option<String> {
        self.under.pr_merge_readiness_tooltip(state, readiness)
    }

    fn pr_pill(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrPillLook {
        self.under.pr_pill(state, readiness)
    }

    fn pr_card(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrCardLook {
        self.under.pr_card(state, readiness)
    }

    fn choose_pr_pill_form(&self, fit: PrPillFit) -> PrPillForm {
        self.under.choose_pr_pill_form(fit)
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.under.agent_list()
    }

    fn current_project_id(&self) -> Option<String> {
        self.under.current_project_id()
    }
}
