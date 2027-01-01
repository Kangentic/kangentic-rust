//! Copy and paste in a terminal, and the keys that do them.
//!
//! The terminal asks [`TerminalClipboard::key_pressed`] about each key before it acts on it itself, and hands
//! the data of each OSC 52 sequence to [`TerminalClipboard::copy_from_program`]. Its host also keeps the page's
//! own `paste` event from the terminal's text field, or a paste would arrive twice, and lets a right click
//! open the page's menu.

use std::borrow::Cow;
use std::rc::Rc;

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, NO_PAD};
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::{
    drop_paste_packets, quote_for_shell, resolve_image_paste_text,
};
use kangentic_shared_types::PastedImageCapability;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_board::open::{IpcFailureToastFields, Toasts};
use kangentic_ui_utils_board::page::Spawn;
use serde::{Deserialize, Serialize};

use crate::terminal::terminal_file_place::{HostFiles, terminal_file_place};

/// The longest base64 text a program may copy, about 768 KB of text.
const OSC52_MAX_BASE64_LENGTH: usize = 1024 * 1024;

/// The text a program copies with an OSC 52 sequence, from the sequence's data (`<selection>;<base64>`).
///
/// `None` for a request to read the clipboard, which is never answered, and for data that is empty, too long
/// or no base64.
#[must_use]
pub fn decode_osc52_payload(data: &str) -> Option<String> {
    let (_, payload) = data.split_once(';')?;
    if payload.is_empty() || payload == "?" || js::length(payload) > OSC52_MAX_BASE64_LENGTH {
        return None;
    }
    let bytes = decode_base64(payload)?;
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    Some(String::from_utf8_lossy(text).into_owned()).filter(|text| !text.is_empty())
}

/// Reads base64 as the page's `atob` does: whitespace anywhere, and padding that may be missing.
fn decode_base64(payload: &str) -> Option<Vec<u8>> {
    const FORGIVING: GeneralPurpose =
        GeneralPurpose::new(&STANDARD, NO_PAD.with_decode_allow_trailing_bits(true));
    let mut packed: Vec<u8> = payload
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if packed.len().is_multiple_of(4) {
        for _ in 0..2 {
            if packed.last() == Some(&b'=') {
                packed.pop();
            }
        }
    }
    FORGIVING.decode(packed).ok()
}

/// Takes the OSC 52 sequences out of recorded output, so showing it again does not write over what the user
/// has copied since. An escape that opens the next sequence ends one too, and stays.
#[must_use]
pub fn strip_osc52_sequences(text: &str) -> Cow<'_, str> {
    const START: &str = "\x1b]52;";
    if !text.contains(START) {
        return Cow::Borrowed(text);
    }
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(START) {
        let data = &rest[start + START.len()..];
        let Some(end) = data.find(['\x07', '\x1b', '\u{9c}']) else {
            // It has not ended, and no later one can start before it does.
            break;
        };
        kept.push_str(&rest[..start]);
        let after = &data[end..];
        rest = ["\x07", "\x1b\\", "\u{9c}"]
            .iter()
            .find_map(|terminator| after.strip_prefix(terminator))
            .unwrap_or(after);
    }
    kept.push_str(rest);
    Cow::Owned(kept)
}

/// A selection as text to copy: a line that fills the terminal is joined with the next one, and the space at
/// the end of lines and around the whole goes.
#[must_use]
pub fn clean_selection(raw: &str, columns: usize) -> String {
    let mut lines = raw.split('\n').peekable();
    let mut result: Vec<String> = Vec::new();
    let mut current = String::new();
    while let Some(line) = lines.next() {
        current.push_str(line);
        if js::length(line) >= columns && lines.peek().is_some() {
            continue;
        }
        result.push(js::trim_end(&current).to_owned());
        current.clear();
    }
    js::trim(&result.join("\n")).to_owned()
}

/// Pastes dropped items one packet at a time. False, and nothing more is pasted, when `paste_text` had no
/// terminal to paste into.
pub fn paste_dropped_items(items: &[String], paste_text: impl Fn(&str) -> bool) -> bool {
    drop_paste_packets(items)
        .iter()
        .all(|packet| paste_text(packet))
}

/// The computer's clipboard.
pub trait Clipboard {
    /// Copies text through the main process, which needs no focus. A failure is nobody's concern.
    fn write_text(&self, text: &str);
    /// The clipboard's text, or `None` when it could not be read.
    fn read_text(&self) -> LocalBoxFuture<'static, Option<String>>;
    /// Saves the clipboard's image to a file and gives its path. `None` with no image, or when that failed.
    fn read_image(&self) -> LocalBoxFuture<'static, Option<String>>;
}

/// The part of a terminal that copy and paste use.
pub trait ClipboardTerminal {
    fn columns(&self) -> usize;
    fn has_selection(&self) -> bool;
    fn selection(&self) -> String;
    /// Gives text to the program, in brackets when it asked for those.
    fn paste(&self, text: &str);
}

/// Copies what is selected in a terminal.
pub fn copy_selection_to_clipboard(terminal: &dyn ClipboardTerminal, clipboard: &dyn Clipboard) {
    let cleaned = clean_selection(&terminal.selection(), terminal.columns());
    if !cleaned.is_empty() {
        clipboard.write_text(&cleaned);
    }
}

/// A key event of a terminal.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalKeyEvent {
    /// The page's name of the key, such as `v` or `Escape`.
    pub key: String,
    /// False for a key that comes up.
    pub is_down: bool,
    #[serde(flatten)]
    pub modifiers: ClickModifiers,
}

