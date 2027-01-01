//! Stand-ins for what crates that are not here yet draw and do, as `fixtures/stand-ins/parts.tsx` has them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexSet;
use kangentic_shared_types::{
    AgentCommand, AgentCommandSource, BrowserCrashKind, Number, PastedImageCapability,
};
use kangentic_ui_command_bar::elsewhere::{
    CommandPalette, CommandTerminalBrowserPane, CommandTerminalChanges, CommandTerminalCheckout,
    CommandTerminalGit, CommandTerminalOthers, CommandTerminalShell, HeaderParts, HeaderPill,
    PaneTerminal, SplitResize, TerminalHandle, TerminalOptions, TerminalRefit, UsedTerminal,
};
use kangentic_ui_common::badges::icon_badge::IconBadgeKind;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_stores_board::sessions::{CommandTerminalTone, PaneViewMode};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::registration::Registration;
use kangentic_ui_utils_text::terminal::terminal_find::{
    FindDirection, FindResults, TerminalBufferReach, TerminalFind,
};
use kangentic_ui_utils_text::terminal::terminal_find_registry::TerminalFindRegistry;
use serde_json::{Value, json};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;
use web_sys::HtmlElement;

use super::{Outside, plain};

/// Whether a terminal that arrives may take the keyboard.
pub type MayFocus = Rc<dyn Fn(&str, Option<&HtmlElement>) -> bool>;

pub struct StandIns {
    pub outside: Rc<dyn Outside>,
    pub find_bars: TerminalFindRegistry,
    /// The buttons of a header to put into its menu, as if they had no room.
    pub overflow: Rc<RefCell<Vec<String>>>,
    pub may_focus: MayFocus,
    /// How many Browser panes there were.
    panes: Rc<Cell<u32>>,
}

impl StandIns {
    pub fn new(
        outside: Rc<dyn Outside>,
        find_bars: TerminalFindRegistry,
        may_focus: MayFocus,
    ) -> Self {
        Self {
            outside,
            find_bars,
            overflow: Rc::default(),
            may_focus,
            panes: Rc::default(),
        }
    }
}

/// Without what has no value.
fn given(value: Value) -> Value {
    match value {
        Value::Object(members) => {
            let members = members.into_iter().filter(|(_, member)| !member.is_null());
            members.map(|(key, member)| (key, given(member))).collect()
        }
        Value::Array(items) => items.into_iter().map(given).collect(),
        other => other,
    }
}

/// An `other-part` with its name and what it was given.
fn part(of: &'static str, with: Value, onclick: Option<Callback<()>>) -> Element {
    let with = plain(given(with)).to_string();
    rsx! {
        Part { of, with, onclick }
    }
}

#[component]
fn Part(of: &'static str, with: String, onclick: Option<Callback<()>>) -> Element {
    let click = move |_| {
        if let Some(onclick) = onclick {
            onclick.call(());
        }
    };
    rsx! {
        other-part { "data-testid": of, "given": with, onclick: click }
    }
}

/// How many Browser panes there were. Two are the same when they are one count.
#[derive(Clone)]
struct Panes(Rc<Cell<u32>>);

