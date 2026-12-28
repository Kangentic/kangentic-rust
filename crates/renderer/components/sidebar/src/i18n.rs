//! Changing the language of the window. The texts of every language are in `kangentic_i18n`, so nothing is
//! loaded here. A text in one other language, `createLocaleI18n` in the original, is `in_language` of a
//! `Text` or a `Message`.

use kangentic_i18n::{Locale, language, set_language};
use kangentic_ui_kit::redraw_everything;

/// Shows the window in this language. The one it is in already changes nothing.
pub fn activate_locale(locale: Locale) {
    if locale == language() {
        return;
    }
    set_language(locale);
    redraw_everything();
}
