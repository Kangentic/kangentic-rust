//! The language of the app: `LanguageTab.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::language::GetInfo;
use kangentic_i18n::{Locale, t};
use kangentic_shared_domain::i18n::{locale_display_code, locale_native_name};
use kangentic_ui_artifacts::language::language_restart_dialog::LanguageRestartDialog;
use kangentic_ui_artifacts::language::use_language_restart::use_language_restart;
use kangentic_ui_backlog::asking::{Show as _, ask, go_on};
use kangentic_ui_dialogs::combobox::{Combobox, ComboboxOption};
use kangentic_ui_kit::icon::LANGUAGES;
use kangentic_ui_kit::use_core;
use kangentic_ui_settings_panel::settings::settings_card::{CardRow, SettingsCard};

use crate::tile::{glyph, ids, tile};

fn option_of(locale: Locale) -> ComboboxOption {
    ComboboxOption {
        detail: Some(format!("({})", locale_display_code(locale))),
        ..ComboboxOption::new(locale.code(), locale_native_name(locale))
    }
}

#[component]
pub fn LanguageTab() -> Element {
    let core = use_core();
    let restart = use_language_restart();
    let mut shipped = use_signal(|| None::<Vec<Locale>>);
    let mut pending = use_signal(|| None::<Locale>);
    use_hook(|| {
        spawn(async move {
            match ask(&core, GetInfo {}).await {
                Ok(info) => {
                    let locales = info.shipped_locales.iter();
                    shipped.set(Some(
                        locales
                            .filter_map(|locale| Locale::from_code(locale.as_str()))
                            .collect(),
                    ));
                }
                Err(error) => tracing::error!(?error, "Could not read the display languages"),
            }
        })
    });
    let active = kangentic_i18n::language();
    let offered = shipped().unwrap_or_else(|| vec![active]);
    let choose = move |value: String| {
        if let Some(locale) = Locale::from_code(&value).filter(|locale| *locale != active) {
            pending.set(Some(locale));
        }
    };
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(LANGUAGES),
                label: t!("Display language"),
                description: t!("The language of menus, settings and dialogs."),
                search_ids: ids(["displayLanguage"]),
                {tile!(CardRow, "displayLanguage", {
                    Combobox {
                        value: active.code(),
                        onchange: choose,
                        options: offered.into_iter().map(option_of).collect::<Vec<_>>(),
                        allow_clear: false,
                        placeholder: t!("Select display language"),
                        test_id: "display-language",
                    }
                })}
            }
            if let Some(locale) = pending() {
                LanguageRestartDialog {
                    locale,
                    onconfirm: move |()| {
                        let restarted = restart.restart(locale);
                        drop(go_on(async move {
                            restarted.await;
                            pending.show(None);
                        }));
                    },
                    oncancel: move |()| pending.set(None),
                }
            }
        }
    }
}
