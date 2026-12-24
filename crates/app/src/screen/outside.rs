//! What the shared components ask of the app, answered from the stores of the page.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigAutomation, AppConfigBacklogPriority, LinkClickTarget, PRMergeReadiness,
    PRState,
};
use kangentic_ui_board::board_page::BoardPage;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::outside::{
    KeybindingOptions, LinkOpener, Outside, PrCardLook, PrPillFit, PrPillForm, PrPillLook,
    SuggestionMenuOptions, SuggestionMenuState,
};
use kangentic_ui_common::page::{self, Timeout, use_element_ref};
use kangentic_ui_common::popover_position::{PopoverOptions, PopoverPlacement, use_popover_position};
use kangentic_ui_common::tooltip::TooltipRow;
use kangentic_ui_helpers_board::keybindings::{ClickModifiers, format_combo_segments};
use kangentic_ui_helpers_board::open::{FailureFields, TimedToastInput, Toasts as _};
use kangentic_ui_helpers_text::icon_registry::{ICON_CATALOG_TEXT, IconCatalogSource};
use kangentic_ui_helpers_text::link_open::plan_link_actions;
use kangentic_ui_helpers_text::spinner_wait::SpinnerWaits;
use kangentic_ui_hooks::input::{InputEvent, InputTarget};
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::pr_pill_fit::{self, PrPillFitInput};
use kangentic_ui_hooks::pr_state;
use kangentic_ui_hooks::use_all_existing_labels::all_existing_labels;
use kangentic_ui_hooks::use_keybinding;
use kangentic_ui_hooks::use_label_usage::LabelledItems;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INFO;
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};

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

/// A spinner that waits, taken out of the shared wait when the component goes.
struct Waiting {
    _timer: Option<Timeout>,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        SpinnerWaits::page().end(page::now());
    }
}

/// `InfoTip` of the settings.
#[component]
fn InfoTip(label: String, text: String) -> Element {
    let name = t!("About {label}", label = label);
    rsx! {
        Tooltip {
            label: text,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    aria_label: "{name}",
                    class: "flex flex-shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                    ..tip,
                    Icon { icon: INFO, size: 13.0 }
                }
            },
        }
    }
}

impl Outside for AppOutside {
    fn effective_combo(&self, action_id: &str) -> String {
        use_keybinding::combo_of(&self.page.configs.get(), action_id)
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        let screens = use_hook(Screens::here);
        let pressed = move |event: &dyn InputEvent| {
            let Some(event) = event.page_event() else {
                return;
            };
            let _here = screens.enter();
            handle.call(event.clone());
        };
        let options = use_keybinding::KeybindingOptions {
            enabled: options.enabled,
            capture: options.capture,
            target: if options.on_document {
                InputTarget::Document
            } else {
                InputTarget::Window
            },
            ..use_keybinding::KeybindingOptions::default()
        };
        use_keybinding::use_keybinding(action_id, pressed, options);
    }

    fn add_toast(&self, toast: TimedToastInput) {
        self.page.add_toast(toast);
    }

    fn describe_ipc_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }

    fn failure_toast_fields(&self, error: &CaughtError, reason_fallback: &str) -> FailureFields {
        ipc_error::ipc_failure_toast_fields_or(error, Some(reason_fallback), None)
    }

    /// Error reporting is off in every build of the port, so this only logs.
    fn report_renderer_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        tracing::warn!(area, operation, "a request failed: {}", error.message);
    }

    fn use_spinner_wait(&self) -> bool {
        let mut has_waited = use_signal(|| SpinnerWaits::page().remaining_ms(page::now()) <= 0.0);
        use_effect_on((), move |()| {
            let remaining = SpinnerWaits::page().begin(page::now());
            #[expect(clippy::cast_possible_truncation, reason = "at most 200 milliseconds")]
            let timer = Timeout::new(remaining.ceil() as i32, move || has_waited.set(true));
            Some(Waiting { _timer: timer })
        });
        has_waited()
    }

    fn use_suggestion_menu(&self, options: SuggestionMenuOptions) -> SuggestionMenuState {
        let mut highlight = use_signal(|| None::<usize>);
        let popover = use_element_ref();
        let placement = use_popover_position(
            &options.anchor,
            &popover,
            options.open,
            PopoverOptions::UNDER_FIELD,
        );
        let handle_menu_key = use_callback(move |event: KeyboardEvent| {
            let count = options.item_count;
            match event.key() {
                Key::Escape if options.open => {
                    page::stop(&event);
                    options.ondismiss.call(());
                    highlight.set(None);
                }
                Key::ArrowDown if count > 0 => {
                    event.prevent_default();
                    options.onreopen.call(());
                    let next = highlight().map_or(0, |place| (place + 1).min(count - 1));
                    highlight.set(Some(next));
                }
                Key::ArrowUp if count > 0 => {
                    event.prevent_default();
                    let next = highlight().map_or(0, |place| place.saturating_sub(1));
                    highlight.set(Some(next));
                }
                Key::Enter if options.open && highlight().is_some_and(|place| place < count) => {
                    event.prevent_default();
                    if let Some(place) = highlight() {
                        options.onchoose.call(place);
                    }
                    highlight.set(None);
                }
                _ => return false,
            }
            true
        });
        SuggestionMenuState {
            highlight: highlight(),
            set_highlight: use_callback(move |place| highlight.set(place)),
            popover,
            placement,
            handle_menu_key,
        }
    }

    fn open_task_detail_in_edit(&self, task_id: &str) {
        self.page.open_detail(task_id, true);
    }

    fn input_class(&self) -> &'static str {
        "bg-surface-control border border-edge-input rounded px-3 py-1.5 text-sm text-fg-tertiary w-full focus:outline-none focus:border-accent"
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        self.page.configs.get().global_config.automation.clone()
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        rsx! {
            InfoTip { label, text }
        }
    }

    fn priorities(&self) -> Vec<AppConfigBacklogPriority> {
        self.page.configs.get().config.backlog.priorities.clone()
    }

    fn label_colors(&self) -> IndexMap<String, String> {
        self.page.configs.get().config.backlog.label_colors.clone()
    }

    fn all_existing_labels(&self) -> Vec<String> {
        let items = LabelledItems::read(&self.page.backlog.get(), &self.page.board.get());
        all_existing_labels(&items.label_usage(&self.page.configs.get().config))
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
