//! What the program of a window puts on the page before it runs: what the window was opened with, what this computer is,
//! and the language. The page reads them with `kangentic_app_link::window_arguments`.

use std::env::consts::OS;

use kangentic_app_link::window_arguments::{COMPUTER_ARGUMENT_PREFIX, WINDOW_ARGUMENTS};
use kangentic_diagnostics::memory::process_metrics::node_arch;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_run_guard::RunGuard;
use kangentic_shared_domain::i18n::{
    LOCALE_ARGUMENT_PREFIX, SHIPPED_LOCALES, resolve_active_locale,
};

/// The page's arguments, with what this computer is.
pub fn with_computer(arguments: &[String]) -> Vec<String> {
    // The names of Node.
    let platform = match OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let computer = format!("{COMPUTER_ARGUMENT_PREFIX}{platform}-{}", node_arch());
    arguments.iter().cloned().chain([computer]).collect()
}

/// The script that puts them there. A window runs it on each load, so a page that is loaded again has them too.
pub fn script_with(arguments: &[String]) -> String {
    format!(
        "window.{WINDOW_ARGUMENTS} = {};",
        serde_json::json!(arguments)
    )
}

/// The language that the settings name, as the original reads it before it opens a window. The window's program reads
/// the file itself, because the core may still be starting.
pub fn locale_argument(guard: &RunGuard) -> String {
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

#[cfg(test)]
mod tests {
    use kangentic_app_link::window_arguments::computer;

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
    fn a_text_stays_a_text_in_the_script() {
        let script = script_with(&["--kangentic-locale=de".to_owned(), "\"quoted\"".to_owned()]);
        assert_eq!(
            script,
            r#"window.__kangenticWindowArguments = ["--kangentic-locale=de","\"quoted\""];"#
        );
    }
}
