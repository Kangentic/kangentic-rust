//! What the components need from crates that use them, so cannot be called: the stores and a few hooks.
//!
//! The app hands over one [`Outside`] at its root with [`use_outside_provider`]. Each method says which
//! original it stands for. A component calls them while it is drawn, so one that reads a store has to read
//! its signal. Then the component is drawn again when the store changes. One named `use_...` is a hook, so
//! it is called every time the component is drawn and may hold state of its own.

use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::keybindings::registry::effective_combo;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigAutomation, AppConfigBacklogPriority, DEFAULT_PRIORITY_CONFIG,
    DefaultPriority, PRMergeReadiness, PRState, ProjectSearchEntry, RendererErrorContext,
};
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::icon::GIT_PULL_REQUEST;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_board::open::{FailureFields, TimedToastInput};
use kangentic_ui_utils_text::look::icon_registry::IconCatalogSource;

use crate::overlays::popover_position::{PopoverOptions, PopoverPlacement};
use crate::overlays::tooltip::TooltipRow;
use crate::page::{self, ElementRef};

/// The gate of a page that has none of its own.
static WINDOW_OVERLAYS: GlobalSignal<OverlayGate> = Signal::global(OverlayGate::default);

/// Every method has an answer for a page with nothing around it. A test or an example page overrides
/// what it shows.
pub trait Outside {
    /// Whether `Mod` is Cmd here: `window.electronAPI.platform`.
    fn is_mac(&self) -> bool {
        false
    }

    /// The keys of a shortcut now, `Mod+Shift+P`: `useEffectiveCombo`.
    fn effective_combo(&self, action_id: &str) -> String {
        effective_combo(action_id, None).to_owned()
    }

    /// Calls `handle` when the user presses a shortcut. A hook: `useKeybinding`. It keeps the key from the
    /// page and from every listener after it, as the original does unless told otherwise.
    fn use_keybinding(
        &self,
        _action_id: &'static str,
        _options: KeybindingOptions,
        _handle: Callback<web_sys::Event>,
    ) {
    }

    /// The window's open overlays: `src/renderer/utils/overlay-gate.ts`. There is one for the whole window.
    fn overlay_gate(&self) -> OverlayGate {
        WINDOW_OVERLAYS.peek().clone()
    }

    /// `useToastStore().addToast`
    fn add_toast(&self, _toast: TimedToastInput) {}

    /// What the user reads of a failed request: `describeIpcError(error)`.
    fn describe_ipc_error(&self, error: &CaughtError) -> String {
        error.message.clone()
    }

    /// `asSentence(reason)`
    fn as_sentence(&self, reason: &str) -> String {
        reason.to_owned()
    }

    /// The body of a toast about a failed request, and whether main has reported it:
    /// `ipcFailureToastFields(error, reasonFallback)`.
    fn failure_toast_fields(&self, error: &CaughtError, _reason_fallback: &str) -> FailureFields {
        FailureFields {
            message: self.as_sentence(&self.describe_ipc_error(error)),
            reported: false,
        }
    }

    /// Reports a failure the user may not see, under two fixed words: `reportRendererFailure`.
    fn report_renderer_failure(
        &self,
        _area: &'static str,
        _operation: &'static str,
        _error: &CaughtError,
    ) {
    }

    /// Reports an error a boundary caught: `reportCaughtRenderError`, which reads `boundaryReportTags`.
    fn report_boundary_error(&self, _error: &CapturedError, _tags: &RendererErrorContext) {}

    /// The window's own page is gone, so no terminal is in view: `syncFocusedTerminals(new Set())`.
    fn no_terminal_is_focused(&self) {}

    /// Whether the app can start itself again, which only a development build can.
    fn can_restart_app(&self) -> bool {
        false
    }

    /// Screen pixels in one of the page: `useDevicePixelRatio`.
    fn device_pixel_ratio(&self) -> f64 {
        page::window().map_or(1.0, |window| window.device_pixel_ratio())
    }

