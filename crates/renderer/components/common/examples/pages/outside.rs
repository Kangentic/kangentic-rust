//! What the components need from other crates, small but with the original's behavior, so a page here can be
//! compared with one of the original. The real ones are ported by the tasks that own them.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_content::keybindings::combo_match::ComboKeyState;
use kangentic_shared_types::{
    AgentDetectionInfo, AppConfigAutomation, LinkClickTarget, PRMergeReadiness, PRState,
    ProjectSearchEntry, ProjectSearchEntryKind,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::outside::{
    DescriptionMentions, DescriptionMentionsOptions, KeybindingOptions, LinkOpener, Outside,
    PrCardLook, PrPillFit, PrPillForm, PrPillLook, SplicedText, SuggestionMenuOptions,
    SuggestionMenuState, TemplateSegment, TemplateVariableTrigger,
};
use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, PopoverPlacement, PopoverStrategy,
    PopoverVertical, PreferRight, use_popover_position,
};
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::{self, Listener, Timeout, use_element_ref};
use kangentic_ui_kit::icon::{
    BAN, CIRCLE_CHECK, CIRCLE_X, CLOCK, GIT_MERGE, GIT_MERGE_CONFLICT, GIT_PULL_REQUEST,
    GIT_PULL_REQUEST_CLOSED, GIT_PULL_REQUEST_DRAFT, INFO,
};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_utils_board::input::description_mentions::{
    DescriptionMentionTrigger, detect_description_mention_trigger,
    extend_description_mention_range_for_trailing_space, replace_description_range,
};
use kangentic_ui_utils_board::input::keybindings::{
    ClickModifiers, ComboEvent, format_combo_segments, matches_combo,
};
use kangentic_ui_utils_board::input::overlay_gate::OverlayGate;
use kangentic_ui_utils_text::links::link_open::{LinkTarget, plan_link_actions};
use kangentic_ui_utils_text::look::icon_registry::{ICON_CATALOG_TEXT, IconCatalogSource};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlTextAreaElement};

/// The files an `@` finds.
const FILES: [&str; 3] = ["src/main.ts", "src/menu.ts", "docs/menu.md"];

#[derive(Default)]
pub struct Example {
    pub gate: OverlayGate,
    pub label_colors: IndexMap<String, String>,
    pub all_labels: Vec<String>,
}

struct Catalog;

impl IconCatalogSource for Catalog {
    fn load(&self) -> LocalBoxFuture<'static, Result<String, CaughtError>> {
        std::future::ready(Ok(ICON_CATALOG_TEXT.to_owned())).boxed_local()
    }
}

const OPEN_CLASS: &str = "bg-emerald-400/10 text-emerald-400 ring-1 ring-emerald-400/20";
const IN_FLIGHT_CLASS: &str = "bg-sky-400/10 text-sky-400 ring-1 ring-sky-400/20";
const FIXABLE_CLASS: &str = "bg-red-400/10 text-red-400 ring-1 ring-red-400/20";
const BLOCKED_CLASS: &str = "bg-amber-400/10 text-amber-400 ring-1 ring-amber-400/20";
const MERGED_CLASS: &str = "bg-purple-400/10 text-purple-400 ring-1 ring-purple-400/20";
const NEUTRAL_CLASS: &str = "bg-surface-hover/50 text-fg-muted ring-1 ring-fg-muted/20";

/// `prStatePresentation(state, readiness).badgeClass`, and of a pull request with no state the neutral one.
fn tone_class(state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> &'static str {
    match (state, readiness) {
        (Some(PRState::Open), Some(PRMergeReadiness::Failing | PRMergeReadiness::Conflicting)) => {
            FIXABLE_CLASS
        }
        (Some(PRState::Open), Some(PRMergeReadiness::Blocked)) => BLOCKED_CLASS,
        (Some(PRState::Open), Some(PRMergeReadiness::Queued | PRMergeReadiness::Running)) => {
            IN_FLIGHT_CLASS
        }
        (Some(PRState::Open), _) => OPEN_CLASS,
        (Some(PRState::Merged), _) => MERGED_CLASS,
        _ => NEUTRAL_CLASS,
    }
}

