//! The terminal a sign-in runs in. It shows the login of an agent's own program, which is no session of an
//! agent, so it has its own small way to the main process.
//!
//! `kangentic-terminal-view` measures letters by Unicode 11 and does not say what it is when a program asks,
//! which every terminal of the app has to hold.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::terminal::native_terminal_defaults;
use kangentic_shared_types::Number;
use kangentic_terminal_view::input::Platform;
use kangentic_terminal_view::web::{Event as TerminalEvent, Options, Terminal};
use kangentic_ui_common::faults::Faults;
use kangentic_ui_common::page::{self, SizeWatch, use_element_ref};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::window::{Answer, Window};
use kangentic_ui_stores_board::screen::{EndOfLife, Life, use_effect_on};
use kangentic_ui_utils_text::terminal::fit_addon::{CellSize, FitMeasurements, ScrollViewport};
use kangentic_ui_utils_text::terminal::terminal_clipboard::{
    Clipboard, ClipboardTerminal, copy_selection_to_clipboard,
};
use kangentic_ui_utils_text::terminal::terminal_font::{
    resolve_terminal_font_size, resolve_terminal_line_height,
};
use web_sys::{Element as WebElement, KeyboardEvent as WebKeyboardEvent};

use crate::app::{StatsAccountsApp, use_stats_accounts_app};

/// Hears the id of a sign-in and what it printed.
pub type HearLoginOutput = Box<dyn Fn(&str, &str)>;

/// What the terminal of a sign-in asks of the main process and the computer.
pub trait LoginWindow: Window {
    /// `window.electronAPI.platform`
    fn platform(&self) -> String;
    /// `accounts.loginBacklog`: what the sign-in printed so far.
    fn login_backlog(&self, login_id: &str) -> Answer<String>;
    /// `accounts.loginInput`
    fn login_input(&self, login_id: &str, data: &str);
    /// `accounts.loginResize`
    fn login_resize(&self, login_id: &str, columns: usize, rows: usize);
    /// `accounts.onLoginOutput`, until the answer is dropped. An empty text says that the backlog was read here: it
    /// has all that came before, and nothing that comes after.
    fn on_login_output(&self, hear: HearLoginOutput) -> Subscription;
    fn clipboard(&self) -> Rc<dyn Clipboard>;
}

/// Puts what a sign-in printed before its terminal was there in front of what it prints now.
///
/// The backlog and the output come on two ways, and either can be first. Where the backlog ends is said in the output.
#[derive(Debug, Default)]
pub struct LoginOutput {
    has_backlog: bool,
    /// Whether the place in the output was heard where the backlog was read.
    is_past_backlog: bool,
    /// What came while the backlog was on its way.
    held: Vec<String>,
    /// How many of `held` the backlog has too.
    held_in_backlog: usize,
}

impl LoginOutput {
    /// What to write now that this was printed.
    pub fn hear<'a>(&mut self, chunk: &'a str) -> Option<&'a str> {
        if chunk.is_empty() {
            if !self.is_past_backlog {
                self.is_past_backlog = true;
                self.held_in_backlog = self.held.len();
            }
            return None;
        }
        if self.has_backlog {
            // What the backlog has too is on the screen already.
            return self.is_past_backlog.then_some(chunk);
        }
        self.held.push(chunk.to_owned());
        None
    }

    /// What to write now that the backlog is here, or cannot be read.
    pub fn receive(&mut self, backlog: Result<String, CaughtError>) -> Vec<String> {
        self.has_backlog = true;
        let mut held = std::mem::take(&mut self.held);
        let Ok(backlog) = backlog else {
            self.is_past_backlog = true;
            return held;
        };
        let after = if self.is_past_backlog {
            held.split_off(self.held_in_backlog)
        } else {
            Vec::new()
        };
        std::iter::once(backlog).chain(after).collect()
    }
}

