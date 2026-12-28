//! The dialog that adds a project, beside what the original draws.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{SshHostConnectionState, SshHostStatus};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::outside::{
    Outside, SuggestionMenuOptions, SuggestionMenuState, use_outside_provider,
};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_dialogs::add_project_dialogs::{
    AddProjectDialogs, AddRemoteProjectForm, RemoteFailure, RemoteFolders, RemoteProjectDraft,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::INFO;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::ssh::SshState;
use serde_json::{Value, json};
use shared::{FakeApp, Queue};

mod drawn;
mod shared;

/// An app around it that has the icon of a setting's tip, as the original draws it.
struct Tips {
    /// The suggestion the keyboard is on.
    highlight: Option<usize>,
}

impl Outside for Tips {
    fn use_suggestion_menu(&self, _: SuggestionMenuOptions) -> SuggestionMenuState {
        SuggestionMenuState {
            highlight: self.highlight,
            set_highlight: use_callback(|_| {}),
            popover: use_element_ref(),
            placement: Default::default(),
            handle_menu_key: use_callback(|_| false),
        }
    }

    fn info_tip(&self, label: &str, text: &str) -> Element {
        let name = format!("About {label}");
        rsx! {
            Tooltip {
                label: text,
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        "aria-label": name.clone(),
                        class: "flex flex-shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                        ..tip,
                        Icon { icon: INFO, size: 13.0 }
                    }
                },
            }
        }
    }
}

#[derive(Clone)]
struct Shown {
    app: FakeApp,
    /// The form on its own, or the dialogs with what their store says.
    draft: Option<RemoteProjectDraft>,
    highlight: Option<usize>,
}

impl PartialEq for Shown {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn Shows(shown: Shown) -> Element {
    use_outside_provider(|| {
        Rc::new(Tips {
            highlight: shown.highlight,
        })
    });
    use_core_provider(|| Core::new(FakeCore::default()));
    shown.app.provide();
    match shown.draft {
        Some(start) => rsx! {
            AddRemoteProjectForm { host_id: "h", start }
        },
        None => rsx! {
            AddProjectDialogs {}
        },
    }
}

fn compare(recording: &str, given: impl Fn(&Case, &FakeApp) -> Option<RemoteProjectDraft>) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let app = Queue::default().app();
        let draft = given(&case, &app);
        let highlight = case.argument::<Value>(1)["highlight"].as_u64();
        let shown = Shown {
            app,
            draft,
            highlight: highlight.map(|index| usize::try_from(index).unwrap()),
        };
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { shown });
        page.rebuild_in_place();
        // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
        page.mark_all_dirty();
        page.render_immediate(&mut NoOpMutations);
        let drawn = drawn::drawn(&dioxus_ssr::render(&page));
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases of {recording} differ");
}

#[test]
fn the_choice_of_a_computer_draws_what_the_original_draws() {
    compare("add-project-choice", |case, app| {
        app.app.hosts.set(|ssh| {
            ssh.hosts = Shared::new(case.argument::<Vec<SshHostStatus>>(0));
            if case.argument(1) {
                ssh.open_add_project_chooser();
            }
        });
        None
    });
}

fn text(given: &Value, name: &str) -> Option<String> {
    given[name].as_str().map(str::to_owned)
}

fn is_set(given: &Value, name: &str) -> bool {
    given[name] == json!(true)
}

fn failure(given: &Value) -> Option<RemoteFailure> {
    text(given, "error").map(|message| {
        RemoteFailure::Refused(CaughtError {
            name: Some("Error".to_owned()),
            message,
            ..CaughtError::default()
        })
    })
}

fn folders(given: &Value) -> RemoteFolders {
    let listing = given.get("listing").cloned();
    RemoteFolders {
        listing: listing.map(|listing| Rc::new(serde_json::from_value(listing).unwrap())),
        listed_for: text(given, "listedFor"),
        error: failure(given),
        is_loading: is_set(given, "loading"),
        home: text(given, "home"),
    }
}

#[test]
fn the_form_of_a_host_draws_what_the_original_draws() {
    compare("remote-project", |case, app| {
        if let Some(state) = case.argument::<Option<SshHostConnectionState>>(0) {
            let host = json!({
                "host": {
                    "id": "h", "name": "Build \"box\"", "destination": "h", "key_path": null, "key_created": false,
                    "created_at": "", "removed_at": null, "reveal_pending": false,
                },
                "state": state, "detail": null, "since": null, "projectCount": 0,
            });
            app.app.hosts.set(|ssh: &mut SshState| {
                ssh.hosts = Shared::new(vec![serde_json::from_value(host).unwrap()])
            });
        }
        let given: Value = case.argument(1);
        Some(RemoteProjectDraft {
            folder: text(&given, "folder").unwrap_or_default(),
            name: text(&given, "name"),
            is_busy: is_set(&given, "busy"),
            error: failure(&given),
            suggestions: folders(&given["suggestions"]),
            wants_suggestions: is_set(&given, "wantsSuggestions"),
            browser: folders(&given["browser"]),
            is_browsing: is_set(&given, "browsing"),
        })
    });
}