fn state_glyph(state: Option<PRState>) -> IconData {
    match state {
        Some(PRState::Draft) => GIT_PULL_REQUEST_DRAFT,
        Some(PRState::Merged) => GIT_MERGE,
        Some(PRState::Closed) => GIT_PULL_REQUEST_CLOSED,
        _ => GIT_PULL_REQUEST,
    }
}

fn write_styles(element: &HtmlElement, styles: &[(&str, &str)]) {
    for (name, value) in styles {
        // Fails only for a name that is no property.
        let _ = element.style().set_property(name, value);
    }
}

/// The caret as the text field counts, in UTF-16 units.
fn slice(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let end = end.min(units.len());
    String::from_utf16_lossy(&units[start.min(end)..end])
}

impl Outside for Example {
    fn overlay_gate(&self) -> OverlayGate {
        self.gate.clone()
    }

    fn use_keybinding(
        &self,
        action_id: &'static str,
        options: KeybindingOptions,
        handle: Callback<web_sys::Event>,
    ) {
        let listener = use_hook(|| Rc::new(RefCell::new(None::<Listener>)));
        let combo = self.effective_combo(action_id);
        use_effect(use_reactive!(|options, combo| {
            let hear = move |event: web_sys::Event| {
                let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else {
                    return;
                };
                let state = ComboKeyState {
                    key: key.key(),
                    code: key.code(),
                    ctrl_key: key.ctrl_key(),
                    meta_key: key.meta_key(),
                    alt_key: key.alt_key(),
                    shift_key: key.shift_key(),
                };
                if matches_combo(ComboEvent::Key(&state), &combo, false) {
                    event.prevent_default();
                    event.stop_propagation();
                    handle.call(event);
                }
            };
            let target: Option<web_sys::EventTarget> = if options.on_document {
                page::document().map(Into::into)
            } else {
                page::window().map(Into::into)
            };
            *listener.borrow_mut() = target.filter(|_| options.enabled).map(|target| {
                if options.capture {
                    Listener::capture(&target, "keydown", hear)
                } else {
                    Listener::bubble(&target, "keydown", hear)
                }
            });
        }));
    }

    fn label_colors(&self) -> IndexMap<String, String> {
        self.label_colors.clone()
    }

    fn all_existing_labels(&self) -> Vec<String> {
        self.all_labels.clone()
    }

    fn icon_catalog(&self) -> Rc<dyn IconCatalogSource> {
        Rc::new(Catalog)
    }

    fn use_spinner_wait(&self) -> bool {
        let mut is_over = use_signal(|| false);
        let timer = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
        use_effect(move || *timer.borrow_mut() = Timeout::new(200, move || is_over.set(true)));
        is_over()
    }