/// What becomes of a key that goes down in the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginKey {
    /// A code from the browser is pasted. The terminal alone would send the program a control byte.
    Paste,
    Copy,
    /// Without a selection Ctrl+C stays the program's own.
    ToTerminal,
}

#[must_use]
pub fn login_key(key: &str, has_modifier: bool, has_shift: bool, has_selection: bool) -> LoginKey {
    match key.to_lowercase().as_str() {
        "v" if has_modifier => LoginKey::Paste,
        "c" if has_modifier && (has_shift || has_selection) => LoginKey::Copy,
        _ => LoginKey::ToTerminal,
    }
}

struct Copied<'a>(&'a Terminal);

impl ClipboardTerminal for Copied<'_> {
    fn columns(&self) -> usize {
        self.0.size().0
    }

    fn has_selection(&self) -> bool {
        self.0.has_selection()
    }

    fn selection(&self) -> String {
        self.0.selected_text()
    }

    fn paste(&self, text: &str) {
        self.0.paste(text);
    }
}

/// The terminal and the box around it, as they are now.
fn measure(terminal: &Terminal) -> Option<FitMeasurements> {
    let root = terminal.root();
    let parent = root.parent_element()?;
    let window = page::window()?;
    let length = |element: &WebElement, name: &str| {
        let style = window.get_computed_style(element).ok().flatten();
        let value = style.and_then(|style| style.get_property_value(name).ok());
        let number = value.and_then(|value| value.trim_end_matches("px").parse::<f64>().ok());
        number.unwrap_or(f64::NAN)
    };
    let viewport = terminal.viewport();
    Some(FitMeasurements {
        has_element: true,
        cell: terminal
            .cell_size()
            .map(|(width, height)| CellSize { width, height }),
        parent_width: length(&parent, "width"),
        parent_height: length(&parent, "height"),
        padding_vertical: (length(root, "padding-top"), length(root, "padding-bottom")),
        padding_horizontal: (length(root, "padding-left"), length(root, "padding-right")),
        viewport: Some(ScrollViewport {
            offset_width: f64::from(viewport.offset_width()),
            client_width: f64::from(viewport.client_width()),
        }),
    })
}

/// A click on a link that the program wrote as one. Kept bug: the original asks, and then opens nothing, because
/// its main process refuses the empty window the terminal opens first.
fn ask_about_link(address: &str) {
    let question = format!(
        "Do you want to navigate to {address}?\n\nWARNING: This link could potentially be dangerous"
    );
    let answer = page::window().map(|window| window.confirm_with_message(&question));
    if matches!(answer, Some(Ok(true))) {
        tracing::warn!("Opening link blocked as opener could not be cleared");
    }
}

/// The terminal while it is on the page. What the page calls holds the slot and not the terminal, so nothing
/// keeps it once this is gone.
#[derive(Clone, Default)]
struct Slot(Rc<RefCell<Option<Terminal>>>);

impl Slot {
    fn get(&self) -> Option<Terminal> {
        self.0.borrow().clone()
    }

    fn write(&self, text: &str) {
        if let Some(Err(error)) = self.get().map(|terminal| terminal.write(text, None)) {
            tracing::error!(%error, "a sign-in's output could not be written");
        }
    }
}

/// A sign-in's terminal. It ends when this is dropped, in the order of the fields.
struct LoginScreen {
    _life: EndOfLife,
    _output: Subscription,
    _size: Option<SizeWatch>,
    slot: Slot,
}

impl Drop for LoginScreen {
    fn drop(&mut self) {
        let terminal = self.slot.0.borrow_mut().take();
        if let Some(terminal) = terminal {
            terminal.close();
        }
    }
}

