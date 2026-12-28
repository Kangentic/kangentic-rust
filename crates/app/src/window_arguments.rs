//! What a window was opened with: a window of its own for one thing, one that waits for its open, or a language.
//!
//! The original gives a window `additionalArguments`, and its preload reads them from `process.argv`. A page has no
//! command line. So whoever opens the window puts the same arguments on it, before the page's program runs.

#[cfg(any(target_family = "wasm", test))]
use kangentic_artifact_viewer::bridge::window_start::WindowStart;
#[cfg(any(target_family = "wasm", test))]
use kangentic_shared_domain::pop_out::pop_out_surface;
#[cfg(any(target_family = "wasm", test))]
use kangentic_shared_types::ipc;

#[cfg(any(target_family = "wasm", test))]
use crate::messages::SentPush;

/// The list of texts on `window`. Without it the page is the main window's, in English.
pub const WINDOW_ARGUMENTS: &str = "__kangenticWindowArguments";

/// Before what this computer is, such as `darwin-arm64`: `platform` and `arch` of the original's preload.
pub const COMPUTER_ARGUMENT_PREFIX: &str = "--kangentic-computer=";

/// The page's arguments, with what this computer is.
#[cfg(not(target_family = "wasm"))]
pub fn with_computer(arguments: &[String]) -> Vec<String> {
    use std::env::consts::OS;

    use kangentic_diagnostics::process_metrics::node_arch;

    // The names of Node.
    let platform = match OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let computer = format!("{COMPUTER_ARGUMENT_PREFIX}{platform}-{}", node_arch());
    arguments.iter().cloned().chain([computer]).collect()
}

/// The platform and the processor type.
#[cfg(any(target_family = "wasm", test))]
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
#[cfg(any(target_family = "wasm", test))]
pub fn page_number(arguments: &[String]) -> u32 {
    let number = arguments
        .iter()
        .find_map(|argument| argument.strip_prefix(PAGE_ARGUMENT_PREFIX));
    let number = number.and_then(|number| number.parse().ok());
    number.unwrap_or(crate::messages::MAIN_PAGE)
}

/// Whether the page with this number hears a push: `sendToWindows`. The main window hears all that name no page. The
/// one that is built ahead hears only that the settings changed, for its theme.
#[cfg(any(target_family = "wasm", test))]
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

/// The script that puts them there. A window runs it on each load, so a page that is loaded again has them too.
#[cfg(not(target_family = "wasm"))]
pub fn script_with(arguments: &[String]) -> String {
    format!(
        "window.{WINDOW_ARGUMENTS} = {};",
        serde_json::json!(arguments)
    )
}

/// The language that the settings name, as the original reads it before it opens a window. The window's program reads
/// the file itself, because the core may still be starting.
#[cfg(not(target_family = "wasm"))]
pub fn locale_argument(guard: &kangentic_run_guard::RunGuard) -> String {
    use kangentic_protocol::wire::json_value::parse_json;
    use kangentic_shared_domain::i18n::{
        LOCALE_ARGUMENT_PREFIX, SHIPPED_LOCALES, resolve_active_locale,
    };

    let settings = std::fs::read(guard.data_dir().join("config.json"));
    // As Node reads a file as text, and `JSON.parse` that. A half of a character pair or a broken byte is no error there.
    let settings = settings
        .ok()
        .and_then(|settings| parse_json(&String::from_utf8_lossy(&settings)).ok());
    let saved = settings
        .as_ref()
        .and_then(|settings| settings["displayLanguage"].as_str());
    let locale = resolve_active_locale(saved, &SHIPPED_LOCALES);
    format!("{LOCALE_ARGUMENT_PREFIX}{}", locale.code())
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use kangentic_run_guard::RunGuard;

    use super::*;

    #[test]
    fn a_window_is_told_the_language_of_the_settings() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        std::fs::create_dir_all(guard.data_dir()).unwrap();
        assert_eq!(locale_argument(&guard), "--kangentic-locale=en");
        for (settings, expected) in [
            (
                br#"{"displayLanguage":"de"}"#.as_slice(),
                "--kangentic-locale=de",
            ),
            (br#"{"displayLanguage":"tlh"}"#, "--kangentic-locale=en"),
            (br#"{"displayLanguage":null}"#, "--kangentic-locale=en"),
            (b"not json", "--kangentic-locale=en"),
            // What Node reads of these, asked of Node itself: half a pair and a broken byte pass, and a mark at the start does not.
            (
                br#"{"displayLanguage":"de","name":"\ud83d"}"#,
                "--kangentic-locale=de",
            ),
            (
                b"{\"displayLanguage\":\"de\",\"name\":\"\xff\"}",
                "--kangentic-locale=de",
            ),
            (
                b"\xef\xbb\xbf{\"displayLanguage\":\"de\"}",
                "--kangentic-locale=en",
            ),
        ] {
            std::fs::write(guard.data_dir().join("config.json"), settings).unwrap();
            assert_eq!(
                locale_argument(&guard),
                expected,
                "{}",
                String::from_utf8_lossy(settings)
            );
        }
    }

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
    fn a_window_knows_what_this_computer_is() {
        let arguments = with_computer(&["--kangentic-locale=de".to_owned()]);
        assert_eq!(arguments[0], "--kangentic-locale=de");
        let (platform, arch) = computer(&arguments).unwrap();
        assert!(
            ["win32", "darwin", "linux"].contains(&platform),
            "{platform}"
        );
        assert!(["x64", "arm64"].contains(&arch), "{arch}");
        assert_eq!(computer(&[]), None);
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

    #[test]
    fn a_text_stays_a_text_in_the_script() {
        let script = script_with(&["--kangentic-locale=de".to_owned(), "\"quoted\"".to_owned()]);
        assert_eq!(
            script,
            r#"window.__kangenticWindowArguments = ["--kangentic-locale=de","\"quoted\""];"#
        );
    }
}