    fn place_popover(
        &self,
        trigger: &web_sys::Element,
        popover: &web_sys::Element,
        options: PopoverOptions,
    ) -> PopoverPlacement {
        let (Some(popover), Some(document)) = (popover.dyn_ref::<HtmlElement>(), page::document())
        else {
            return PopoverPlacement::default();
        };
        let trigger = trigger.get_bounding_client_rect();
        let padding = options.viewport_padding;
        let (window_width, window_height) = page::window_size();
        let px = |value: f64| format!("{value}px");
        if options.mode == PopoverMode::Dropdown {
            let width = if options.match_trigger_width {
                px(trigger.width())
            } else {
                String::new()
            };
            write_styles(popover, &[("width", &width)]);
        }
        let width = f64::from(popover.offset_width());
        let height = f64::from(popover.offset_height());
        let mut vertical = PopoverVertical::Below;
        let horizontal;
        if options.mode == PopoverMode::Dropdown {
            let prefers_right = match options.prefer_right {
                PreferRight::Auto => trigger.left() + trigger.width() / 2.0 > window_width / 2.0,
                PreferRight::Yes => true,
                PreferRight::No => false,
            };
            let space_below = window_height - trigger.bottom() - padding;
            let space_above = trigger.top() - padding;
            let (fits_below, fits_above) = (height <= space_below, height <= space_above);
            let is_above = if options.prefer_vertical == PopoverVertical::Above {
                fits_above || !fits_below
            } else {
                !fits_below && (fits_above || space_above > space_below)
            };
            if is_above {
                vertical = PopoverVertical::Above;
            }
            let is_right = if prefers_right {
                trigger.right() - width >= padding
            } else {
                trigger.left() + width + padding > window_width
            };
            horizontal = if is_right {
                PopoverHorizontal::Right
            } else {
                PopoverHorizontal::Left
            };
            if options.strategy == PopoverStrategy::Fixed {
                let layout = document.document_element();
                let layout_size =
                    |size: fn(&web_sys::Element) -> i32| layout.as_ref().map_or(0, size);
                let layout_width = f64::from(layout_size(web_sys::Element::client_width));
                let layout_height = f64::from(layout_size(web_sys::Element::client_height));
                let (top, bottom) = if is_above {
                    (String::new(), px(layout_height - trigger.top() + 8.0))
                } else {
                    (px(trigger.bottom() + 8.0), String::new())
                };
                let (left, right) = if is_right {
                    (String::new(), px(layout_width - trigger.right()))
                } else {
                    (px(trigger.left()), String::new())
                };
                let side = if is_above { space_above } else { space_below };
                let room = if is_right {
                    trigger.right() - padding
                } else {
                    window_width - trigger.left() - padding
                };
                write_styles(
                    popover,
                    &[
                        ("position", "fixed"),
                        ("margin-top", ""),
                        ("margin-bottom", ""),
                        ("top", &top),
                        ("bottom", &bottom),
                        ("left", &left),
                        ("right", &right),
                        ("--popover-available-height", &px((side - 8.0).max(0.0))),
                        ("--popover-available-width", &px(room.max(0.0))),
                    ],
                );
            } else {
                let (top, bottom) = if is_above { ("", "100%") } else { ("100%", "") };
                let (left, right) = if is_right { ("", "0") } else { ("0", "") };
                let margin = |is_set: bool| if is_set { "8px" } else { "" };
                write_styles(
                    popover,
                    &[
                        ("top", top),
                        ("bottom", bottom),
                        ("margin-top", margin(!is_above)),
                        ("margin-bottom", margin(is_above)),
                        ("left", left),
                        ("right", right),
                    ],
                );
            }
        } else {
            let fits_right = trigger.right() + width + padding <= window_width;
            let fits_left = trigger.left() - width >= padding;
            let is_right =
                fits_right || (!fits_left && trigger.left() <= window_width - trigger.right());
            horizontal = if is_right {
                PopoverHorizontal::Right
            } else {
                PopoverHorizontal::Left
            };
            let (near, far) = if is_right {
                (("left", "right"), ("margin-left", "margin-right"))
            } else {
                (("right", "left"), ("margin-right", "margin-left"))
            };
            let overflow = trigger.top() + height + padding - window_height;
            let top = if overflow > 0.0 {
                px(-overflow)
            } else {
                "0".to_owned()
            };
            write_styles(
                popover,
                &[
                    (near.0, "100%"),
                    (near.1, ""),
                    (far.0, "-1px"),
                    (far.1, ""),
                    ("top", &top),
                ],
            );
        }
        write_styles(popover, &[("visibility", "visible")]);
        PopoverPlacement {
            vertical,
            horizontal,
        }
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

    fn use_link_opener(&self, _task_id: Option<&str>) -> LinkOpener {
        let core = use_core();
        let plan = plan_link_actions(LinkClickTarget::Default, false, false);
        let row = |target: LinkTarget, combo| TooltipRow {
            id: Some("default-browser".to_owned()),
            label: target.label().show(),
            keys: format_combo_segments(combo, false),
            ..TooltipRow::default()
        };
        LinkOpener {
            rows: plan
                .actions()
                .into_iter()
                .map(|action| row(action.target, action.combo))
                .collect(),
            open: use_callback(move |(url, _): (String, ClickModifiers)| open_external(&core, url)),
        }
    }

    fn pr_state_label(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> String {
        match (state, readiness) {
            (Some(PRState::Open), Some(PRMergeReadiness::Ready)) => t!("ready"),
            (Some(PRState::Open), Some(PRMergeReadiness::Failing)) => t!("checks failing"),
            (Some(PRState::Open), Some(PRMergeReadiness::Blocked)) => t!("blocked"),
            (Some(PRState::Open), Some(PRMergeReadiness::Conflicting)) => t!("conflicts"),
            (Some(PRState::Open), Some(PRMergeReadiness::Queued)) => t!("queued"),
            (Some(PRState::Open), Some(PRMergeReadiness::Running)) => t!("running"),
            (Some(PRState::Open), _) => t!("open"),
            (Some(PRState::Draft), _) => t!("draft"),
            (Some(PRState::Merged), _) => t!("merged"),
            (Some(PRState::Closed), _) => t!("closed"),
            (None, _) => String::new(),
        }
    }

    fn pr_merge_readiness_tooltip(
        &self,
        state: Option<PRState>,
        readiness: Option<PRMergeReadiness>,
    ) -> Option<String> {
        if state != Some(PRState::Open) {
            return None;
        }
        Some(match readiness? {
            PRMergeReadiness::Ready => t!("Ready to merge as of the last PR refresh"),
            PRMergeReadiness::Failing => t!("A check or build failed as of the last PR refresh"),
            PRMergeReadiness::Blocked => {
                t!("Merge blocked by reviews or branch rules as of the last PR refresh")
            }
            PRMergeReadiness::Conflicting => {
                t!("Merge conflicts with the base branch as of the last PR refresh")
            }
            PRMergeReadiness::Queued => {
                t!("Required checks or policies are queued as of the last PR refresh")
            }
            PRMergeReadiness::Running => {
                t!("Required checks or policies are running as of the last PR refresh")
            }
            PRMergeReadiness::Unknown => return None,
        })
    }

    fn pr_pill(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrPillLook {
        let is_open = state == Some(PRState::Open);
        let glyph = if is_open && readiness == Some(PRMergeReadiness::Conflicting) {
            GIT_MERGE_CONFLICT
        } else {
            state_glyph(state)
        };
        let in_flight = matches!(
            readiness,
            Some(PRMergeReadiness::Queued | PRMergeReadiness::Running)
        );
        PrPillLook {
            glyph,
            tone_class: tone_class(state, readiness),
            pulse: is_open && in_flight,
        }
    }

    fn pr_card(&self, state: Option<PRState>, readiness: Option<PRMergeReadiness>) -> PrCardLook {
        let (state_icon, word) = match (state, readiness) {
            (Some(PRState::Open), Some(PRMergeReadiness::Ready)) => (
                Some(CIRCLE_CHECK),
                t!("Ready", context: "PR state on a board card"),
            ),
            (Some(PRState::Open), Some(PRMergeReadiness::Failing)) => (
                Some(CIRCLE_X),
                t!("Checks", context: "PR state on a board card"),
            ),
            (Some(PRState::Open), Some(PRMergeReadiness::Conflicting)) => (
                Some(CIRCLE_X),
                t!("Conflicts", context: "PR state on a board card"),
            ),
            (Some(PRState::Open), Some(PRMergeReadiness::Blocked)) => (
                Some(BAN),
                t!("Blocked", context: "PR state on a board card"),
            ),
            (Some(PRState::Open), Some(PRMergeReadiness::Queued)) => (
                Some(CLOCK),
                t!("Queued", context: "PR state on a board card"),
            ),
            (Some(PRState::Open), Some(PRMergeReadiness::Running)) => (
                Some(CLOCK),
                t!("Running", context: "PR state on a board card"),
            ),
            (Some(PRState::Open), _) => (None, t!("Open", context: "PR state on a board card")),
            (Some(PRState::Draft), _) => (None, t!("Draft", context: "PR state on a board card")),
            (Some(PRState::Merged), _) => (None, t!("Merged", context: "PR state on a board card")),
            (Some(PRState::Closed), _) => (None, t!("Closed", context: "PR state on a board card")),
            (None, _) => (None, String::new()),
        };
        PrCardLook {
            glyph: state_glyph(state),
            tone_class: tone_class(state, readiness),
            state_icon,
            word,
        }
    }

    fn choose_pr_pill_form(&self, fit: PrPillFit) -> PrPillForm {
        let room = fit.available_width + 0.5;
        if fit.has_word && fit.word_form_width <= room {
            PrPillForm::Word
        } else if fit.has_state_icon && fit.icon_form_width <= room {
            PrPillForm::Icon
        } else {
            PrPillForm::Bare
        }
    }

    fn input_class(&self) -> &'static str {
        "bg-surface-control border border-edge-input rounded px-3 py-1.5 text-sm text-fg-tertiary w-full focus:outline-none focus:border-accent"
    }

    fn agent_list(&self) -> Vec<AgentDetectionInfo> {
        let agent = serde_json::json!({
            "name": "claude", "displayName": "Claude Code", "found": true, "path": "/usr/bin/claude",
            "version": "1.0.0", "permissions": [], "defaultPermission": "default", "supportsSummarize": true, "supportsAnswerFromContext": true,
            "answerCapabilities": { "streaming": true, "search": true, "model": true, "effort": true, "defaultEffort": "low" },
        });
        serde_json::from_value(agent).into_iter().collect()
    }

    fn can_restart_app(&self) -> bool {
        true
    }

    fn automation_config(&self) -> Option<AppConfigAutomation> {
        Some(AppConfigAutomation {
            agent: Some(Some("claude".to_owned())),
            model: Some(Some("sonnet".to_owned())),
            ..AppConfigAutomation::default()
        })
    }

    fn current_project_id(&self) -> Option<String> {
        Some("project".to_owned())
    }

    fn template_variable_trigger(
        &self,
        value: &str,
        start: usize,
        end: usize,
    ) -> Option<TemplateVariableTrigger> {
        let units: Vec<u16> = value.encode_utf16().collect();
        let is_unit = |place: usize, character: char| {
            units
                .get(place)
                .is_some_and(|unit| u32::from(*unit) == u32::from(character))
        };
        let is_word = |unit: &u16| {
            char::from_u32(u32::from(*unit))
                .is_some_and(|character| character.is_ascii_alphanumeric() || character == '_')
        };
        let caret = start.min(units.len());
        if start != end {
            return None;
        }
        for place in (1..caret).rev() {
            if is_unit(place, '}') {
                return None;
            }
            if is_unit(place, '{') && is_unit(place - 1, '{') {
                let query = &units[place + 1..caret];
                if !query.iter().all(is_word) {
                    return None;
                }
                let tail = units[caret..]
                    .iter()
                    .take_while(|unit| is_word(unit))
                    .count();
                let is_closed = is_unit(caret + tail, '}') && is_unit(caret + tail + 1, '}');
                return Some(TemplateVariableTrigger {
                    query: String::from_utf16_lossy(query),
                    range_start: place - 1,
                    range_end: if is_closed { caret + tail + 2 } else { caret },
                });
            }
            let character = char::from_u32(u32::from(units[place]));
            if character.is_some_and(char::is_whitespace) {
                return None;
            }
        }
        None
    }

    fn splice_at_range(
        &self,
        value: &str,
        start: usize,
        end: usize,
        inserted: &str,
    ) -> SplicedText {
        SplicedText {
            text: slice(value, 0, start) + inserted + &slice(value, end, usize::MAX),
            cursor: start + inserted.encode_utf16().count(),
        }
    }

    fn split_template_segments(&self, value: &str) -> Vec<TemplateSegment> {
        let mut segments = Vec::new();
        let mut plain = String::new();
        let mut rest = value;
        while let Some(at) = rest.find("{{") {
            let after = &rest[at + 2..];
            let is_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
            let name = &after[..after
                .find(|character| !is_word(character))
                .unwrap_or(after.len())];
            plain.push_str(&rest[..at]);
            if name.is_empty() || !after[name.len()..].starts_with("}}") {
                plain.push('{');
                rest = &rest[at + 1..];
                continue;
            }
            if !plain.is_empty() {
                let text = std::mem::take(&mut plain);
                segments.push(TemplateSegment {
                    text,
                    variable: None,
                });
            }
            segments.push(TemplateSegment {
                text: format!("{{{{{name}}}}}"),
                variable: Some(name.to_owned()),
            });
            rest = &after[name.len() + 2..];
        }
        plain.push_str(rest);
        if !plain.is_empty() {
            segments.push(TemplateSegment {
                text: plain,
                variable: None,
            });
        }
        segments
    }

    fn use_description_mentions(&self, options: DescriptionMentionsOptions) -> DescriptionMentions {
        let mut trigger = use_signal(|| None::<DescriptionMentionTrigger>);
        // The query it was for, and what was found.
        let mut found = use_signal(|| None::<(String, Vec<ProjectSearchEntry>)>);
        let mut active_index = use_signal(|| 0_usize);
        let mut dismissed = use_signal(|| None::<DescriptionMentionTrigger>);
        let timer = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
        let reset = use_callback(move |()| {
            trigger.set(None);
            found.set(None);
            active_index.set(0);
        });
        let can_search = !options.disabled && options.search_folder.is_some();
        let textarea = options.textarea.clone();
        let follow_field = use_callback(move |()| {
            let field = textarea.get().filter(|_| can_search);
            let next = field
                .and_then(|field| field.dyn_into::<HtmlTextAreaElement>().ok())
                .and_then(|field| {
                    let place = |place: Option<u32>| place.unwrap_or_default() as usize;
                    let start = place(field.selection_start().ok()?);
                    let end = place(field.selection_end().ok()?);
                    detect_description_mention_trigger(&field.value(), start, end)
                });
            if next.is_none() || *dismissed.peek() == next {
                if next.is_none() {
                    dismissed.set(None);
                }
                reset.call(());
            } else {
                dismissed.set(None);
                trigger.set(next);
            }
        });
        let query = trigger().map(|trigger| trigger.query);
        use_effect(use_reactive!(|query| {
            let query = query.filter(|query| !query.is_empty());
            *timer.borrow_mut() = query.and_then(|query| {
                Timeout::new(120, move || {
                    let entry = |path: &str| ProjectSearchEntry {
                        path: path.to_owned(),
                        kind: ProjectSearchEntryKind::File,
                        parent_path: None,
                    };
                    let paths = FILES.into_iter().filter(|path| path.contains(&query));
                    found.set(Some((query.clone(), paths.map(entry).collect())));
                    active_index.set(0);
                })
            });
        }));
        let is_empty_query = query.as_deref().is_none_or(str::is_empty);
        let is_loading = !is_empty_query && found().map(|(found_for, _)| found_for) != query;
        let items = found()
            .filter(|_| !is_empty_query)
            .map_or_else(Vec::new, |(_, items)| items);
        let menu_open = !options.disabled && trigger().is_some();
        page::use_escape(menu_open, move |event| {
            event.prevent_default();
            event.stop_propagation();
            dismissed.set(trigger());
            reset.call(());
        });
        let (value, onchange, textarea) =
            (options.value.clone(), options.onchange, options.textarea);
        let select_item = use_callback(move |entry: ProjectSearchEntry| {
            let Some(at) = trigger() else {
                return;
            };
            let replacement = format!("@{} ", entry.path);
            let end = extend_description_mention_range_for_trailing_space(
                &value,
                at.range_end,
                &replacement,
            );
            let next = replace_description_range(&value, at.range_start, end, &replacement);
            dismissed.set(None);
            onchange.call(next.text);
            reset.call(());
            let textarea = textarea.clone();
            page::next_frame(move || {
                let field = textarea.get();
                if let Some(field) =
                    field.and_then(|field| field.dyn_into::<HtmlTextAreaElement>().ok())
                {
                    page::focus(&field);
                    let cursor = u32::try_from(next.cursor).unwrap_or(u32::MAX);
                    let _ = field.set_selection_range(cursor, cursor);
                }
            });
        });
        let listed = items.clone();
        let handle_key = use_callback(move |event: KeyboardEvent| {
            if !menu_open {
                return;
            }
            let count = listed.len();
            let place = active_index();
            match event.key() {
                Key::ArrowDown if count > 0 => active_index.set((place + 1) % count),
                Key::ArrowUp if count > 0 => active_index.set((place + count - 1) % count),
                Key::ArrowDown | Key::ArrowUp => {}
                Key::Enter | Key::Tab => {
                    if let Some(entry) = listed.get(place) {
                        select_item.call(entry.clone());
                    }
                }
                _ => return,
            }
            event.prevent_default();
            page::stop(&event);
        });
        let helper_text = if trigger().is_some_and(|trigger| trigger.query.is_empty()) {
            t!("Type to search files and folders.")
        } else if is_loading {
            t!("Searching files and folders...")
        } else {
            t!("No matching files or folders.")
        };
        DescriptionMentions {
            menu_open,
            items,
            is_loading,
            helper_text,
            active_index: active_index(),
            follow_field,
            handle_key,
            set_active_index: use_callback(move |place| active_index.set(place)),
            select_item,
            reset,
        }
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        let about = t!("About {label}", label = label);
        let text = text.to_owned();
        rsx! {
            Tooltip {
                label: text,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        "aria-label": "{about}",
                        class: "flex flex-shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                        ..tip,
                        Icon { icon: INFO, size: 13.0 }
                    }
                },
            }
        }
    }
}
