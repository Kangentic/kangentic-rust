//! What other crates draw and do for the Command Terminal. Each is ported by a task that had not landed when this
//! crate was written, and `open` in `Cargo.toml` names them.

use std::cell::Cell;
use std::ops::Deref;
use std::ptr;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_shared_types::{
    AgentCommand, BrowserCrashKind, BrowserPaneVisibility, Number, OrUnknown,
    PastedImageCapability, PopOutTaskParams, TerminalColorOverrides, TerminalCursorStyle,
};
use kangentic_ui_common::badges::icon_badge::IconBadgeKind;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_common::overlays::tooltip::TooltipRow;
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::sessions::{CommandTerminalTone, PaneViewMode};
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::ArrivalFocusSite;
use kangentic_ui_utils_text::terminal::terminal_find::TerminalFind;
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;
use web_sys::HtmlElement;

/// The folder a terminal works in, as `useGitActions` wants it. It has no task and no worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTerminalCheckout {
    pub slot: String,
    pub project_id: Option<String>,
    pub project_path: String,
    pub base_branch: String,
    pub session_id: Option<String>,
}

/// What a window shows of the git state of its folder: `useGitActions` with no pull request to fix.
#[derive(Clone)]
pub struct CommandTerminalGit {
    /// `changesBadgeKind(0, false, git.state)`
    pub changes_badge: Option<IconBadgeKind>,
    /// `useChangesFacts(0, false, git.state)`
    pub changes_facts: Vec<TooltipRow>,
    /// `GitMenuItems`, given what closes the menu.
    pub menu_items: Draw<Callback<()>>,
    /// The dialog that is open.
    pub dialogs: Option<Element>,
}

/// The parts of a window's header that `useHeaderPillOverflow` measures.
#[derive(Clone, PartialEq)]
pub struct HeaderParts {
    pub header: ElementRef,
    pub leading: ElementRef,
    pub trailing: ElementRef,
    pub title: ElementRef,
    /// What stands behind the title.
    pub title_suffix: ElementRef,
    /// Holds the buttons, each with its id in `data-pill-id`.
    pub pills: ElementRef,
}

/// A button of the header. The one with the lowest priority goes into the menu first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderPill {
    pub id: String,
    pub priority: i32,
    /// The name on a shortcut's button. Its width changes with it while the id stays, so another name has to be
    /// measured again. `None` for the others: the original measures no button again for another branch name.
    pub label: Option<String>,
}

/// The properties of a `CommandPalettePopover`.
#[derive(Clone, PartialEq)]
pub struct CommandPalette {
    pub trigger: ElementRef,
    pub cwd: Option<String>,
    pub onselect: Callback<AgentCommand>,
    pub onclose: Callback<()>,
}

/// What `useTaskSplitResize` gives: where the edge between the terminal and the pane beside it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitResize {
    /// The terminal's part of the width.
    pub ratio: f64,
    pub is_resizing: bool,
    pub onresizestart: Callback<MouseEvent>,
}

/// The properties of the `ChangesPanel` beside a terminal. The checkout is its `gitTarget`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTerminalChanges {
    pub entity_id: String,
    pub checkout: CommandTerminalCheckout,
}

/// The properties of a `ShellPane`.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandTerminalShell {
    pub session_id: String,
    pub mode: PaneViewMode,
    pub onexpand: Callback<()>,
    pub oncollapse: Callback<()>,
    pub pop_out_params: Option<PopOutTaskParams>,
}

/// The properties of a `BrowserPane`.
///
/// Its page is lost when its element is taken away or moved, so give one component whose outer element never
/// changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTerminalBrowserPane {
    pub session_id: String,
    /// The owner of the browser. It is a slot of a project, and no task.
    pub owner_key: String,
    pub cwd: String,
    pub project_id: String,
    pub visibility: BrowserPaneVisibility,
}

/// The terminal of one pane, as far as the pane drives it: what `useTerminal` gives back.
///
/// It is there from the first drawing on, and does nothing before [`init`](Self::init).
pub trait PaneTerminal {
    /// `initTerminal`: builds the terminal in this element. It is called again when the terminal has to be another
    /// one, see [`UsedTerminal::made_with`].
    fn init(&self, pane: &HtmlElement);
    fn fit(&self);
    /// Sends a new size to the session at once, and not after the usual wait.
    fn flush_resize(&self);
    fn focus(&self);
    /// Whether the terminal took the text.
    fn paste(&self, text: &str) -> bool;
    /// `getDimensions`: the columns and the rows.
    fn grid(&self) -> Option<(Number, Number)>;
    /// Shows again what the session printed.
    fn reload_scrollback(&self);
    /// `suppressDataRef`: whether what the session prints is thrown away, because its agent has not started.
    fn suppress_data(&self, suppress: bool);
    fn find(&self) -> Rc<dyn TerminalFind>;
}

/// A [`PaneTerminal`] to hand around. A clone is the same terminal.
#[derive(Clone)]
pub struct TerminalHandle(Rc<dyn PaneTerminal>);

impl TerminalHandle {
    pub fn new(terminal: impl PaneTerminal + 'static) -> Self {
        Self(Rc::new(terminal))
    }
}

