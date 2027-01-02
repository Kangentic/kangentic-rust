use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    GitBranchChoice, GitResolveRefFailure, GitResolveRefResult, GitResolveRefResultOkKind,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::pill::Pill;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PreferRight, use_popover_position,
};
use kangentic_ui_common::page::{self, ElementRef, use_element_ref, use_escape, use_outside_press};
use kangentic_ui_hooks::git::use_base_ref_kind::{BaseRefs, short_ref_label, use_base_ref_kind};
use kangentic_ui_hooks::git::use_branch_settings::BranchSettingsPage;
use kangentic_ui_hooks::ipc_error::{describe_ipc_error, ipc_error_class_name, rejection_message};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, CORNER_DOWN_LEFT, GIT_BRANCH, LOADER_CIRCLE, SEARCH};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::app::use_dialog_pieces;
use crate::rich_text::{text_inside, without_tags};

/// What the menu hangs from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BranchPickerVariant {
    /// A small pill, in the Command Terminal's header.
    #[default]
    Chip,
    /// A field as wide as its place, in the settings.
    Input,
    /// A part of the Branch field of a task's form.
    Segment,
    /// A small chip in a dialog's subtitle. It lists only branches the remote has, where a pull request can go.
    Subtitle,
}

/// What git says of a typed tag or commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypedRefState {
    Checking,
    Failed {
        reason: GitResolveRefFailure,
        error: String,
    },
}

/// A typed tag or commit, with how far git is with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedRefCheck {
    /// The text it was asked for. For any other text the check says nothing.
    pub query: String,
    pub state: TypedRefState,
}

/// Why a typed base cannot be taken.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RefFailure {
    text: String,
    /// In git's own words.
    is_from_git: bool,
}

impl RefFailure {
    fn of(reason: GitResolveRefFailure, error: &str) -> Self {
        let text = match reason {
            GitResolveRefFailure::Empty => t!("Type a branch, tag or commit"),
            GitResolveRefFailure::OptionShaped => {
                t!("Starts with a dash, so git would read it as an option")
            }
            GitResolveRefFailure::NotARepo => t!("This project is not a git repository"),
            GitResolveRefFailure::NotABase => t!("Not a branch, tag or commit SHA"),
            GitResolveRefFailure::Git => error.to_owned(),
        };
        Self {
            text,
            is_from_git: reason == GitResolveRefFailure::Git,
        }
    }
}

/// What the open menu knows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BranchSearch {
    /// As it was typed.
    pub query: String,
    /// While the menu waits for its own list, the one of the last time it was open.
    pub branches: Rc<Vec<GitBranchChoice>>,
    /// Why there is no list: git refused the folder.
    pub list_failure: Option<String>,
    pub is_loading: bool,
    pub accepts_typed_ref: bool,
    pub check: Option<TypedRefCheck>,
}

impl BranchSearch {
    fn typed(&self) -> &str {
        js::trim(&self.query)
    }

    /// Whether a listed branch has exactly the typed name.
    fn is_listed(&self) -> bool {
        self.branches
            .iter()
            .any(|branch| branch.name == self.typed())
    }

    /// The check of the text that stands there now.
    fn state(&self) -> Option<&TypedRefState> {
        let check = self.check.as_ref()?;
        (check.query == self.typed()).then_some(&check.state)
    }

    fn is_checking(&self) -> bool {
        self.state() == Some(&TypedRefState::Checking)
    }

    fn failure(&self) -> Option<RefFailure> {
        match self.state()? {
            TypedRefState::Checking => None,
            TypedRefState::Failed { reason, error } => Some(RefFailure::of(*reason, error)),
        }
    }

    /// Whether the typed text is offered as a base of its own.
    fn offers_typed(&self) -> bool {
        self.accepts_typed_ref && !self.typed().is_empty() && !self.is_listed() && !self.is_loading
    }