impl PartialEq for Panes {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Says which one it is: one that was taken away and drawn again has lost its page, and has another number.
#[component]
fn Pane(with: Value, panes: Panes) -> Element {
    let pane = use_hook(|| {
        panes.0.set(panes.0.get() + 1);
        panes.0.get()
    });
    let mut with = with;
    with["pane"] = pane.into();
    part("BrowserPane", with, None)
}

/// Two are the same when they are one registry of one app.
#[derive(Clone)]
struct FindBars(TerminalFindRegistry);

impl PartialEq for FindBars {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Its button in the header opens and closes it.
#[component]
fn FindBar(session_id: String, bars: FindBars) -> Element {
    let open = use_signal(|| false);
    let screens = use_hook(Screens::here);
    use_effect_on(session_id.clone(), {
        let bars = bars.clone();
        move |session_id| {
            let screens = screens.clone();
            let registered = bars.0.register(session_id, move || {
                let _here = screens.enter();
                let mut open = open;
                open.toggle();
            });
            Subscription::new(move || drop(registered))
        }
    });
    use_effect_on((session_id.clone(), open()), move |(session_id, open)| {
        bars.0.set_open(session_id, *open);
    });
    if !open() {
        return VNode::empty();
    }
    part("TerminalFindBar", json!({ "sessionId": session_id }), None)
}

/// A text field that takes the keyboard as a terminal does, and a link in it. It writes down what is asked of it.
struct StandInTerminal {
    outside: Rc<dyn Outside>,
    latest: Rc<RefCell<TerminalOptions>>,
    field: RefCell<Option<HtmlElement>>,
    suppressed: Cell<Option<bool>>,
}

impl StandInTerminal {
    fn say(&self, what: &str, value: Option<Value>) {
        let session_id = self.latest.borrow().session_id.clone();
        let line = [json!("terminal"), json!(session_id), json!(what)];
        self.outside.note(line.into_iter().chain(value).collect());
    }

    fn build(&self, pane: &HtmlElement) {
        pane.set_inner_html(
            "<div class=\"xterm\"><textarea class=\"xterm-helper-textarea\" aria-label=\"Terminal input\">\
             </textarea><button data-testid=\"terminal-link\">Link</button></div>",
        );
        let find = |tag: &str| {
            let found = pane.query_selector(tag).ok()??;
            found.dyn_into::<HtmlElement>().ok()
        };
        self.field.replace(find("textarea"));
        let (latest, screens) = (Rc::clone(&self.latest), Screens::here());
        let click = Closure::<dyn FnMut()>::new(move || {
            let _here = screens.enter();
            let browser = latest.borrow().link_browser.clone();
            if let Some(browser) = browser {
                browser.open("https://example.com/docs");
            }
        });
        if let Some(link) = find("button") {
            link.set_onclick(Some(click.as_ref().unchecked_ref()));
        }
        click.forget();
    }
}

impl PaneTerminal for StandInTerminal {
    fn init(&self, pane: &HtmlElement) {
        let options = self.latest.borrow().clone();
        let images = options.paste_image_capability.map(|images| {
            json!({
                "extensions": images.pasted_image_native_extensions,
                "template": images.pasted_image_reference_template,
            })
        });
        let with = json!({
            "fontFamily": options.font_family,
            "fontSize": options.font_size,
            "lineHeight": options.line_height,
            "cursorStyle": options.cursor_style,
            "colors": options.colors,
            "shellName": options.shell_name,
            "hasBrowser": options.link_browser.is_some(),
            "images": images,
        });
        self.say("init", Some(given(with)));
        self.build(pane);
    }

    fn fit(&self) {
        self.say("fit", None);
    }

    fn flush_resize(&self) {
        self.say("flush", None);
    }

    fn focus(&self) {
        self.say("focus", None);
        if let Some(field) = &*self.field.borrow() {
            // Fails only for an element that is gone.
            let _ = field.focus();
        }
    }

    fn paste(&self, text: &str) -> bool {
        self.say("paste", Some(json!(text)));
        true
    }

    fn grid(&self) -> Option<(Number, Number)> {
        self.field.borrow().as_ref()?;
        Some((100.into(), 30.into()))
    }

    fn reload_scrollback(&self) {
        self.say("reload", None);
    }

    fn suppress_data(&self, suppress: bool) {
        if self.suppressed.replace(Some(suppress)) != Some(suppress) {
            self.say("suppress", Some(json!(suppress)));
        }
    }

    fn find(&self) -> Rc<dyn TerminalFind> {
        Rc::new(NoFind)
    }
}

struct NoFind;

impl TerminalFind for NoFind {
    fn find(&self, _: &str, _: FindDirection) {}
    fn clear(&self) {}
    fn focus_terminal(&self) {}