    /// The project's scale of priorities, or the usual one: `useConfigStore`.
    fn priorities(&self) -> Vec<AppConfigBacklogPriority> {
        let level = |level: &DefaultPriority| AppConfigBacklogPriority {
            label: level.label.to_owned(),
            color: level.color.to_owned(),
        };
        DEFAULT_PRIORITY_CONFIG.iter().map(level).collect()
    }

    /// The color of each label that has one: `config.backlog.labelColors`.
    fn label_colors(&self) -> IndexMap<String, String> {
        IndexMap::new()
    }

    /// Every label a task or a backlog item has: `useAllExistingLabels`.
    fn all_existing_labels(&self) -> Vec<String> {
        Vec::new()
    }

    /// Where the icons are that a user can pick. The window asks once.
    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        Rc::new(Nothing)
    }

    /// Whether a spinner may show by now. A hook: `useSpinnerWait`.
    fn use_spinner_wait(&self) -> bool {
        true
    }

    /// Puts a popover beside its trigger. This is what `usePopoverPosition` does each time one opens.
    fn place_popover(
        &self,
        _trigger: &web_sys::Element,
        _popover: &web_sys::Element,
        _options: PopoverOptions,
    ) -> PopoverPlacement {
        PopoverPlacement::default()
    }

    /// The highlight and the keys of the list under a text field. A hook: `useSuggestionMenu`.
    fn use_suggestion_menu(&self, _options: SuggestionMenuOptions) -> SuggestionMenuState {
        SuggestionMenuState {
            highlight: None,
            set_highlight: use_callback(|_| {}),
            popover: page::use_element_ref(),
            placement: PopoverPlacement::default(),
            handle_menu_key: use_callback(|_| false),
        }
    }

    /// How a link opens, and what its tooltip says about that. A hook: `useLinkOpener`.
    fn use_link_opener(&self, _task_id: Option<&str>) -> LinkOpener {
        LinkOpener {
            rows: Vec::new(),
            open: use_callback(|_| {}),
        }
    }

    /// The state of a pull request in a word: `prStatePresentation(state, readiness).label`.
    fn pr_state_label(
        &self,
        _state: Option<PRState>,
        _readiness: Option<PRMergeReadiness>,
    ) -> String {
        String::new()
    }

    /// Whether it can be merged, as a sentence: `prMergeReadinessTooltip`.
    fn pr_merge_readiness_tooltip(
        &self,
        _state: Option<PRState>,
        _readiness: Option<PRMergeReadiness>,
    ) -> Option<String> {
        None
    }

    /// How a pull request's pill looks: `prPillPresentation`.
    fn pr_pill(&self, _state: Option<PRState>, _readiness: Option<PRMergeReadiness>) -> PrPillLook {
        PrPillLook {
            glyph: GIT_PULL_REQUEST,
            tone_class: "bg-surface-hover/50 text-fg-muted ring-1 ring-fg-muted/20",
            pulse: false,
        }
    }

    /// How its pill on a board card looks: `prCardPresentation`.
    fn pr_card(&self, _state: Option<PRState>, _readiness: Option<PRMergeReadiness>) -> PrCardLook {
        PrCardLook {
            glyph: GIT_PULL_REQUEST,
            tone_class: "bg-surface-hover/50 text-fg-muted ring-1 ring-fg-muted/20",
            state_icon: None,
            word: String::new(),
        }
    }

    /// The longest form that fits: `choosePrPillForm`.
    fn choose_pr_pill_form(&self, _fit: PrPillFit) -> PrPillForm {
        PrPillForm::Bare
    }

    /// The host that has to be connected before this pull request's state is known:
    /// `usePrSignInStore().missingByUrl`.
    fn missing_pr_sign_in(&self, _pr_url: &str) -> Option<String> {
        None
    }

    /// Asks whether that host is connected, once for each link: `usePrSignInStore().request`.
    fn request_pr_sign_in(&self, _pr_url: &str) {}

    /// Asks again: `usePrSignInStore().recheck`.
    fn recheck_pr_sign_in(&self, _pr_url: &str) {}

    /// `useSessionStore().setDetailTaskId(taskId, { initialEdit: true })`.
    fn open_task_detail_in_edit(&self, _task_id: &str) {}

    /// The terminal's background and text color: `resolveTerminalBackground`, `resolveTerminalForeground`.
    fn terminal_colors(&self) -> TerminalColors {
        TerminalColors {
            background: "#0c0c0c".to_owned(),
            foreground: "#e4e4e7".to_owned(),
        }
    }

    /// The class of a text field in the settings: `INPUT_CLASS`.
    fn input_class(&self) -> &'static str {
        ""
    }

    /// The agents on this computer: `useConfigStore().agentList`.
    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        Vec::new()
    }

    /// Which agent does the small jobs: `globalConfig.automation`.
    fn automation_config(&self) -> Option<AppConfigAutomation> {
        None
    }

    /// The project that is open: `useProjectStore().currentProject?.id`.
    fn current_project_id(&self) -> Option<String> {
        None
    }

    /// The `{{` the caret stands in, between the start and the end of the selection:
    /// `detectTemplateVariableTrigger`.
    fn template_variable_trigger(
        &self,
        _value: &str,
        _start: usize,
        _end: usize,
    ) -> Option<TemplateVariableTrigger> {
        None
    }

    /// The text with this in place of a part of it: `spliceAtRange`.
    fn splice_at_range(
        &self,
        value: &str,
        _start: usize,
        end: usize,
        _inserted: &str,
    ) -> SplicedText {
        SplicedText {
            text: value.to_owned(),
            cursor: end,
        }
    }

    /// The text cut into variables and what is between them: `splitTemplateSegments`.
    fn split_template_segments(&self, value: &str) -> Vec<TemplateSegment> {
        let whole = TemplateSegment {
            text: value.to_owned(),
            variable: None,
        };
        Vec::from_iter((!value.is_empty()).then_some(whole))
    }

    /// The menu of files behind an `@` in a description. A hook: `useDescriptionMentions`.
    fn use_description_mentions(
        &self,
        _options: DescriptionMentionsOptions,
    ) -> DescriptionMentions {
        DescriptionMentions {
            menu_open: false,
            items: Vec::new(),
            is_loading: false,
            helper_text: String::new(),
            active_index: 0,
            follow_field: use_callback(|()| {}),
            handle_key: use_callback(|_| {}),
            set_active_index: use_callback(|_| {}),
            select_item: use_callback(|_| {}),
            reset: use_callback(|()| {}),
        }
    }

    /// The icon whose tooltip explains a setting: `InfoTip`.
    fn info_tip(&self, _label: &str, _text: &str) -> Element {
        VNode::empty()
    }
}