impl PartialEq for TerminalHandle {
    fn eq(&self, other: &Self) -> bool {
        ptr::addr_eq(Rc::as_ptr(&self.0), Rc::as_ptr(&other.0))
    }
}

impl Deref for TerminalHandle {
    type Target = dyn PaneTerminal;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

/// Whether a terminal that arrives may take the keyboard: `mayTakeArrivalFocus` for one session.
pub type MayTakeArrivalFocus = Rc<dyn Fn(ArrivalFocusSite, Option<&HtmlElement>) -> bool>;

/// What a pane asks of its terminal: `UseTerminalOptions`.
#[derive(Clone)]
pub struct TerminalOptions {
    pub session_id: String,
    pub font_family: String,
    pub font_size: Number,
    pub line_height: Option<Number>,
    pub cursor_style: OrUnknown<TerminalCursorStyle>,
    pub colors: TerminalColorOverrides,
    pub shell_name: Option<String>,
    pub paste_image_capability: Option<PastedImageCapability>,
    pub may_take_arrival_focus: MayTakeArrivalFocus,
    pub link_browser: Option<Rc<dyn TerminalLinkBrowser>>,
}

/// What `useTerminal` gives a pane.
pub struct UsedTerminal {
    /// The same one for as long as the component lives.
    pub terminal: TerminalHandle,
    /// Another number when the terminal has to be built anew: `initTerminal` is another function then.
    pub made_with: u64,
}

/// `TerminalRefitOptions`, with `immediatePanelResize`.
#[derive(Clone)]
pub struct TerminalRefit {
    pub pane: Option<HtmlElement>,
    pub is_initialized: Rc<Cell<bool>>,
    pub terminal: TerminalHandle,
}

/// The components, hooks and functions of other crates. One named `use_` is a hook. The others that give an
/// `Element` draw a component of their own and call no hook themselves.
pub trait CommandTerminalOthers {
    /// `commandTerminalSummaryLabel`: how many terminals run, and whether one works or waits.
    fn command_terminal_summary_label(&self, count: usize, tone: CommandTerminalTone) -> String;
    /// `usePromptSender().toCommandTerminal`. It tells of a failure itself.
    fn send_prompt_to_command_terminal(&self, session_id: &str, prompt_id: &str);
    /// `closeBrowserForTask`. It tells of a failure itself.
    fn close_browser_for_task(&self, owner_key: &str, project_id: &str);
    /// `window.electronAPI.sessions.write`, which goes to the pty host and not to the core.
    fn write_to_session(&self, session_id: &str, data: &str);
    /// `mayTakeArrivalFocus`. A window of the app has one `ArrivalFocus` for all its terminals.
    fn may_take_arrival_focus(
        &self,
        session_id: &str,
        site: ArrivalFocusSite,
        element: Option<&HtmlElement>,
    ) -> bool;
    /// The window of this task or terminal is in front and could open its browser. The answer is dropped when that is over.
    /// The original makes the page at the press. The port's browser takes longer to make one, so it is made ahead.
    fn expect_browser(&self, _owner_key: &str, _project_id: &str) -> Subscription {
        Subscription::new(|| {})
    }
    /// `browserBadgeKind`
    fn browser_badge_kind(&self, crash: Option<BrowserCrashKind>, driving: bool) -> IconBadgeKind;
    /// `useGitActions(checkout, true)`
    fn use_git_actions(&self, checkout: Option<CommandTerminalCheckout>) -> CommandTerminalGit;
    /// `useHeaderPillOverflow`: the ids of the buttons to put in the menu now. It measures again when one of the
    /// `pills` changes, its label included, and nothing while `frozen`.
    fn use_header_pill_overflow(
        &self,
        parts: &HeaderParts,
        pills: &[HeaderPill],
        frozen: bool,
    ) -> IndexSet<String>;
    /// `useTaskSplitResize`
    fn use_task_split_resize(&self, owner_key: &str, container: &ElementRef) -> SplitResize;
    /// `useTerminal`
    fn use_terminal(&self, options: TerminalOptions) -> UsedTerminal;
    /// `useTerminalRefit`: fits the terminal again when its pane changes size.
    fn use_terminal_refit(&self, refit: TerminalRefit);
    /// `useTerminalFileDrop`, and the `FileDropOverlay` it gives its state to.
    fn use_file_drop_overlay(
        &self,
        session_id: &str,
        terminal: &TerminalHandle,
        shell_name: Option<String>,
        paste_image_capability: Option<PastedImageCapability>,
    ) -> Element;
    /// `TerminalFindBar`
    fn terminal_find_bar(
        &self,
        terminal: &TerminalHandle,
        session_id: &str,
        pane: &ElementRef,
    ) -> Element;
    /// `CommandPalettePopover`
    fn command_palette(&self, palette: CommandPalette) -> Element;
    /// `ChangesPanel`
    fn changes_panel(&self, panel: CommandTerminalChanges) -> Element;
    /// `ShellPane`
    fn shell_pane(&self, pane: CommandTerminalShell) -> Element;
    /// `BrowserPane`
    fn browser_pane(&self, pane: CommandTerminalBrowserPane) -> Element;
    /// `ContextBar`
    fn context_bar(&self, session_id: &str, agent_fallback: Option<&str>) -> Element;
}