    fn read_reach(&self) -> TerminalBufferReach {
        TerminalBufferReach::default()
    }

    fn open_history(&self) -> LocalBoxFuture<'static, bool> {
        std::future::ready(false).boxed_local()
    }

    fn close_history(&self) {}

    fn on_results(&self, _: Box<dyn Fn(FindResults)>) -> Registration {
        Registration::new(|| {})
    }

    fn on_buffer_change(&self, _: Box<dyn Fn()>) -> Registration {
        Registration::new(|| {})
    }
}

fn checkout_shown(checkout: &CommandTerminalCheckout) -> Value {
    json!({
        "slot": checkout.slot,
        "projectId": checkout.project_id,
        "projectPath": checkout.project_path,
        "baseBranch": checkout.base_branch,
        "sessionId": checkout.session_id,
    })
}

impl CommandTerminalOthers for StandIns {
    fn command_terminal_summary_label(&self, count: usize, tone: CommandTerminalTone) -> String {
        let tone = json!(tone);
        format!("{count} terminals, {}", tone.as_str().unwrap_or_default())
    }

    fn send_prompt_to_command_terminal(&self, session_id: &str, prompt_id: &str) {
        self.outside
            .note(json!(["sends prompt", session_id, prompt_id]));
    }

    fn close_browser_for_task(&self, owner_key: &str, project_id: &str) {
        self.outside
            .note(json!(["closes browser", owner_key, project_id]));
    }

    fn write_to_session(&self, session_id: &str, data: &str) {
        drop(
            self.outside
                .call("sessions.write", vec![json!(session_id), json!(data)]),
        );
    }

    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        _: ArrivalFocusSite,
        element: Option<&HtmlElement>,
    ) -> bool {
        (self.may_focus)(session_id, element)
    }

    fn browser_badge_kind(&self, crash: Option<BrowserCrashKind>, driving: bool) -> IconBadgeKind {
        match crash {
            Some(_) => IconBadgeKind::Problems,
            None if driving => IconBadgeKind::Running,
            None => IconBadgeKind::Idle,
        }
    }

    /// Every folder has two changed files.
    fn use_git_actions(&self, checkout: Option<CommandTerminalCheckout>) -> CommandTerminalGit {
        let given = checkout.as_ref().map(checkout_shown);
        let has_folder = given.is_some();
        let menu = given.clone().unwrap_or_else(|| json!({}));
        CommandTerminalGit {
            changes_badge: has_folder.then_some(IconBadgeKind::Uncommitted),
            changes_facts: has_folder
                .then(|| TooltipRow {
                    label: "2 uncommitted files".to_owned(),
                    id: Some("uncommitted".to_owned()),
                    ..TooltipRow::default()
                })
                .into_iter()
                .collect(),
            menu_items: Draw::from(move |close| part("GitMenuItems", menu.clone(), Some(close))),
            dialogs: given.map(|given| part("GitDialogs", given, None)),
        }
    }

    fn use_header_pill_overflow(
        &self,
        _: &HeaderParts,
        pills: &[HeaderPill],
        frozen: bool,
    ) -> IndexSet<String> {
        let given: Vec<_> = pills
            .iter()
            .map(|pill| json!([pill.id, pill.priority]))
            .collect();
        let outside = Rc::clone(&self.outside);
        use_effect_on(json!(["pills", given, frozen]), move |line| {
            outside.note(line.clone());
        });
        let hidden = self.overflow.borrow().clone();
        let is_there = |id: &String| pills.iter().any(|pill| pill.id == *id);
        hidden.into_iter().filter(is_there).collect()
    }