/// How a shortcut listens: `UseKeybindingOptions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeybindingOptions {
    pub enabled: bool,
    /// Before the elements hear the key.
    pub capture: bool,
    /// On the document and not on the window.
    pub on_document: bool,
}

#[derive(Clone, PartialEq)]
pub struct PrPillLook {
    pub glyph: IconData,
    pub tone_class: &'static str,
    /// Its edge pulses while the checks run.
    pub pulse: bool,
}

#[derive(Clone, PartialEq)]
pub struct PrCardLook {
    pub glyph: IconData,
    pub tone_class: &'static str,
    /// After the number, for a state the glyph does not say.
    pub state_icon: Option<IconData>,
    pub word: String,
}

/// How much of its state a card's pill shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrPillForm {
    /// The state's icon and its word.
    Word,
    Icon,
    /// The number alone.
    Bare,
}

impl PrPillForm {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Word => "word",
            Self::Icon => "icon",
            Self::Bare => "bare",
        }
    }
}

/// The room of a card's pill, and how wide its forms are: `PrPillFitInput`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrPillFit {
    pub available_width: f64,
    pub word_form_width: f64,
    pub icon_form_width: f64,
    pub has_state_icon: bool,
    pub has_word: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalColors {
    pub background: String,
    pub foreground: String,
}

