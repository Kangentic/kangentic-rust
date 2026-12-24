//! What the components need from crates that use them, so cannot be called: the stores and a few hooks.
//!
//! The app hands over one [`Outside`] at its root with [`use_outside_provider`]. Each method says which
//! original it stands for. A component calls them while it is drawn, so one that reads a store has to read
//! its signal. Then the component is drawn again when the store changes. One named `use_...` is a hook, so
//! it is called every time the component is drawn and may hold state of its own.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::keybindings::registry::effective_combo;
use kangentic_shared_types::{
    AppConfigBacklogPriority, DEFAULT_PRIORITY_CONFIG, DefaultPriority, PRMergeReadiness, PRState,
};
use kangentic_ui_helpers_board::keybindings::ClickModifiers;
use kangentic_ui_helpers_text::icon_registry::IconCatalogSource;
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::icon::GIT_PULL_REQUEST;

use crate::page::{self, ElementRef};
use crate::popover_position::{PopoverOptions, PopoverPlacement};
use crate::tooltip::TooltipRow;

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
    fn pr_state_label(&self, _state: Option<PRState>, _readiness: Option<PRMergeReadiness>) -> String {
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

    /// The icon whose tooltip explains a setting: `InfoTip`.
    fn info_tip(&self, _label: &str, _text: &str) -> Element {
        VNode::empty()
    }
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
