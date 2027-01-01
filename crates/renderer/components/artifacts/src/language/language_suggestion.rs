use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::Locale;
use kangentic_shared_domain::i18n::{app_locale, locale_native_name};
use kangentic_shared_types::{AppLocale, ConfigPatch, OrUnknown};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::toasts::{
    Callback as Click, NewToast, ToastAction, ToastActionIcon, ToastStay,
};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use serde_json::{Map, Value};

use super::language_messages::{CHANGE_AND_RESTART, SUGGESTION_QUESTION};
use super::language_restart_dialog::LanguageRestartDialog;
use super::use_language_restart::use_language_restart;
use crate::app::{ArtifactsApp, use_artifacts_app};
use crate::messages::GetLanguageInfo;

/// The suggestion was answered, so no later start brings it back.
fn mark_suggestion_answered(app: &ArtifactsApp) {
    let answered = [(
        "hasAnsweredLanguageSuggestion".to_owned(),
        Value::Bool(true),
    )];
    // A failure costs one more question at the next start.
    drop(
        app.configs
            .update_config(ConfigPatch(answered.into_iter().collect::<Map<_, _>>())),
    );
}

fn locale_of(suggestion: &OrUnknown<AppLocale>) -> Option<Locale> {
    let known = suggestion.known()?;
    Locale::ALL
        .into_iter()
        .find(|locale| app_locale(*locale) == known)
}

/// Offers the computer's own language once, in a toast that stays. Its button asks to restart.
#[component]
pub fn LanguageSuggestion() -> Element {
    let app = use_artifacts_app();
    let mut prompt = use_signal(|| None::<Locale>);
    let restart = use_language_restart();
    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let life = Life::default();
            // The toast, while nobody has pressed its button.
            let raised = Rc::new(RefCell::new(None::<String>));
            let ends = {
                let (app, raised) = (app.clone(), raised.clone());
                Subscription::new(move || {
                    if let Some(id) = raised.take() {
                        app.toasts.store().set(|state| state.dismiss_toast(&id));
                    }
                })
            };
            let screens = Screens::here();
            let info = app.ask(GetLanguageInfo {});
            let end = life.clone().end_on_drop();
            app.clone().start(async move {
                let info = match info.await {
                    Ok(info) => info,
                    Err(error) => {
                        app.ids.report_failure("language", "suggestion", &error);
                        return;
                    }
                };
                let locale = info.suggestion.as_ref().and_then(locale_of);
                let Some(locale) = locale.filter(|_| !life.is_over()) else {
                    return;
                };
                let question =
                    SUGGESTION_QUESTION.with([("language", locale_native_name(locale).into())]);
                let press = {
                    let (app, raised) = (app.clone(), raised.clone());
                    Click::new(move || {
                        let _screens = screens.enter();
                        let mut prompt = prompt;
                        if let Some(id) = raised.take() {
                            app.toasts.store().set(|state| state.dismiss_toast(&id));
                        }
                        prompt.set(Some(locale));
                    })
                };
                let dismissed = app.clone();
                let toast = NewToast {
                    stay: ToastStay::Persistent {
                        action: Some(ToastAction {
                            label: CHANGE_AND_RESTART.in_language(locale),
                            icon: Some(ToastActionIcon::Retry),
                            tip: None,
                            on_click: press,
                        }),
                        on_dismiss: Some(Click::new(move || mark_suggestion_answered(&dismissed))),
                    },
                    ..NewToast::timed(
                        ToastVariant::Info,
                        question.in_language(locale),
                        question.show(),
                    )
                };
                raised.replace(Some(app.toasts.add_toast(toast)));
            });
            (end, ends)
        }
    });
    let Some(locale) = prompt() else {
        return VNode::empty();
    };
    rsx! {
        LanguageRestartDialog {
            test_id: "language-suggestion-confirm",
            locale,
            words_in: locale,
            onconfirm: move |()| {
                let restarted = restart.restart(locale);
                spawn(async move {
                    restarted.await;
                    prompt.set(None);
                });
            },
            oncancel: move |()| {
                mark_suggestion_answered(&app);
                prompt.set(None);
            },
        }
    }
}
