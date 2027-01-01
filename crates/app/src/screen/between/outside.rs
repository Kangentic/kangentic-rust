//! What the shared components ask of the app, answered from its stores.

use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigAutomation, AppConfigBacklogPriority, PRMergeReadiness, PRState,
    ProjectSearchEntry, RendererErrorContext,
};
use kangentic_ui_app::browser_page::deep_stack;
use kangentic_ui_app::hooks::use_popover_position;
use kangentic_ui_app::hooks::use_terminal::theme::{
    resolve_terminal_background, resolve_terminal_foreground,
};
use kangentic_ui_app::hooks::{use_spinner_wait, use_suggestion_menu};
use kangentic_ui_app::index;
use kangentic_ui_board_manager::automation::automation_drafts;
use kangentic_ui_common::outside::{
    DescriptionMentions, DescriptionMentionsOptions, KeybindingOptions, LinkOpener, Outside,
    PrCardLook, PrPillFit, PrPillForm, PrPillLook, SplicedText, SuggestionMenuOptions,
    SuggestionMenuState, TemplateSegment, TemplateVariableTrigger, TerminalColors,
};
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::{self, ElementRef};
use kangentic_ui_hooks::git::pr_pill_fit::{self, PrPillFitInput};
use kangentic_ui_hooks::git::pr_state;
use kangentic_ui_hooks::input::use_keybinding;
use kangentic_ui_hooks::input::{BrowserInput, InputEvent, InputTarget};
use kangentic_ui_hooks::tasks::use_all_existing_labels::all_existing_labels;
use kangentic_ui_hooks::tasks::use_description_mentions::{
    MentionField, MentionInputs, MentionPage, use_description_mentions,
};
use kangentic_ui_hooks::tasks::use_label_usage::LabelledItems;
use kangentic_ui_hooks::{ipc_error, use_device_pixel_ratio, use_link_opener};
use kangentic_ui_settings_panel::settings::settings_card::InfoTip;
use kangentic_ui_settings_panel::settings::shared::INPUT_CLASS;
use kangentic_ui_stores::backlog::BacklogState;
use kangentic_ui_stores::pr_sign_in::PrSignInState;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{BOARD, Screens, show_store};
use kangentic_ui_stores_board::window::Window;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::open::{FailureFields, TimedToastInput, Toasts as _};
use kangentic_ui_utils_text::links::link_open::LinkTarget;
use kangentic_ui_utils_text::look::icon_registry::{ICON_CATALOG_TEXT, IconCatalogSource};
use kangentic_ui_window_manager::terminal::browser::BrowserWindow;
use kangentic_window_api::messages::projects::SearchEntries;
use wasm_bindgen::JsCast as _;
use web_sys::HtmlTextAreaElement;

use super::pop_out::CONFIG;
use crate::dev::IS_DEV;
use crate::screen::app::is_mac;
use crate::screen::app::{App, Links};

// A shared component reads them while it is drawn, and is drawn again when one of them changes.
static PR_SIGN_INS: GlobalSignal<Rc<PrSignInState>> = Signal::global(Rc::default);
static BACKLOG: GlobalSignal<Rc<BacklogState>> = Signal::global(Rc::default);

pub fn show_shared_stores(app: &App) -> [Subscription; 2] {
    [
        show_store(app.stores.pr_sign_ins.store(), &PR_SIGN_INS),
        show_store(app.stores.backlog.store(), &BACKLOG),
    ]
}

/// The icons a user can pick, which are part of the program.
pub struct Catalog;

impl IconCatalogSource for Catalog {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        std::future::ready(Ok(ICON_CATALOG_TEXT.to_owned())).boxed_local()
    }
}

/// The text field a menu of files belongs to.
struct Field {
    textarea: ElementRef,
    onchange: Callback<String>,
}

fn text_area(of: &ElementRef) -> Option<HtmlTextAreaElement> {
    of.get()?.dyn_into().ok()
}

impl MentionField for Field {
    fn change(&self, text: &str) {
        self.onchange.call(text.to_owned());
    }

    fn focus(&self) {
        if let Some(area) = text_area(&self.textarea) {
            // Fails only for a field that is on its way out.
            let _ = area.focus();
        }
    }

    fn set_cursor(&self, place: usize) {
        let place = u32::try_from(place).unwrap_or(u32::MAX);
        if let Some(area) = text_area(&self.textarea) {
            let _ = area.set_selection_range(place, place);
        }
    }
}

impl Outside for Links {
    fn is_mac(&self) -> bool {
        is_mac()
    }

    fn can_restart_app(&self) -> bool {
        IS_DEV
    }