impl LoginScreen {
    fn show(app: &StatsAccountsApp, host: &WebElement, login_id: &str) -> Option<Self> {
        let window = &app.window;
        let platform = window.platform();
        // Read once: a new font in the middle of a sign-in is not worth a new terminal.
        let settings = app.configs.get().config.terminal.clone();
        let font_family = if settings.font_family.is_empty() {
            native_terminal_defaults(&platform).font_family.to_owned()
        } else {
            settings.font_family
        };
        let options = Options {
            font_family,
            font_size: resolve_terminal_font_size(Some(settings.font_size.get()), &platform),
            line_height: resolve_terminal_line_height(settings.line_height.map(Number::get)),
            theme: app.open.terminal_theme(&settings.colors),
            cursor_blink: true,
            ..Options::default()
        };
        let keys_platform = match platform.as_str() {
            "win32" => Platform::Windows,
            "darwin" => Platform::Mac,
            _ => Platform::Linux,
        };
        let (typed, id) = (window.clone(), login_id.to_owned());
        let faults = Faults::here();
        let handler = move |terminal: &Terminal, event: TerminalEvent| match event {
            TerminalEvent::Send(text) => typed.login_input(&id, &text),
            TerminalEvent::Ask(ask) => terminal.answer(&ask, None),
            TerminalEvent::Open(hit, _) => ask_about_link(&hit.link.text),
            TerminalEvent::Fault(fault) => faults.tell("terminal_view", fault.word()),
            _ => {}
        };
        let terminal =
            Terminal::mount(host, (80, 24), options, keys_platform, 0, Box::new(handler))
                .inspect_err(
                    |error| tracing::error!(%error, "a sign-in's terminal could not be shown"),
                )
                .ok()?;
        let slot = Slot(Rc::new(RefCell::new(Some(terminal.clone()))));

        let fit = {
            let (slot, window, host, id) = (
                slot.clone(),
                window.clone(),
                host.clone(),
                login_id.to_owned(),
            );
            move || {
                let Some(terminal) = slot
                    .get()
                    .filter(|_| host.client_width() != 0 && host.client_height() != 0)
                else {
                    return;
                };
                if let Some(Ok(grid)) =
                    measure(&terminal).map(|box_| box_.describe_proposed_dimensions())
                {
                    terminal.resize(grid.cols as usize, grid.rows as usize);
                }
                let (columns, rows) = terminal.size();
                window.login_resize(&id, columns, rows);
            }
        };
        fit();
        let size = SizeWatch::new(fit);
        if let Some(size) = &size {
            size.watch(host);
        }

        let (filter, keys_window) = (slot.clone(), window.clone());
        terminal.set_key_filter(move |event| match filter.get() {
            Some(terminal) => take_key(event, &terminal, &filter, &keys_window),
            None => true,
        });

        let life = Life::default();
        let output = Rc::new(RefCell::new(LoginOutput::default()));
        let stop_output = {
            let (slot, output, id) = (slot.clone(), output.clone(), login_id.to_owned());
            window.on_login_output(Box::new(move |printed_by, chunk| {
                if printed_by != id {
                    return;
                }
                let now = output.borrow_mut().hear(chunk).map(str::to_owned);
                if let Some(chunk) = now {
                    slot.write(&chunk);
                }
            }))
        };
        let backlog = window.login_backlog(login_id);
        let (is_shown, shown) = (life.clone(), slot.clone());
        window.spawn(Box::pin(async move {
            // When it cannot be read, the terminal goes on with what it heard.
            let backlog = backlog.await;
            if !is_shown.is_over() {
                let texts = output.borrow_mut().receive(backlog);
                texts.iter().for_each(|text| shown.write(text));
            }
        }));

        // The user's own click opened the dialog for this sign-in, so no other terminal comes beside it.
        terminal.focus();
        Some(Self {
            _life: life.end_on_drop(),
            _output: stop_output,
            _size: size,
            slot,
        })
    }
}

