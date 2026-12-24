use dioxus::prelude::*;
use kangentic_i18n::{Locale, Message, language};
use kangentic_shared_domain::i18n::locale_native_name;
use kangentic_ui_common::dialogs::confirm_dialog::ConfirmDialog;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ROTATE_CW;

use super::language_messages::{CANCEL, RESTART_MESSAGE, RESTART_NOW, SWITCH_TITLE};

/// Asks before the app restarts in another language.
#[component]
pub fn LanguageRestartDialog(
    /// The language to switch to.
    locale: Locale,
    /// The language the dialog itself is in. The app's own, unless it names one.
    words_in: Option<Locale>,
    onconfirm: EventHandler<()>,
    oncancel: EventHandler<()>,
    #[props(into, default = "language-restart-confirm".to_owned())] test_id: String,
) -> Element {
    let words_in = words_in.unwrap_or_else(language);
    let words = |message: Message| message.in_language(words_in);
    let name = locale_native_name(locale);
    rsx! {
        ConfirmDialog {
            test_id,
            icon: rsx! {
                Icon { icon: ROTATE_CW, size: 16.0, class: "text-accent-fg" }
            },
            title: SWITCH_TITLE.with([("language", name.into())]).in_language(words_in),
            message: words(RESTART_MESSAGE),
            confirm_label: words(RESTART_NOW),
            cancel_label: words(CANCEL),
            onconfirm: move |_| onconfirm.call(()),
            oncancel,
        }
    }
}