    fn effective_combo(&self, action_id: &str) -> String {
        use_keybinding::combo_of(&CONFIG.read(), action_id)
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

    fn overlay_gate(&self) -> OverlayGate {
        self.app().windows.overlays.clone()
    }

    fn add_toast(&self, toast: TimedToastInput) {
        self.app().board.add_toast(toast);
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

    fn report_renderer_failure(
        &self,
        area: &'static str,
        operation: &'static str,
        error: &CaughtError,
    ) {
        Window::report_failure(&*self.app().stores.window, area, operation, error);
    }

    fn report_boundary_error(&self, error: &CapturedError, tags: &RendererErrorContext) {
        let reporting = &self.app().reporting;
        index::report_boundary_error(reporting, error, &tags.into(), &deep_stack());
    }

    fn no_terminal_is_focused(&self) {
        self.app().terminals.focused.sync(&IndexSet::new());
    }

    fn device_pixel_ratio(&self) -> f64 {
        use_device_pixel_ratio::use_device_pixel_ratio()
    }

    fn priorities(&self) -> Vec<AppConfigBacklogPriority> {
        CONFIG.read().config.backlog.priorities.clone()
    }

    fn label_colors(&self) -> IndexMap<String, String> {
        CONFIG.read().config.backlog.label_colors.clone()
    }

    fn all_existing_labels(&self) -> Vec<String> {
        let items = LabelledItems::read(&BACKLOG.read(), &BOARD.read());
        all_existing_labels(&items.label_usage(&CONFIG.read().config))
    }

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        Rc::new(Catalog)
    }

    fn use_spinner_wait(&self) -> bool {
        use_spinner_wait::use_spinner_wait()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        use_popover_position::place_popover(trigger, popover, options)
    }

    fn use_suggestion_menu(&self, options: SuggestionMenuOptions) -> SuggestionMenuState {
        use_suggestion_menu::use_suggestion_menu(options)
    }

    fn use_link_opener(&self, task_id: Option<&str>) -> LinkOpener {
        let opener = use_link_opener::use_link_opener(&self.app().task_links, task_id);
        let rows = opener.rows().into_iter().map(|row| TooltipRow {
            id: Some(link_target_id(row.id).to_owned()),
            label: row.label,
            keys: row.keys,
            ..TooltipRow::default()
        });
        LinkOpener {
            rows: rows.collect(),
            open: use_callback(move |(url, click): (String, ClickModifiers)| {
                opener.open(&url, &click)
            }),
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

    fn missing_pr_sign_in(&self, pr_url: &str) -> Option<String> {
        PR_SIGN_INS
            .read()
            .missing_by_url
            .get(pr_url)
            .cloned()
            .flatten()
    }

    fn request_pr_sign_in(&self, pr_url: &str) {
        self.app().stores.pr_sign_ins.request(pr_url);
    }

    fn recheck_pr_sign_in(&self, pr_url: &str) {
        self.app().stores.pr_sign_ins.recheck(pr_url);
    }

    fn open_task_detail_in_edit(&self, task_id: &str) {
        self.app().board.open_detail(task_id, true);
    }

    fn terminal_colors(&self) -> TerminalColors {
        let config = CONFIG.read();
        let colors = Some(&config.config.terminal.colors);
        TerminalColors {
            background: resolve_terminal_background(colors).to_owned(),
            foreground: resolve_terminal_foreground(colors).to_owned(),
        }
    }

    fn input_class(&self) -> &'static str {
        INPUT_CLASS
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        CONFIG.read().agent_list.to_vec()
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        CONFIG.read().global_config.automation.clone()
    }

    fn current_project_id(&self) -> Option<String> {
        self.app().stores.project_id()
    }

    fn template_variable_trigger(
        &self,
        value: &str,
        start: usize,
        end: usize,
    ) -> Option<TemplateVariableTrigger> {
        automation_drafts::detect_template_variable_trigger(value, start, end)
    }

    fn splice_at_range(
        &self,
        value: &str,
        start: usize,
        end: usize,
        inserted: &str,
    ) -> SplicedText {
        automation_drafts::splice_at_range(value, start, end, inserted)
    }

    fn split_template_segments(&self, value: &str) -> Vec<TemplateSegment> {
        automation_drafts::split_template_segments(value)
    }

    fn use_description_mentions(&self, options: DescriptionMentionsOptions) -> DescriptionMentions {
        let page = use_hook(|| self.mention_page());
        let textarea = options.textarea.clone();
        let inputs = MentionInputs {
            value: options.value,
            search_cwd: options.search_folder,
            disabled: options.disabled,
            field: Rc::new(Field {
                textarea: textarea.clone(),
                onchange: options.onchange,
            }),
        };
        let mentions = use_description_mentions(&page, inputs);
        let menu = mentions.menu();
        let (follows, keys, moves, picks) = (
            mentions.clone(),
            mentions.clone(),
            mentions.clone(),
            mentions.clone(),
        );
        DescriptionMentions {
            menu_open: menu.is_open,
            items: menu.items.iter().map(|entry| (**entry).clone()).collect(),
            is_loading: menu.is_loading,
            helper_text: menu.helper_text.show(),
            active_index: menu.active_index,
            follow_field: use_callback(move |()| {
                let Some(area) = text_area(&textarea) else {
                    return;
                };
                let place =
                    |place: Result<Option<u32>, _>| place.ok().flatten().unwrap_or(0) as usize;
                follows.on_selection(
                    &area.value(),
                    place(area.selection_start()),
                    place(area.selection_end()),
                );
            }),
            handle_key: use_callback(move |event: KeyboardEvent| {
                if keys.on_key(&event.key().to_string()) {
                    event.prevent_default();
                    page::stop(&event);
                }
            }),
            set_active_index: use_callback(move |index| moves.set_active_index(index)),
            select_item: use_callback(move |entry: ProjectSearchEntry| picks.select_item(&entry)),
            reset: use_callback(move |()| mentions.reset()),
        }
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        rsx! {
            InfoTip { label, text }
        }
    }
}

const fn link_target_id(target: LinkTarget) -> &'static str {
    match target {
        LinkTarget::DefaultBrowser => "default-browser",
        LinkTarget::KangenticBrowser => "kangentic-browser",
    }
}

impl Links {
    fn mention_page(&self) -> MentionPage {
        let app = self.app();
        let frame = app.frame.clone();
        MentionPage {
            search: Rc::new(move |input| Box::pin(frame.ask(SearchEntries { input }))),
            timers: Rc::clone(&app.windows.timers),
            frames: Rc::new(BrowserWindow),
            spawn: app.around.clone(),
            page: Rc::new(BrowserInput),
        }
    }
}
