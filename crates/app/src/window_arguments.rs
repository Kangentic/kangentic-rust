//! What a window was opened with: a window of its own for one thing, one that waits for its open, or a language.
//!
//! The original gives a window `additionalArguments`, and its preload reads them from `process.argv`. A page has no
//! command line. So whoever opens the window puts the same arguments on it, before the page's program runs.

/// The list of texts on `window`. Without it the page is the main window's, in English.
pub const WINDOW_ARGUMENTS: &str = "__kangenticWindowArguments";

#[cfg(target_family = "wasm")]
pub fn window_arguments() -> Vec<String> {
    use js_sys::{Array, Reflect};

    let given = web_sys::window().and_then(|window| Reflect::get(&window, &WINDOW_ARGUMENTS.into()).ok());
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
    format!("window.{WINDOW_ARGUMENTS} = {};", serde_json::json!(arguments))
}

/// The language that the settings name, as the original reads it before it opens a window. The window's program reads
/// the file itself, because the core may still be starting.
#[cfg(not(target_family = "wasm"))]
pub fn locale_argument(guard: &kangentic_run_guard::RunGuard) -> String {
    use kangentic_mobile_protocol::wire::json_value::parse_json;
    use kangentic_shared_domain::i18n::{LOCALE_ARGUMENT_PREFIX, SHIPPED_LOCALES, resolve_active_locale};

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
    use kangentic_run_guard::RunGuard;

    use super::*;

    #[test]
    fn a_window_is_told_the_language_of_the_settings() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(&folder.path().join("data")).unwrap();
        std::fs::create_dir_all(guard.data_dir()).unwrap();
        assert_eq!(locale_argument(&guard), "--kangentic-locale=en");
        for (settings, expected) in [
            (br#"{"displayLanguage":"de"}"#.as_slice(), "--kangentic-locale=de"),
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
    fn a_text_stays_a_text_in_the_script() {
        let script = script_with(&["--kangentic-locale=de".to_owned(), "\"quoted\"".to_owned()]);
        assert_eq!(
            script,
            r#"window.__kangenticWindowArguments = ["--kangentic-locale=de","\"quoted\""];"#
        );
    }
}
