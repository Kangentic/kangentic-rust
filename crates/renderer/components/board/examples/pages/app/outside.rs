//! What the shared components ask of the app, answered from the stores of the page.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigBacklogPriority, LinkClickTarget, PRMergeReadiness, PRState,
};
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::outside::{
    LinkOpener, Outside, PrCardLook, PrPillFit, PrPillForm, PrPillLook,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_hooks::git::pr_pill_fit::{self, PrPillFitInput};
use kangentic_ui_hooks::git::pr_state;
use kangentic_ui_kit::link::use_core;
use kangentic_ui_utils_board::input::keybindings::{ClickModifiers, format_combo_segments};
use kangentic_ui_utils_text::links::link_open::plan_link_actions;
use kangentic_ui_utils_text::look::icon_registry::{ICON_CATALOG_TEXT, IconCatalogSource};

use super::popover;

struct Catalog;

impl IconCatalogSource for Catalog {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        std::future::ready(Ok(ICON_CATALOG_TEXT.to_owned())).boxed_local()
    }
}

pub struct AppOutside {
    pub page: BoardPage,
}

impl Outside for AppOutside {
    fn priorities(&self) -> Vec<AppConfigBacklogPriority> {
        self.page.configs.get().config.backlog.priorities.clone()
    }

    fn label_colors(&self) -> IndexMap<String, String> {
        self.page.configs.get().config.backlog.label_colors.clone()
    }

    fn all_existing_labels(&self) -> Vec<String> {
        let board = self.page.board.get();
        let mut labels: Vec<String> = board
            .tasks
            .iter()
            .flat_map(|task| task.labels.clone())
            .collect();
        labels.sort();
        labels.dedup();
        labels
    }

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        Rc::new(Catalog)
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        popover::place_popover(trigger, popover, options)
    }

    fn use_link_opener(&self, _: Option<&str>) -> LinkOpener {
        let core = use_core();
        let actions = plan_link_actions(LinkClickTarget::Default, false, false).actions();
        let rows = actions.into_iter().map(|action| TooltipRow {
            id: Some("default-browser".to_owned()),
            label: action.target.label().show(),
            keys: format_combo_segments(action.combo, false),
            ..TooltipRow::default()
        });
        LinkOpener {
            rows: rows.collect(),
            open: use_callback(move |(url, _): (String, ClickModifiers)| open_external(&core, url)),
        }
    }

    fn pr_state_label(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> String {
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

    fn pr_pill(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrPillLook {
        let look = pr_state::pr_pill_presentation(state, readiness);
        PrPillLook {
            glyph: look.glyph,
            tone_class: look.tone_class,
            pulse: look.pulse,
        }
    }

    fn pr_card(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrCardLook {
        let look = pr_state::pr_card_presentation(state, readiness);
        PrCardLook {
            glyph: look.glyph,
            tone_class: look.tone_class,
            state_icon: look.state_icon,
            word: look.word.map(|word| word.show()).unwrap_or_default(),
        }
    }

    fn choose_pr_pill_form(&self, fit: PrPillFit) -> PrPillForm {
        let form = pr_pill_fit::choose_pr_pill_form(PrPillFitInput {
            available_width: fit.available_width,
            word_form_width: fit.word_form_width,
            icon_form_width: fit.icon_form_width,
            has_state_icon: fit.has_state_icon,
            has_word: fit.has_word,
        });
        match form {
            pr_pill_fit::PrPillForm::Word => PrPillForm::Word,
            pr_pill_fit::PrPillForm::Icon => PrPillForm::Icon,
            pr_pill_fit::PrPillForm::Bare => PrPillForm::Bare,
        }
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        self.page.configs.get().agent_list.to_vec()
    }

    fn current_project_id(&self) -> Option<String> {
        self.page.project_id()
    }
}
