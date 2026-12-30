//! Which languages the person reads, as the system says it. The one they prefer comes first.
//!
//! The browser of the page cannot be asked. It has only its English texts, and says English on every computer.

/// Asks the system. Empty when it does not say.
#[must_use]
pub fn system_languages() -> Vec<String> {
    here::system_languages()
}

#[cfg(windows)]
mod here {
    use windows::System::UserProfile::GlobalizationPreferences;

    /// The list "Preferred languages" of the settings of Windows.
    pub fn system_languages() -> Vec<String> {
        match GlobalizationPreferences::Languages() {
            Ok(languages) => languages
                .into_iter()
                .map(|tag| tag.to_string_lossy())
                .collect(),
            Err(error) => {
                tracing::warn!("[I18N] Windows did not say its languages: {error}");
                Vec::new()
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod here {
    use objc2_foundation::NSLocale;

    pub fn system_languages() -> Vec<String> {
        let languages = NSLocale::preferredLanguages();
        languages.iter().map(|tag| tag.to_string()).collect()
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod here {
    pub fn system_languages() -> Vec<String> {
        super::languages_of(|name| std::env::var(name).ok())
    }
}

/// The languages in the variables of a Linux session. `LANGUAGE` is a list, and the others name one.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn languages_of(variable: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let named = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(variable)
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    if named.is_empty() {
        return Vec::new();
    }
    let languages = named.split(':').flat_map(forms);
    languages.filter(|language| language != "C").collect()
}

/// The names that fit `sr_RS.UTF-8@latin`, the exact one first: `sr-RS@latin`, `sr@latin`, `sr-RS` and `sr`.
/// Each is there twice when the name has a character set, because a name with and one without it look the same.
#[cfg(any(test, not(any(windows, target_os = "macos"))))]
fn forms(name: &str) -> Vec<String> {
    if name.is_empty() {
        return vec!["und".to_owned()];
    }
    let (name, modifier) = name.split_once('@').unwrap_or((name, ""));
    let (name, times) = name
        .split_once('.')
        .map_or((name, 1), |(name, _)| (name, 2));
    let (language, territory) = name.split_once('_').unwrap_or((name, ""));
    let modifiers = [format!("@{modifier}"), String::new()];
    let territories = [format!("-{territory}"), String::new()];
    let mut forms = Vec::new();
    for modifier in &modifiers[usize::from(modifier.is_empty())..] {
        for territory in &territories[usize::from(territory.is_empty())..] {
            let form = format!("{language}{territory}{modifier}");
            forms.extend(std::iter::repeat_n(form, times));
        }
    }
    forms
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The variables of a session, and the languages it names.
    type Session = (
        &'static [(&'static str, &'static str)],
        &'static [&'static str],
    );

    /// Each answer is what Electron 0.74.0 gave on Linux with these variables, asked on 2026-12-30.
    #[test]
    fn a_linux_session_names_its_languages_as_it_did_in_the_original() {
        let recorded: [Session; 15] = [
            (&[("LANG", "de_DE.UTF-8")], &["de-DE", "de-DE", "de", "de"]),
            (&[("LANG", "zh_TW.UTF-8")], &["zh-TW", "zh-TW", "zh", "zh"]),
            (&[("LANGUAGE", "de"), ("LANG", "C")], &["de"]),
            (
                &[("LANGUAGE", "fr:de_AT:en"), ("LANG", "en_US.UTF-8")],
                &["fr", "de-AT", "de", "en"],
            ),
            (
                &[("LC_ALL", "ja_JP.UTF-8"), ("LANG", "en_US.UTF-8")],
                &["ja-JP", "ja-JP", "ja", "ja"],
            ),
            (
                &[("LC_MESSAGES", "ko_KR.UTF-8"), ("LANG", "en_US.UTF-8")],
                &["ko-KR", "ko-KR", "ko", "ko"],
            ),
            (&[("LANG", "fr.UTF-8")], &["fr", "fr"]),
            (
                &[("LANG", "de_DE@euro")],
                &["de-DE@euro", "de@euro", "de-DE", "de"],
            ),
            (&[("LANGUAGE", "es"), ("LANG", "C.UTF-8")], &["es"]),
            (&[("LANG", "")], &[]),
            (
                &[("LANGUAGE", ""), ("LANG", "en_US.UTF-8")],
                &["en-US", "en-US", "en", "en"],
            ),
            (&[("LC_ALL", ""), ("LANG", "it_IT")], &["it-IT", "it"]),
            (
                &[("LANGUAGE", ":pl::cs"), ("LANG", "en_US.UTF-8")],
                &["und", "pl", "und", "cs"],
            ),
            (
                &[("LANG", "sr_RS.UTF-8@latin")],
                &[
                    "sr-RS@latin",
                    "sr-RS@latin",
                    "sr@latin",
                    "sr@latin",
                    "sr-RS",
                    "sr-RS",
                    "sr",
                    "sr",
                ],
            ),
            (&[("LANGUAGE", "de"), ("LC_ALL", "POSIX")], &["de"]),
        ];
        for (session, expected) in recorded {
            let variable = |name: &str| {
                let found = session.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| (*value).to_owned())
            };
            assert_eq!(languages_of(variable), expected, "{session:?}");
        }
    }

    #[test]
    fn a_session_without_a_language_names_none() {
        assert!(languages_of(|_| None).is_empty());
        assert!(languages_of(|name| (name == "LANG").then(|| "C.UTF-8".to_owned())).is_empty());
    }

    // runs-here: it only reads the list of languages of this user
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_system_names_its_languages_as_tags() {
        let languages = system_languages();
        assert!(!languages.is_empty());
        for tag in languages {
            let is_tag = tag
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || letter == '-');
            assert!(is_tag && tag.len() >= 2, "{tag}");
        }
    }
}