/// Pastes or copies, and says whether the terminal takes the key.
fn take_key(
    event: &WebKeyboardEvent,
    terminal: &Terminal,
    slot: &Slot,
    window: &Rc<dyn crate::app::SettingsWindow>,
) -> bool {
    if event.type_() != "keydown" {
        return true;
    }
    let has_modifier = event.ctrl_key() || event.meta_key();
    match login_key(
        &event.key(),
        has_modifier,
        event.shift_key(),
        terminal.has_selection(),
    ) {
        LoginKey::Paste => {
            event.prevent_default();
            let (reads, slot) = (window.clipboard().read_text(), slot.clone());
            window.spawn(Box::pin(async move {
                let text = reads.await.filter(|text| !text.is_empty());
                if let Some((text, terminal)) = text.zip(slot.get()) {
                    terminal.paste(&text);
                }
            }));
            false
        }
        LoginKey::Copy => {
            event.prevent_default();
            copy_selection_to_clipboard(&Copied(terminal), &*window.clipboard());
            terminal.clear_selection();
            false
        }
        LoginKey::ToTerminal => true,
    }
}

#[component]
pub fn LoginTerminal(login_id: String, label: String) -> Element {
    let app = use_stats_accounts_app();
    let host = use_element_ref();
    let shown_in = host.clone();
    use_effect_on(login_id, move |login_id| {
        let host = shown_in.get()?;
        LoginScreen::show(&app, &host, login_id)
    });
    rsx! {
        div {
            onmounted: move |event| host.keep(&event),
            role: "group",
            aria_label: label,
            class: "h-[320px] w-full overflow-hidden rounded-md border border-edge",
            "data-testid": "account-login-terminal",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The two cases of "Sign-in terminal backlog handoff" in `settings-accounts-flows.spec.ts`.
    #[test]
    fn what_came_before_the_backlog_is_in_it() {
        let mut output = LoginOutput::default();
        assert_eq!(output.hear("held"), None);
        assert_eq!(output.hear(""), None);
        assert_eq!(output.receive(Ok("old held".to_owned())), ["old held"]);
        assert_eq!(output.hear("live"), Some("live"));
    }

    #[test]
    fn output_that_overtakes_an_older_backlog_is_kept() {
        let mut output = LoginOutput::default();
        assert_eq!(output.hear("held"), None);
        assert_eq!(output.hear(""), None);
        assert_eq!(output.hear("first"), None);
        assert_eq!(output.hear("second"), None);
        assert_eq!(
            output.receive(Ok("old held".to_owned())),
            ["old held", "first", "second"]
        );
        assert_eq!(output.hear("live"), Some("live"));
    }

    #[test]
    fn a_backlog_that_overtakes_its_own_output_is_not_repeated() {
        let mut output = LoginOutput::default();
        assert_eq!(output.hear("old"), None);
        assert_eq!(output.receive(Ok("old late".to_owned())), ["old late"]);
        assert_eq!(output.hear("late"), None);
        assert_eq!(output.hear(""), None);
        assert_eq!(output.hear("live"), Some("live"));
        // Another reader of the backlog, which changes nothing here.
        assert_eq!(output.hear(""), None);
        assert_eq!(output.hear("more"), Some("more"));
    }

    #[test]
    fn without_a_backlog_what_was_held_is_written_once_and_in_order() {
        let mut output = LoginOutput::default();
        assert_eq!(output.hear("first"), None);
        assert_eq!(output.hear("second"), None);
        assert_eq!(
            output.receive(Err(CaughtError::default())),
            ["first", "second"]
        );
        assert_eq!(output.hear("live"), Some("live"));
    }

    #[test]
    fn a_code_is_pasted_and_a_selection_is_copied() {
        assert_eq!(login_key("V", true, false, false), LoginKey::Paste);
        assert_eq!(login_key("v", true, true, true), LoginKey::Paste);
        assert_eq!(login_key("v", false, false, true), LoginKey::ToTerminal);
        assert_eq!(login_key("c", true, false, true), LoginKey::Copy);
        assert_eq!(login_key("C", true, true, false), LoginKey::Copy);
        // The program's own way to stop.
        assert_eq!(login_key("c", true, false, false), LoginKey::ToTerminal);
        assert_eq!(login_key("c", false, true, true), LoginKey::ToTerminal);
    }
}
