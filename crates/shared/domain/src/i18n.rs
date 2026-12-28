//! Which languages the app offers, and which one it starts in.
//!
//! The languages are `kangentic_i18n::Locale`, and a text in one of them is a `Message` or a `Text` of that
//! crate. `englishText` of the original is their `english()`.

use std::borrow::Cow;

use kangentic_i18n::{Locale, Message, Text};
use kangentic_shared_types::AppLocale;

use crate::js;

/// The language the app is written in, and the one it falls back to.
pub const SOURCE_LOCALE: Locale = Locale::En;

/// The languages the picker offers.
pub const SHIPPED_LOCALES: [Locale; Locale::COUNT] = Locale::ALL;

/// Hands the language to a window on its command line: `--kangentic-locale=de`.
pub const LOCALE_ARGUMENT_PREFIX: &str = "--kangentic-locale=";

/// A language's name for itself.
#[must_use]
pub const fn locale_native_name(locale: Locale) -> &'static str {
    match locale {
        Locale::En => "English",
        Locale::ZhCn => "中文(简体)",
        Locale::ZhTw => "中文(繁體)",
        Locale::Fr => "Français",
        Locale::De => "Deutsch",
        Locale::It => "Italiano",
        Locale::Es => "Español",
        Locale::Ja => "日本語",
        Locale::Ko => "한국어",
        Locale::Ru => "Русский",
        Locale::PtBr => "Português (Brasil)",
        Locale::Tr => "Türkçe",
        Locale::Pl => "Polski",
        Locale::Cs => "Čeština",
        Locale::Hu => "Magyar",
    }
}

/// The language as the settings and messages name it.
#[must_use]
pub const fn app_locale(locale: Locale) -> AppLocale {
    match locale {
        Locale::En => AppLocale::En,
        Locale::ZhCn => AppLocale::ZhCn,
        Locale::ZhTw => AppLocale::ZhTw,
        Locale::Fr => AppLocale::Fr,
        Locale::De => AppLocale::De,
        Locale::It => AppLocale::It,
        Locale::Es => AppLocale::Es,
        Locale::Ja => AppLocale::Ja,
        Locale::Ko => AppLocale::Ko,
        Locale::Ru => AppLocale::Ru,
        Locale::PtBr => AppLocale::PtBr,
        Locale::Tr => AppLocale::Tr,
        Locale::Pl => AppLocale::Pl,
        Locale::Cs => AppLocale::Cs,
        Locale::Hu => AppLocale::Hu,
    }
}

/// The language a window was started in. The first such argument counts.
#[must_use]
pub fn read_locale_argument<Argument: AsRef<str>>(command_line: &[Argument]) -> Locale {
    command_line
        .iter()
        .find_map(|argument| argument.as_ref().strip_prefix(LOCALE_ARGUMENT_PREFIX))
        .and_then(Locale::from_code)
        .unwrap_or(SOURCE_LOCALE)
}

/// The code the picker shows beside a language's name: `zh-cn`.
#[must_use]
pub fn locale_display_code(locale: Locale) -> String {
    locale.code().to_ascii_lowercase()
}

/// The app's language for a tag of the system: `zh-Hant-HK`, `pt_PT`, `de-AT`.
fn map_language_tag(tag: &str) -> Option<Locale> {
    let tag = js::trim(tag).replace('_', "-").to_lowercase();
    let mut subtags = tag.split('-').filter(|subtag| !subtag.is_empty());
    let language = subtags.next()?;
    let rest: Vec<&str> = subtags.collect();
    match language {
        "zh" if rest.contains(&"hant") => Some(Locale::ZhTw),
        "zh" if rest.contains(&"hans") => Some(Locale::ZhCn),
        "zh" if rest
            .iter()
            .any(|subtag| matches!(*subtag, "tw" | "hk" | "mo")) =>
        {
            Some(Locale::ZhTw)
        }
        "zh" => Some(Locale::ZhCn),
        "pt" => Some(Locale::PtBr),
        // The codes with a region are the ones above.
        _ => Locale::from_code(language),
    }
}

/// The first of the user's languages that is one of `candidates`.
#[must_use]
pub fn match_system_locale<Tag: AsRef<str>>(
    preferred_languages: &[Tag],
    candidates: &[Locale],
) -> Option<Locale> {
    preferred_languages
        .iter()
        .filter_map(|tag| map_language_tag(tag.as_ref()))
        .find(|locale| candidates.contains(locale))
}

/// The language to start in, from the saved setting. English for one that is not shipped.
#[must_use]
pub fn resolve_active_locale(display_language: Option<&str>, shipped_locales: &[Locale]) -> Locale {
    display_language
        .and_then(Locale::from_code)
        .filter(|locale| shipped_locales.contains(locale))
        .unwrap_or(SOURCE_LOCALE)
}

/// What decides whether to offer the system's language.
#[derive(Debug, Clone, Copy)]
pub struct LanguageSuggestionInput<'a> {
    /// The system's languages, the preferred one first.
    pub system_languages: &'a [String],
    /// Whether the settings name a language, known or not.
    pub has_display_language: bool,
    pub has_answered_language_suggestion: bool,
    pub shipped_locales: &'a [Locale],
}

/// The language to offer at the first start, or `None` when English is right or the user has chosen.
#[must_use]
pub fn compute_language_suggestion(input: LanguageSuggestionInput<'_>) -> Option<Locale> {
    if input.has_answered_language_suggestion || input.has_display_language {
        return None;
    }
    let candidates = [&[SOURCE_LOCALE], input.shipped_locales].concat();
    match_system_locale(input.system_languages, &candidates)
        .filter(|locale| *locale != SOURCE_LOCALE)
}

/// A text of the app, or one that stays as it is in every language, such as an example address.
#[derive(Debug, Clone, PartialEq)]
pub enum LocalizedText {
    Plain(Cow<'static, str>),
    Translated(Text),
}

impl LocalizedText {
    /// In the language the app runs in.
    #[must_use]
    pub fn show(&self) -> String {
        self.in_language(kangentic_i18n::language())
    }

    /// In English, for a text an agent reads or a log keeps.
    #[must_use]
    pub fn english(&self) -> String {
        self.in_language(SOURCE_LOCALE)
    }

    #[must_use]
    pub fn in_language(&self, locale: Locale) -> String {
        match self {
            Self::Plain(text) => text.clone().into_owned(),
            Self::Translated(text) => text.in_language(locale),
        }
    }
}

impl From<Text> for LocalizedText {
    fn from(text: Text) -> Self {
        Self::Translated(text)
    }
}

impl From<Message> for LocalizedText {
    fn from(message: Message) -> Self {
        Self::Translated(message.into())
    }
}

impl From<&'static str> for LocalizedText {
    fn from(text: &'static str) -> Self {
        Self::Plain(text.into())
    }
}

impl From<String> for LocalizedText {
    fn from(text: String) -> Self {
        Self::Plain(text.into())
    }
}
