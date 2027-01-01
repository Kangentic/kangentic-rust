//! What a window was opened with: a window of its own for one thing, one that waits for its open, or a language.
//!
//! The original gives a window `additionalArguments`, and its preload reads them from `process.argv`. A page has no
//! command line. So whoever opens the window puts the same arguments on it, before the page's program runs.

use kangentic_shared_domain::pop_out::pop_out_surface;
use kangentic_shared_types::ipc;
use kangentic_window_api::window_start::WindowStart;

use crate::messages::SentPush;

/// The list of texts on `window`. Without it the page is the main window's, in English.
pub const WINDOW_ARGUMENTS: &str = "__kangenticWindowArguments";

/// Before what this computer is, such as `darwin-arm64`: `platform` and `arch` of the original's preload.
pub const COMPUTER_ARGUMENT_PREFIX: &str = "--kangentic-computer=";

/// The platform and the processor type.
pub fn computer(arguments: &[String]) -> Option<(&str, &str)> {
    let computer = arguments
        .iter()
        .find_map(|argument| argument.strip_prefix(COMPUTER_ARGUMENT_PREFIX));
    computer?.split_once('-')
}

/// Before the number of the page, in a window beside the main one. The original's page needs none: Electron sends a
/// message to one page. Here each page picks out its own.
pub const PAGE_ARGUMENT_PREFIX: &str = "--kangentic-page=";

/// Which page this is, or the main window's.
pub fn page_number(arguments: &[String]) -> u32 {
    let number = arguments
        .iter()
        .find_map(|argument| argument.strip_prefix(PAGE_ARGUMENT_PREFIX));
    let number = number.and_then(|number| number.parse().ok());
    number.unwrap_or(crate::messages::MAIN_PAGE)
}

/// Whether the page with this number hears a push: `sendToWindows`. The main window hears all that name no page. The
/// one that is built ahead hears only that the settings changed, for its theme.
pub fn page_hears(number: u32, start: &WindowStart, push: &SentPush) -> bool {
    if let Some(to) = push.to {
        return to == number;
    }
    let hears = |kind| pop_out_surface(kind).channels.contains(&&*push.channel);
    match (&start.pop_out, &start.warm_kind) {
        (Some(shown), _) => hears(shown.kind()),
        (None, Some(_)) => push.channel == ipc::CONFIG_CHANGED,
        (None, None) => true,
    }
}

#[cfg(target_family = "wasm")]
pub fn window_arguments() -> Vec<String> {
    use js_sys::{Array, Reflect};

    let given =
        web_sys::window().and_then(|window| Reflect::get(&window, &WINDOW_ARGUMENTS.into()).ok());
    let Some(given) = given.filter(Array::is_array) else {
        return Vec::new();
    };
    let arguments = Array::from(&given);
    arguments
        .iter()
        .filter_map(|argument| argument.as_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    use super::*;

    #[test]
    fn a_window_beside_the_main_one_knows_its_number() {
        let given = |arguments: &[&str]| {
            let arguments: Vec<_> = arguments
                .iter()
                .map(|&argument| argument.to_owned())
                .collect();
            page_number(&arguments)
        };
        assert_eq!(given(&["--kangentic-locale=de", "--kangentic-page=7"]), 7);
        assert_eq!(given(&["--kangentic-locale=de"]), 0);
    }

    #[test]
    fn each_page_hears_what_is_for_it() {
        let push = |channel: &str, to| SentPush {
            channel: channel.to_owned(),
            method: String::new(),
            params: serde_json::Value::Null,
            to,
        };
        let main = WindowStart::read::<&str>(&[]);
        let warm = WindowStart::read(&["--kangentic-popout-warm=stats"]);
        let monitor = STANDARD.encode(r#"{"kind":"monitor","params":{}}"#);
        let monitor = WindowStart::read(&[format!("--kangentic-popout={monitor}")]);
        assert!(monitor.pop_out.is_some());
        for (channel, expected) in [
            (ipc::CONFIG_CHANGED, [true, true, true]),
            (ipc::MONITOR_CHANGED, [true, false, true]),
            (ipc::PROJECT_LIST_CHANGED, [true, false, false]),
        ] {
            let heard =
                [&main, &warm, &monitor].map(|start| page_hears(4, start, &push(channel, None)));
            assert_eq!(heard, expected, "{channel}");
        }
        assert!(page_hears(4, &warm, &push(ipc::POPOUT_CHANGED, Some(4))));
        assert!(!page_hears(0, &main, &push(ipc::POPOUT_CHANGED, Some(4))));
    }
}