    fn shown(&self) -> Vec<GitBranchChoice> {
        if self.typed().is_empty() {
            return self.branches.to_vec();
        }
        let query = self.query.to_lowercase();
        let branches = self.branches.iter();
        let shown = branches.filter(|branch| branch.name.to_lowercase().contains(&query));
        shown.cloned().collect()
    }
}

/// A list of branches, with the opening of the menu it was asked for.
#[derive(Debug, Clone, PartialEq)]
struct Listed {
    opening: u32,
    branches: Rc<Vec<GitBranchChoice>>,
    failure: Option<String>,
}

/// What an opening of the menu starts over. A drawing changes it, so it is no signal.
struct Opening {
    was_open: Cell<bool>,
    number: Cell<u32>,
    query: RefCell<String>,
    /// Goes up when an answer about a typed base is no longer wanted.
    check: Cell<u32>,
}

impl Opening {
    fn forget_check(&self) -> u32 {
        self.check.set(self.check.get() + 1);
        self.check.get()
    }
}

/// Picks a branch of a project, and with `accepts_typed_ref` also a tag or a commit. The root gives the
/// [`BranchSettingsPage`] and the [`BaseRefs`] it asks.
#[component]
pub fn BranchPicker(
    /// Empty for the default branch.
    #[props(into)]
    value: String,
    #[props(into)] default_branch: String,
    onchange: EventHandler<String>,
    #[props(default)] variant: BranchPickerVariant,
    #[props(into, default)] class: String,
    /// Whether the menu is open, when the screen around it decides that.
    open: Option<bool>,
    onopenchange: Option<EventHandler<bool>>,
    /// Draws only the menu, which hangs from `anchor`.
    #[props(default)]
    hide_trigger: bool,
    /// What the menu hangs from instead of the button.
    anchor: Option<ElementRef>,
    /// The project whose branches are listed. `None` is the open one.
    project_id: Option<String>,
    /// Only a task's base can be a tag or a commit.
    #[props(default)]
    accepts_typed_ref: bool,
) -> Element {
    let branches = use_context::<BranchSettingsPage>().branches;
    let base_refs = use_context::<BaseRefs>();
    let elsewhere = use_dialog_pieces();
    let mut own_open = use_signal(|| false);
    let is_open = open.unwrap_or_else(&*own_open);
    let set_open = use_callback(move |next: bool| {
        if open.is_none() {
            own_open.set(next);
        }
        if let Some(onopenchange) = onopenchange {
            onopenchange.call(next);
        }
    });

    let mut listed = use_signal(|| None::<Listed>);
    let mut check = use_signal(|| None::<TypedRefCheck>);
    let redraw = use_hook(schedule_update);
    let opening = use_hook(|| {
        Rc::new(Opening {
            was_open: Cell::new(is_open),
            number: Cell::new(0),
            query: RefCell::default(),
            check: Cell::new(0),
        })
    });
    if opening.was_open.replace(is_open) != is_open && is_open {
        opening.query.take();
        opening.number.set(opening.number.get() + 1);
    }
    let number = opening.number.get();

    let (container, dropdown, search_input) =
        (use_element_ref(), use_element_ref(), use_element_ref());
    let anchor = anchor.unwrap_or_else(|| container.clone());
    let options = PopoverOptions {
        prefer_right: PreferRight::No,
        match_trigger_width: variant == BranchPickerVariant::Input,
        ..PopoverOptions::FIXED
    };
    use_popover_position(&anchor, &dropdown, is_open, options);

    use_effect_on((is_open, number, project_id.clone(), variant), {
        let search_input = search_input.clone();
        move |(is_open, number, project_id, variant)| {
            if !is_open {
                return None;
            }
            let (opening, only_remote) = (*number, *variant == BranchPickerVariant::Subtitle);
            let life = Life::default();
            let answer = branches.fetch(project_id.as_deref());
            let asked = life.clone();
            spawn(async move {
                let (mut branches, failure) = match answer.await {
                    Ok(branches) => (branches, None),
                    // Only a refusal shows in place of the list: what git said, or why git never ran.
                    Err(error) => {
                        let is_refusal =
                            ipc_error_class_name(&error).as_deref() == Some("RefusalError");
                        (
                            Vec::new(),
                            is_refusal.then(|| describe_ipc_error(&error, None)),
                        )
                    }
                };
                if only_remote {
                    branches.retain(|branch| !branch.local);
                }
                if !asked.is_over() {
                    listed.set(Some(Listed {
                        opening,
                        branches: Rc::new(branches),
                        failure,
                    }));
                }
            });
            page::next_frame(move || {
                if let Some(input) = search_input.get() {
                    page::focus(&input);
                }
            });
            Some(life.end_on_drop())
        }
    });

    use_outside_press(is_open, [&anchor, &dropdown], move || set_open.call(false));
    use_escape(is_open, move |event| {
        event.stop_propagation();
        set_open.call(false);
    });
    use_effect_on(is_open, {
        let opening = Rc::clone(&opening);
        move |is_open| {
            if !is_open {
                opening.forget_check();
            }
        }
    });
    use_drop({
        let opening = Rc::clone(&opening);
        move || {
            opening.forget_check();
        }
    });

    let shown_branch = [&value, &default_branch]
        .into_iter()
        .find(|name| !name.is_empty());
    let shown_branch = shown_branch.map_or("main", String::as_str).to_owned();
    let search = {
        let listed = listed.read();
        BranchSearch {
            query: opening.query.borrow().clone(),
            branches: listed
                .as_ref()
                .map(|listed| Rc::clone(&listed.branches))
                .unwrap_or_default(),
            list_failure: listed.as_ref().and_then(|listed| listed.failure.clone()),
            is_loading: is_open && listed.as_ref().map(|listed| listed.opening) != Some(number),
            accepts_typed_ref,
            check: check(),
        }
    };

    let pick = move |branch: String| {
        // The default is no choice of its own, except in the settings, which name it.
        let is_default = variant != BranchPickerVariant::Input && branch == default_branch;
        onchange.call(if is_default { String::new() } else { branch });
        set_open.call(false);
    };
    let take_typed = use_callback({
        // A base that is checked is picked with the default branch of now, even when that changes meanwhile.
        let pick = pick.clone();
        let (search, project_id) = (search.clone(), project_id.clone());
        let opening = Rc::clone(&opening);
        move |()| {
            if !search.offers_typed() || search.is_checking() {
                return;
            }
            let typed = search.typed().to_owned();
            let asked = opening.forget_check();
            check.set(Some(TypedRefCheck {
                query: typed.clone(),
                state: TypedRefState::Checking,
            }));
            // Only here a tag that is on origin alone may be fetched, as the start of the task would.
            let answer = base_refs.resolve(&typed, project_id.as_deref(), true);
            let (opening, pick) = (Rc::clone(&opening), pick.clone());
            spawn(async move {
                let answer = answer.await;
                if opening.check.get() != asked {
                    return;
                }
                let (reason, error) = match answer {
                    Ok(GitResolveRefResult::Ok { .. }) => {
                        check.set(None);
                        pick(typed);
                        return;
                    }
                    Ok(GitResolveRefResult::Failed { reason, error, .. }) => (reason, error),
                    Err(error) => (
                        GitResolveRefFailure::Git,
                        rejection_message(&error).to_owned(),
                    ),
                };
                check.set(Some(TypedRefCheck {
                    query: typed,
                    state: TypedRefState::Failed { reason, error },
                }));
            });
        }
    });

    let pick = use_callback(pick);

    let names_base = accepts_typed_ref && !js::trim(&value).is_empty();
    let base_ref = use_base_ref_kind(&value, project_id.as_deref(), names_base);
    let toggle = move |_| set_open.call(!is_open);

    let trigger = match variant {
        BranchPickerVariant::Chip => rsx! {
            Pill {
                onclick: toggle,
                class: if is_open { "border transition-colors border-accent text-accent-fg bg-accent/10" } else { "border transition-colors border-edge-input text-fg-muted hover:text-fg-secondary hover:border-fg-faint" },
                "data-testid": "branch-picker-chip",
                Icon { icon: GIT_BRANCH, size: 16.0 }
                {shown_branch.clone()}
            }
        },
        BranchPickerVariant::Input => rsx! {
            button {
                r#type: "button",
                onclick: toggle,
                class: "w-full flex items-center gap-2 px-3 py-2 text-sm text-fg border border-edge-input rounded bg-surface-control hover:border-fg-faint transition-colors {class}",
                "data-testid": "branch-picker-input",
                Icon { icon: GIT_BRANCH, size: 14.0, class: "text-fg-faint flex-shrink-0" }
                span { class: "flex-1 text-left truncate", {shown_branch.clone()} }
                Icon {
                    icon: CHEVRON_DOWN,
                    size: 14.0,
                    class: if is_open { "text-fg-faint flex-shrink-0 transition-transform rotate-180" } else { "text-fg-faint flex-shrink-0 transition-transform" },
                }
            }
        },
        BranchPickerVariant::Segment => {
            let kind = base_ref
                .as_ref()
                .map_or(GitResolveRefResultOkKind::Branch, |base| base.kind);
            let sha = base_ref.map(|base| base.sha).unwrap_or_default();
            let tip = match kind {
                GitResolveRefResultOkKind::Commit => {
                    t!("Base commit: {baseCommitSha}", baseCommitSha = sha)
                }
                GitResolveRefResultOkKind::Tag => {
                    t!("Base tag: {displayBranch}", displayBranch = &shown_branch)
                }
                GitResolveRefResultOkKind::Branch => {
                    t!(
                        "Base branch: {displayBranch}",
                        displayBranch = &shown_branch
                    )
                }
            };
            let label = short_ref_label(&shown_branch, Some(kind)).to_owned();
            let draw = move |tip: Vec<Attribute>| {
                rsx! {
                    button {
                        r#type: "button",
                        onclick: toggle,
                        class: if is_open { "flex w-full max-w-[170px] shrink-0 cursor-pointer items-center gap-1.5 bg-surface-control/40 px-3 text-xs transition-colors hover:bg-surface-hover focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent text-accent-fg" } else { "flex w-full max-w-[170px] shrink-0 cursor-pointer items-center gap-1.5 bg-surface-control/40 px-3 text-xs transition-colors hover:bg-surface-hover focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent text-fg-secondary" },
                        "data-testid": "branch-picker-chip",
                        "data-base-kind": kind.as_str(),
                        ..tip,
                        {elsewhere.base_kind_icon(kind, 14.0, true)}
                        span {
                            class: if kind == GitResolveRefResultOkKind::Commit { "truncate font-mono" } else { "truncate" },
                            {label.clone()}
                        }
                        Icon {
                            icon: CHEVRON_DOWN,
                            size: 12.0,
                            class: if is_open { "shrink-0 text-fg-faint transition-transform rotate-180" } else { "shrink-0 text-fg-faint transition-transform" },
                        }
                    }
                }
            };
            rsx! {
                Tooltip { label: tip, enabled: !is_open, draw }
            }
        }
        BranchPickerVariant::Subtitle => rsx! {
            button {
                r#type: "button",
                onclick: toggle,
                class: if is_open { "inline-flex h-5 max-w-[200px] shrink-0 cursor-pointer items-center gap-1 rounded-[5px] border px-1.5 text-xs transition-colors border-accent bg-accent/10 text-accent-fg" } else { "inline-flex h-5 max-w-[200px] shrink-0 cursor-pointer items-center gap-1 rounded-[5px] border px-1.5 text-xs transition-colors border-edge/50 bg-surface-hover/30 text-fg-secondary hover:border-edge hover:bg-surface-hover hover:text-fg" },
                "data-testid": "branch-picker-chip",
                Icon { icon: GIT_BRANCH, size: 11.0, class: "shrink-0" }
                span { class: "truncate", {shown_branch.clone()} }
                Icon { icon: CHEVRON_DOWN, size: 11.0, class: "shrink-0 text-fg-faint" }
            }
        },
    };
    let wrapper = match variant {
        _ if hide_trigger => "contents",
        BranchPickerVariant::Segment => "flex shrink-0 min-w-0",
        BranchPickerVariant::Input => "relative w-full",
        BranchPickerVariant::Chip | BranchPickerVariant::Subtitle => "relative inline-block",
    };
    let is_listed = search.is_listed();
    let typed = search.typed().to_owned();
    rsx! {
        div { class: wrapper, onmounted: move |event| container.keep(&event),
            if !hide_trigger {
                {trigger}
            }
            OverlayPopover {
                open: is_open,
                popover: dropdown,
                portal: true,
                transform_origin: "top left",
                class: if variant == BranchPickerVariant::Input { "fixed z-[2147483646] flex flex-col max-h-[var(--popover-available-height,none)] bg-surface-raised border border-edge-input rounded-md shadow-xl overflow-hidden" } else { "fixed z-[2147483646] flex flex-col max-h-[var(--popover-available-height,none)] bg-surface-raised border border-edge-input rounded-md shadow-xl overflow-hidden w-64" },
                "data-testid": "branch-picker-dropdown",
                BranchMenu {
                    search,
                    current: shown_branch,
                    input: search_input,
                    onquery: move |query| {
                        opening.forget_check();
                        opening.query.replace(query);
                        redraw();
                    },
                    onkey: move |event: KeyboardEvent| {
                        if !accepts_typed_ref || event.key() != Key::Enter || event.is_composing() {
                            return;
                        }
                        event.prevent_default();
                        if is_listed {
                            pick.call(typed.clone());
                        } else {
                            take_typed.call(());
                        }
                    },
                    onpick: pick,
                    ontaketyped: take_typed,
                }
            }
        }
    }
}

