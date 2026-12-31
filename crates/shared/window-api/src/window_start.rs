//! What a window knows before any screen runs: what its command line says, and the order it sets itself up in.

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use kangentic_i18n::Locale;
use kangentic_shared_domain::i18n::read_locale_argument;
use kangentic_shared_domain::pop_out::{POPOUT_ARG_PREFIX, POPOUT_WARM_ARG_PREFIX};
use kangentic_shared_types::{PopOutAdoption, PopOutDescriptor, PopOutKind};

/// The window's errors go into the reports.
pub const ERROR_REPORTING_ARGUMENT: &str = "--kangentic-error-reporting";
const EPHEMERAL_ARGUMENT: &str = "--kangentic-ephemeral";
const PREVIEW_TASK_TITLE_PREFIX: &str = "--kangentic-preview-task-title=";

/// As a browser's `atob` reads base64 whose padding is off: the bits left over may be anything.
const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

/// Text the app wrote as base64. It loses a byte order mark, and a broken character becomes U+FFFD.
fn decode_text(encoded: &str) -> Option<String> {
    let encoded: Vec<u8> = encoded
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    // `atob` takes padding off only where it fills up the last four. Any other is a wrong character.
    let unpadded = match encoded.as_slice() {
        [rest @ .., b'=', b'='] | [rest @ .., b'='] if encoded.len().is_multiple_of(4) => rest,
        all => all,
    };
    let bytes = FORGIVING.decode(unpadded).ok()?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// What a window was opened with.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowStart {
    /// Which pop-out this window is. `None` for the main window, and for a description that cannot be read,
    /// which then opens as the whole app.
    ///
    /// The original also passes on a description of a window it does not know. The app writes none.
    pub pop_out: Option<PopOutDescriptor>,
    /// The kind of a window built hidden, ahead of the open it will serve. It is as it was written, so a
    /// screen has to check it.
    pub warm_kind: Option<String>,
    pub locale: Locale,
    pub error_reporting: bool,
    /// A preview, whose data goes with it. Only a development build can be one.
    pub is_ephemeral_preview: bool,
    /// The task a preview is of, as `#<number> - <title>`.
    ///
    /// Text that is not base64 is `None` here, where the original's window does not start.
    pub preview_task_title: Option<String>,
    /// Whether this window keeps a
    /// [`browser::OnNavigateRequest`](super::messages::browser::OnNavigateRequest) until a screen listens.
    ///
    /// This and the next are settled as the window starts. An adoption changes neither.
    pub holds_navigate_requests: bool,
    /// Whether this window keeps a
    /// [`pop_out::OnCommandTerminalReveal`](super::messages::pop_out::OnCommandTerminalReveal) until a screen
    /// listens. A warm one does too, because the reveal can come right after the adoption.
    pub holds_command_terminal_reveals: bool,
}

impl WindowStart {
    /// In a build for users, which is no preview whatever its command line says.
    #[must_use]
    pub fn read<Argument: AsRef<str>>(command_line: &[Argument]) -> Self {
        Self::read_in(command_line, false)
    }

    /// `is_dev` is `__KANGENTIC_DEV__` of the original: whether this build has the tools for developers.
    #[must_use]
    pub fn read_in<Argument: AsRef<str>>(command_line: &[Argument], is_dev: bool) -> Self {
        let after = |prefix: &str| {
            command_line
                .iter()
                .find_map(|argument| argument.as_ref().strip_prefix(prefix))
        };
        let has = |flag: &str| {
            command_line
                .iter()
                .any(|argument| argument.as_ref() == flag)
        };
        let pop_out: Option<PopOutDescriptor> = after(POPOUT_ARG_PREFIX)
            .and_then(decode_text)
            .and_then(|text| serde_json::from_str(&text).ok());
        let warm_kind = after(POPOUT_WARM_ARG_PREFIX).map(str::to_owned);
        let opened_as = pop_out.as_ref().map(PopOutDescriptor::kind);
        let terminal = PopOutKind::CommandTerminal;
        Self {
            holds_navigate_requests: opened_as == Some(PopOutKind::Browser),
            holds_command_terminal_reveals: opened_as == Some(terminal)
                || warm_kind.as_deref() == Some(terminal.as_str()),
            pop_out,
            warm_kind,
            locale: read_locale_argument(command_line),
            error_reporting: has(ERROR_REPORTING_ARGUMENT),
            is_ephemeral_preview: is_dev && has(EPHEMERAL_ARGUMENT),
            preview_task_title: after(PREVIEW_TASK_TITLE_PREFIX)
                .filter(|_| is_dev)
                .and_then(decode_text),
        }
    }

    /// An open took this warm window, so it is that pop-out from now on.
    pub fn adopt(&mut self, adoption: &PopOutAdoption) {
        self.pop_out = Some(adoption.descriptor.clone());
    }
}

/// What goes into a window before any screen: first the two listeners for what nobody catches, so a screen
/// that fails as it starts is reported, and then a development build's inspection tools.
pub fn install(is_dev: bool, listen_for_uncaught: impl FnOnce(), install_devtools: impl FnOnce()) {
    listen_for_uncaught();
    if is_dev {
        install_devtools();
    }
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_the_command_line_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preload-window-start") {
            let start = WindowStart::read_in(&case.argument::<Vec<String>>(0), true);
            case.assert_returns(&json!({
                "popOut": start.pop_out,
                "warmKind": start.warm_kind,
                "locale": start.locale.code(),
                "errorReporting": start.error_reporting,
                "isEphemeralPreview": start.is_ephemeral_preview,
                "previewTaskTitle": start.preview_task_title,
                "holdsNavigateRequests": start.holds_navigate_requests,
                "holdsCommandTerminalReveals": start.holds_command_terminal_reveals,
            }));
        }
    }

    #[test]
    fn becomes_the_pop_out_that_took_it() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preload-adoption") {
            let warm_kind: String = case.argument(0);
            let mut start = WindowStart::read(&[format!("--kangentic-popout-warm={warm_kind}")]);
            let adoption: Option<PopOutAdoption> = case.argument(1);
            if let Some(adoption) = &adoption {
                start.adopt(adoption);
            }
            case.assert_returns(&json!({
                "answer": adoption,
                "popOut": start.pop_out,
                "holdsNavigateRequests": start.holds_navigate_requests,
                "holdsCommandTerminalReveals": start.holds_command_terminal_reveals,
            }));
        }
    }

    #[test]
    fn listens_for_errors_before_anything_else() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "preload-start-order") {
            let steps = std::cell::RefCell::new(Vec::new());
            install(
                true,
                || steps.borrow_mut().extend(["error", "unhandledrejection"]),
                || steps.borrow_mut().push("devtools"),
            );
            case.assert_returns(&*steps.borrow());
        }
    }
}