/// How links open: `LinkOpener`.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkOpener {
    /// What each click does, the plain one first.
    pub rows: Vec<TooltipRow>,
    /// Opens a link where a click with these keys goes.
    pub open: Callback<(String, ClickModifiers)>,
}

/// Where a variable is being typed, in UTF-16 units as a text field counts: `TemplateVariableTrigger`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateVariableTrigger {
    pub query: String,
    pub range_start: usize,
    pub range_end: usize,
}

/// A text after an insert, and where the caret goes, in UTF-16 units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplicedText {
    pub text: String,
    pub cursor: usize,
}

/// A piece of a template: `TemplateSegment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSegment {
    pub text: String,
    /// The name, when the piece is a variable.
    pub variable: Option<String>,
}

/// What `useDescriptionMentions` needs.
#[derive(Clone, PartialEq)]
pub struct DescriptionMentionsOptions {
    pub value: String,
    pub onchange: Callback<String>,
    /// The folder it looks in. Without one there is no menu.
    pub search_folder: Option<String>,
    pub disabled: bool,
    pub textarea: ElementRef,
}

/// What `useDescriptionMentions` gives.
#[derive(Clone, PartialEq)]
pub struct DescriptionMentions {
    pub menu_open: bool,
    pub items: Vec<ProjectSearchEntry>,
    pub is_loading: bool,
    pub helper_text: String,
    pub active_index: usize,
    /// Reads the text and the caret of the field again, after either changed.
    pub follow_field: Callback<()>,
    /// Takes a key of the field. It prevents the key's own action when the menu had a use for it.
    pub handle_key: Callback<KeyboardEvent>,
    pub set_active_index: Callback<usize>,
    pub select_item: Callback<ProjectSearchEntry>,
    pub reset: Callback<()>,
}

/// What a list under a text field needs: `SuggestionMenuOptions`.
#[derive(Clone, PartialEq)]
pub struct SuggestionMenuOptions {
    pub anchor: ElementRef,
    pub item_count: usize,
    pub open: bool,
    /// The item at this place was chosen with Enter.
    pub onchoose: Callback<usize>,
    pub ondismiss: Callback<()>,
    pub onreopen: Callback<()>,
}

/// What `useSuggestionMenu` gives.
#[derive(Clone, PartialEq)]
pub struct SuggestionMenuState {
    pub highlight: Option<usize>,
    pub set_highlight: Callback<Option<usize>>,
    pub popover: ElementRef,
    pub placement: PopoverPlacement,
    /// Takes a key of the text field, and says whether the menu had a use for it.
    pub handle_menu_key: Callback<KeyboardEvent, bool>,
}

struct Nothing;

impl Outside for Nothing {}

impl IconCatalogSource for Nothing {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        let error = CaughtError {
            name: Some("Error".to_owned()),
            message: "this page has no icon catalog".to_owned(),
            ..CaughtError::default()
        };
        std::future::ready(Err(error)).boxed_local()
    }
}

/// Gives every component below what they need from outside. The app's root does this.
pub fn use_outside_provider(outside: impl FnOnce() -> Rc<dyn Outside>) {
    use_context_provider(outside);
}

/// What the app handed over.
#[must_use]
pub fn use_outside() -> Rc<dyn Outside> {
    use_hook(|| try_consume_context::<Rc<dyn Outside>>().unwrap_or_else(|| Rc::new(Nothing)))
}

/// The keys of a shortcut now, or nothing without one.
#[must_use]
pub fn use_effective_combo(action_id: Option<&str>) -> String {
    let outside = use_outside();
    action_id.map_or_else(String::new, |action_id| outside.effective_combo(action_id))
}