/// What is in the menu of a [`BranchPicker`].
#[component]
pub fn BranchMenu(
    search: BranchSearch,
    /// The branch the picker shows.
    current: String,
    input: Option<ElementRef>,
    onquery: EventHandler<String>,
    onkey: EventHandler<KeyboardEvent>,
    onpick: EventHandler<String>,
    ontaketyped: EventHandler<()>,
) -> Element {
    let failure = search.failure();
    let is_checking = search.is_checking();
    let placeholder = if search.accepts_typed_ref {
        t!("Search, or type a tag or commit")
    } else {
        t!("Search branches...")
    };
    let shown = search.shown();
    let list_failure = search
        .list_failure
        .clone()
        .filter(|failure| !failure.is_empty());
    let list = if search.is_loading {
        rsx! {
            div { class: "flex items-center justify-center gap-2 py-4 text-xs text-fg-faint",
                Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                {t!("Loading branches...")}
            }
        }
    } else if let Some(failure) = list_failure.filter(|_| search.branches.is_empty()) {
        rsx! {
            p {
                role: "alert",
                class: "px-3 py-2 text-xs leading-snug text-danger font-mono whitespace-pre-wrap break-words select-text",
                "data-testid": "branch-picker-list-error",
                {failure}
            }
        }
    } else if shown.is_empty() {
        rsx! {
            div { class: "py-4 text-center text-xs text-fg-faint",
                if search.branches.is_empty() {
                    {t!("No branches found")}
                } else {
                    {without_tags(&t!("No branches match \"{query}\"", query = &search.query))}
                }
            }
        }
    } else {
        rsx! {
            for branch in shown {
                button {
                    key: "{branch.name}",
                    r#type: "button",
                    onclick: {
                        let name = branch.name.clone();
                        move |_| onpick.call(name.clone())
                    },
                    class: if branch.name == current { "w-full text-left px-3 py-1.5 text-xs flex items-center gap-2 transition-colors text-accent-fg bg-accent/10" } else { "w-full text-left px-3 py-1.5 text-xs flex items-center gap-2 transition-colors text-fg-tertiary hover:bg-surface-hover hover:text-fg" },
                    Icon { icon: GIT_BRANCH, size: 12.0, class: "flex-shrink-0" }
                    span { class: "min-w-0 truncate", {branch.name.clone()} }
                    if branch.local {
                        span {
                            class: "ml-auto shrink-0 rounded-sm border border-edge-input px-1 text-[11px] leading-[15px] text-fg-muted",
                            "data-testid": "branch-picker-local",
                            {t!("local", context: "a branch only this machine has")}
                        }
                    }
                }
            }
        }
    };
    let typed_class = if is_checking {
        "flex w-full shrink-0 items-center gap-2 border-t border-edge px-3 py-2 text-left text-xs transition-colors text-fg-muted"
    } else if failure.is_some() {
        "flex w-full shrink-0 items-center gap-2 border-t border-edge px-3 py-2 text-left text-xs transition-colors text-fg-tertiary hover:bg-surface-hover hover:text-fg"
    } else {
        "flex w-full shrink-0 items-center gap-2 border-t border-edge px-3 py-2 text-left text-xs transition-colors bg-surface-hover text-fg"
    };
    let typed = search.typed();
    let typed_text = if is_checking {
        t!("Checking <0>{trimmedQuery}</0>...", trimmedQuery = typed)
    } else {
        t!("Use <0>{trimmedQuery}</0>", trimmedQuery = typed)
    };
    rsx! {
        div { class: "p-2 border-b border-edge shrink-0",
            div { class: "relative",
                Icon {
                    icon: SEARCH,
                    size: 12.0,
                    class: "absolute left-2 top-1/2 -translate-y-1/2 text-fg-disabled",
                }
                input {
                    onmounted: move |event| {
                        if let Some(input) = &input {
                            input.keep(&event);
                        }
                    },
                    r#type: "text",
                    value: search.query.clone(),
                    oninput: move |event| onquery.call(event.value()),
                    onkeydown: move |event| onkey.call(event),
                    placeholder,
                    "aria-invalid": failure.is_some().then_some("true"),
                    class: if failure.is_some() { "w-full bg-surface/50 border rounded text-xs text-fg-tertiary placeholder-fg-muted pl-7 pr-2 py-1.5 outline-none border-danger" } else { "w-full bg-surface/50 border rounded text-xs text-fg-tertiary placeholder-fg-muted pl-7 pr-2 py-1.5 outline-none border-edge/50 focus:border-edge-input" },
                    "data-testid": "branch-picker-search",
                }
            }
            if let Some(failure) = &failure {
                p {
                    role: "alert",
                    class: if failure.is_from_git { "mt-1.5 px-0.5 text-xs leading-snug text-danger break-words select-text font-mono" } else { "mt-1.5 px-0.5 text-xs leading-snug text-danger break-words select-text" },
                    "data-testid": "branch-picker-ref-error",
                    {failure.text.clone()}
                }
            }
        }
        div { class: "max-h-[200px] min-h-0 overflow-y-auto py-1", {list} }
        if search.offers_typed() {
            button {
                r#type: "button",
                onclick: move |_| ontaketyped.call(()),
                disabled: is_checking,
                class: typed_class,
                "data-testid": "branch-picker-use-typed",
                if is_checking {
                    Icon { icon: LOADER_CIRCLE, size: 12.0, class: "shrink-0 animate-spin" }
                } else {
                    Icon { icon: CORNER_DOWN_LEFT, size: 12.0, class: "shrink-0" }
                }
                span { class: "min-w-0 truncate",
                    for piece in pieces(&typed_text) {
                        match piece {
                            Piece::Text(text) => rsx! {
                                {text}
                            },
                            Piece::Element { inside, .. } => rsx! {
                                span { class: "font-mono", {text_inside(inside)} }
                            },
                        }
                    }
                }
                if !is_checking {
                    span { class: "ml-auto shrink-0 rounded-sm border border-edge-input bg-surface-raised px-1 text-[11px] leading-[15px] text-fg-muted",
                        {t!("Enter")}
                    }
                }
            }
        }
    }
}
