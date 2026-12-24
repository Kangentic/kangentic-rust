//! What the shared components need from outside: that of the board's example, with real shortcuts.

use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_shared_types::{AgentDetectionInfo, AppConfigBacklogPriority, PRMergeReadiness, PRState};
use kangentic_ui_common::outside::{
    KeybindingOptions, LinkOpener, Outside, PrCardLook, PrPillFit, PrPillForm, PrPillLook,
};
use kangentic_ui_common::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_helpers_board::overlay_gate::OverlayGate;
use kangentic_ui_helpers_text::icon_registry::IconCatalogSource;
use kangentic_ui_hooks::input::{InputEvent, InputTarget};
use kangentic_ui_hooks::use_keybinding;
use kangentic_ui_stores_board::screen::Screens;

pub struct WalkOutside {
    pub under: Rc<dyn Outside>,
    pub overlays: OverlayGate,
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

    fn pr_state_label(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> String {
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