    /// Its edge stands where a percentage is no round number. A press starts the drag, and the next one ends it.
    fn use_task_split_resize(&self, owner_key: &str, _: &ElementRef) -> SplitResize {
        let mut is_resizing = use_signal(|| false);
        let (outside, owner_key) = (Rc::clone(&self.outside), owner_key.to_owned());
        SplitResize {
            ratio: 0.58,
            is_resizing: is_resizing(),
            onresizestart: use_callback(move |_| {
                outside.note(json!(["resizes", owner_key]));
                is_resizing.toggle();
            }),
        }
    }

    fn use_terminal(&self, options: TerminalOptions) -> UsedTerminal {
        let latest = use_hook(|| Rc::new(RefCell::new(options.clone())));
        latest.replace(options);
        let terminal = use_hook(|| {
            TerminalHandle::new(StandInTerminal {
                outside: Rc::clone(&self.outside),
                latest,
                field: RefCell::default(),
                suppressed: Cell::default(),
            })
        });
        UsedTerminal {
            terminal,
            made_with: 0,
        }
    }

    fn use_terminal_refit(&self, _: TerminalRefit) {}

    /// A click drops a file.
    fn use_file_drop_overlay(
        &self,
        session_id: &str,
        terminal: &TerminalHandle,
        shell_name: Option<String>,
        _: Option<PastedImageCapability>,
    ) -> Element {
        let terminal = terminal.clone();
        let drops = use_callback(move |()| {
            if terminal.paste("/drop/a.png") {
                terminal.focus();
            }
        });
        let with = json!({ "sessionId": session_id, "shellName": shell_name });
        part("FileDropOverlay", with, Some(drops))
    }

    fn terminal_find_bar(&self, _: &TerminalHandle, session_id: &str, _: &ElementRef) -> Element {
        let bars = FindBars(self.find_bars.clone());
        rsx! {
            FindBar { session_id, bars }
        }
    }

    /// A click on the first part picks a command. The part beside it closes the list.
    fn command_palette(&self, palette: CommandPalette) -> Element {
        let CommandPalette {
            cwd,
            onselect,
            onclose,
            ..
        } = palette;
        let pick = Callback::new(move |()| {
            onselect.call(AgentCommand {
                name: "review".to_owned(),
                display_name: "/review".to_owned(),
                description: "Reads the changes".to_owned(),
                argument_hint: String::new(),
                source: AgentCommandSource::Command,
            });
        });
        rsx! {
            {part("CommandPalettePopover", json!({ "cwd": cwd }), Some(pick))}
            {part("CommandPalettePopoverClose", json!({}), Some(onclose))}
        }
    }

    fn changes_panel(&self, panel: CommandTerminalChanges) -> Element {
        let mut with = checkout_shown(&panel.checkout);
        with["entityId"] = json!(panel.entity_id);
        part("ChangesPanel", with, None)
    }

    /// A click does what the panel's own button does.
    fn shell_pane(&self, pane: CommandTerminalShell) -> Element {
        let with = json!({
            "sessionId": pane.session_id,
            "panelMode": pane.mode,
            "popOutParams": pane.pop_out_params,
        });
        let (is_expanded, onexpand, oncollapse) = (
            pane.mode == PaneViewMode::Expanded,
            pane.onexpand,
            pane.oncollapse,
        );
        let toggle = Callback::new(move |()| {
            if is_expanded {
                oncollapse.call(());
            } else {
                onexpand.call(());
            }
        });
        part("ShellPane", with, Some(toggle))
    }

    fn browser_pane(&self, pane: CommandTerminalBrowserPane) -> Element {
        let with = json!({
            "sessionId": pane.session_id,
            "taskId": pane.owner_key,
            "cwd": pane.cwd,
            "projectId": pane.project_id,
            "visibility": pane.visibility,
        });
        let panes = Panes(Rc::clone(&self.panes));
        rsx! {
            Pane { with, panes }
        }
    }

    fn context_bar(&self, session_id: &str, agent_fallback: Option<&str>) -> Element {
        let with = json!({ "sessionId": session_id, "agentFallback": agent_fallback });
        part("ContextBar", with, None)
    }
}