/// What becomes of a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyAnswer {
    /// Whether the terminal goes on to handle it.
    pub to_terminal: bool,
    /// Whether nothing around the terminal may see it.
    pub stop_propagation: bool,
}

/// The files a paste may have to bring to the session's host.
pub struct PasteFiles {
    pub host: Rc<dyn HostFiles>,
    pub toasts: Rc<dyn Toasts>,
    pub failure_fields: IpcFailureToastFields,
    pub platform: String,
}

/// Tells of a stop key the user pressed, by session.
pub trait UserInterrupts {
    /// Lets go of the session's Browser pane at once (`noteUserInterrupt` in
    /// `src/renderer/stores/agent-drive-store.ts`). The main process says so too, seconds later.
    fn note_user_interrupt(&self, session_id: &str);
    /// Tells the main process (`sessions.notifyUserInterrupt`). A failure is nobody's concern.
    fn notify_user_interrupt(&self, session_id: &str);
}

/// Writes text to a session.
pub type WriteToSession = Box<dyn Fn(&str)>;

/// Copy and paste of one terminal.
pub struct TerminalClipboard {
    pub terminal: Rc<dyn ClipboardTerminal>,
    pub clipboard: Rc<dyn Clipboard>,
    pub files: PasteFiles,
    pub interrupts: Rc<dyn UserInterrupts>,
    pub spawn: Rc<dyn Spawn>,
    /// Writes to the session. `None` for a terminal that has nowhere to write to.
    pub on_write: Option<WriteToSession>,
    pub shell_name: Option<String>,
    pub session_id: Option<String>,
    /// Whether Escape goes to what is around the terminal while the pointer is outside it. The answer says
    /// whether the pointer is over the terminal now.
    pub releases_escape: Option<Box<dyn Fn() -> bool>>,
    pub pasted_image_capability: Rc<dyn Fn() -> Option<PastedImageCapability>>,
}

impl TerminalClipboard {
    /// Copies what a program sent in an OSC 52 sequence.
    pub fn copy_from_program(&self, data: &str) {
        if let Some(text) = decode_osc52_payload(data) {
            self.clipboard.write_text(&text);
        }
    }

    pub fn key_pressed(&self, event: &TerminalKeyEvent) -> KeyAnswer {
        const PASS: KeyAnswer = KeyAnswer {
            to_terminal: true,
            stop_propagation: false,
        };
        const HANDLED: KeyAnswer = KeyAnswer {
            to_terminal: false,
            stop_propagation: false,
        };
        if !event.is_down {
            return PASS;
        }
        let key = event.key.as_str();
        if let Some(is_pointer_over) = &self.releases_escape
            && key == "Escape"
        {
            let is_pointer_over = is_pointer_over();
            return KeyAnswer {
                to_terminal: is_pointer_over,
                stop_propagation: is_pointer_over,
            };
        }

        let ClickModifiers {
            ctrl_key: control,
            meta_key: meta,
            shift_key: shift,
            ..
        } = event.modifiers;
        let is_command = control || meta;
        let has_selection = self.terminal.has_selection();
        if is_command && ((key == "c" && has_selection) || (shift && key == "C")) {
            copy_selection_to_clipboard(&*self.terminal, &*self.clipboard);
            return HANDLED;
        }
        if is_command && (key == "v" || (shift && key == "V")) {
            self.spawn.spawn(self.paste());
            return HANDLED;
        }
        // A line feed, which an agent takes as a new line where a return would send the prompt.
        if let Some(write) = &self.on_write
            && is_command
            && key == "Enter"
        {
            write("\n");
            return HANDLED;
        }
        // The terminal sends the interrupt itself.
        if let Some(session_id) = self.session_id.as_deref().filter(|id| !id.is_empty())
            && control
            && !meta
            && !shift
            && key == "c"
        {
            self.interrupts.note_user_interrupt(session_id);
            self.interrupts.notify_user_interrupt(session_id);
        }
        PASS
    }

    /// Pastes the clipboard's text, or the path of its image. Both arrive as a paste, which is what makes an
    /// agent look for an image in it.
    fn paste(&self) -> LocalBoxFuture<'static, ()> {
        let (terminal, clipboard) = (Rc::clone(&self.terminal), Rc::clone(&self.clipboard));
        let (host, toasts) = (Rc::clone(&self.files.host), Rc::clone(&self.files.toasts));
        let (failure_fields, platform) = (self.files.failure_fields, self.files.platform.clone());
        let (session_id, shell_name) = (self.session_id.clone(), self.shell_name.clone());
        let capability = Rc::clone(&self.pasted_image_capability);
        let can_write = self.on_write.is_some();
        // Asked for at once, so a copy right after the key does not change what is pasted.
        let text = clipboard.read_text();
        async move {
            if let Some(text) = text.await.filter(|text| !text.is_empty()) {
                terminal.paste(&text);
                return;
            }
            if !can_write {
                return;
            }
            let Some(saved_path) = clipboard.read_image().await.filter(|path| !path.is_empty())
            else {
                return;
            };
            let outside = (&*host, &*toasts, failure_fields);
            let (session_id, shell_name) = (session_id.as_deref(), shell_name.as_deref());
            let place =
                terminal_file_place(outside, session_id, &saved_path, shell_name, &platform).await;
            let Some(place) = place else {
                return;
            };
            let quoted_path = quote_for_shell(&place.path, place.shell_name.as_deref());
            let pasted = resolve_image_paste_text(&quoted_path, &place.path, capability().as_ref());
            terminal.paste(&pasted);
        }
        .boxed_local()
    }
}
