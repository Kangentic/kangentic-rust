//! `language-handlers.ts` and `main-i18n.ts`: the language the app runs in.
//!
//! The original reads a compiled catalog for it as it starts, and falls back to English without one. Here every
//! language is part of the program, so there is nothing to read. `translateText` is `LocalizedText::show`.

use kangentic_config::config::Values;
use kangentic_i18n::{Locale, language, set_language};
use kangentic_ipc_helpers::app::Failure;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::i18n::{
    LOCALE_ARGUMENT_PREFIX, LanguageSuggestionInput, SHIPPED_LOCALES, app_locale,
    compute_language_suggestion, resolve_active_locale,
};
use kangentic_shared_types::{AppConfig, LanguageInfo};
use serde_json::{Value, json};

/// `initMainI18n`: starts in the language of the settings, and in English for one that is not shipped.
pub fn init_language(config: &AppConfig) -> Locale {
    let display_language = config.display_language.as_ref();
    let locale = resolve_active_locale(
        display_language.map(|locale| locale.as_str()),
        &SHIPPED_LOCALES,
    );
    set_language(locale);
    tracing::info!("[I18N] locale={} catalog=compiled", locale.code());
    locale
}

/// `localeArgument`: tells a new window the language on its command line.
#[must_use]
pub fn locale_argument() -> String {
    format!("{LOCALE_ARGUMENT_PREFIX}{}", language().code())
}

/// `readLanguageInfo`, for `IPC.LANGUAGE_GET_INFO`.
#[must_use]
pub fn read_language_info(
    active_locale: Locale,
    config: &AppConfig,
    system_languages: &[String],
    shipped_locales: &[Locale],
) -> LanguageInfo {
    let suggestion = compute_language_suggestion(LanguageSuggestionInput {
        system_languages,
        has_display_language: config.display_language.is_some(),
        has_answered_language_suggestion: config.has_answered_language_suggestion,
        shipped_locales,
    });
    LanguageInfo {
        locale: app_locale(active_locale).into(),
        shipped_locales: shipped_locales
            .iter()
            .map(|locale| app_locale(*locale).into())
            .collect(),
        suggestion: suggestion.map(|locale| app_locale(locale).into()),
    }
}

/// `saveLanguageForRestart`, for `IPC.LANGUAGE_SET_AND_RESTART`. `save` is `configManager.save`.
///
/// # Errors
/// When `locale` is no shipped language. A refusal when the settings are not saved.
pub fn save_language_for_restart(
    save: impl FnOnce(&Values) -> bool,
    locale: Option<&Value>,
    shipped_locales: &[Locale],
) -> Result<Locale, Failure> {
    let known = locale.and_then(Value::as_str).and_then(Locale::from_code);
    let Some(known) = known.filter(|known| shipped_locales.contains(known)) else {
        let got = locale.map_or_else(|| "undefined".to_owned(), Value::to_string);
        return Err(format!("setLanguageAndRestart expects a shipped language, got {got}").into());
    };
    let mut changes = Values::new();
    changes.insert("displayLanguage".to_owned(), json!(known.code()));
    changes.insert("hasAnsweredLanguageSuggestion".to_owned(), json!(true));
    if !save(&changes) {
        return Err(RefusalError::new("The display language could not be saved").into());
    }
    Ok(known)
}
