//! The teams of Linear to import from: `LinearTeamPicker.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::backlog_linear::ListTeams;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_shared_types::{ExternalSource, ImportSource, LinearTeamSummary, OrUnknown};
use kangentic_ui_backlog::asking::{Show, ask, go_on, use_life};
use kangentic_ui_backlog::import_providers::SourcePickerProps;
use kangentic_ui_backlog::import_submenu::{ImportSubmenuBack, ImportSubmenuHeader};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores_board::screen::use_effect_on;

fn is_source_of(source: &ImportSource, team: &LinearTeamSummary) -> bool {
    source.source == OrUnknown::Known(ExternalSource::Linear) && source.repository == team.key
}

/// The teams the saved sign-in can see. Each adds itself as a source, or opens the one that is saved.
#[component]
pub fn LinearTeamPicker(props: SourcePickerProps) -> Element {
    let SourcePickerProps {
        provider,
        existing_sources,
        onpick,
        onopenexisting,
        onback,
        onauthfailed,
        busy,
        error,
    } = props;
    let (core, outside, life) = (use_core(), use_outside(), use_life());
    let teams = use_signal(|| None::<Vec<LinearTeamSummary>>);
    let load_error = use_signal(|| None::<String>);
    use_effect_on((), move |()| {
        drop(go_on(async move {
            match ask(&core, ListTeams {}).await {
                Ok(_) if life.is_over() => {}
                Ok(result) => match result.error.filter(|error| !error.is_empty()) {
                    Some(error) => onauthfailed.call(error),
                    None => teams.show(Some(result.teams)),
                },
                // Linear refusing the sign-in is an answer. This is no network, or a defect.
                Err(error) => {
                    outside.report_renderer_failure("linear", "list-teams", &error);
                    load_error.show(Some(rejection_message(&error).to_owned()));
                }
            }
        }));
    });
    rsx! {
        div { "data-testid": "linear-team-picker",
            ImportSubmenuHeader {
                icon: provider.icon.draw(),
                heading: provider.label.show(),
                trailing: busy.then(|| rsx! {
                    Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin text-fg-faint" }
                }),
            }
            if teams.read().is_none() && load_error.read().is_none() {
                div { class: "flex justify-center py-4", "data-testid": "linear-team-picker-loading",
                    Icon { icon: LOADER_CIRCLE, size: 16.0, class: "animate-spin text-fg-faint" }
                }
            }
            if let Some(load_error) = load_error() {
                p {
                    class: "px-3 py-3 text-xs text-danger",
                    "data-testid": "linear-team-picker-load-error",
                    {load_error}
                }
            }
            match teams() {
                None => rsx! {},
                Some(teams) if teams.is_empty() => rsx! {
                    div {
                        class: "px-3 py-3 text-sm text-fg-faint",
                        "data-testid": "linear-team-picker-empty",
                        {t!("No teams are visible to this sign-in.")}
                    }
                },
                Some(teams) => rsx! {
                    div { class: "max-h-[216px] overflow-y-auto",
                        for team in teams {
                            Team {
                                key: "{team.id}",
                                saved: existing_sources.iter().find(|source| is_source_of(source, &team)).cloned(),
                                team,
                                busy,
                                onpick,
                                onopenexisting,
                            }
                        }
                    }
                },
            }
            if let Some(error) = error.filter(|error| !error.is_empty()) {
                p { class: "px-3 pb-2 text-xs text-danger", "data-testid": "import-source-error", {error} }
            }
            ImportSubmenuBack { onback }
        }
    }
}

#[component]
fn Team(
    team: LinearTeamSummary,
    /// The source it was added as.
    saved: Option<ImportSource>,
    busy: bool,
    onpick: EventHandler<String>,
    onopenexisting: EventHandler<ImportSource>,
) -> Element {
    let is_saved = saved.is_some();
    let url = team.url.clone();
    rsx! {
        button {
            r#type: "button",
            disabled: busy,
            onclick: move |_| {
                match saved.clone() {
                    Some(source) => onopenexisting.call(source),
                    None => onpick.call(url.clone()),
                }
            },
            class: "flex items-center gap-2.5 w-full px-3 py-2 text-left hover:bg-surface-hover/40 transition-colors disabled:opacity-50",
            "data-testid": "linear-team-{team.key}",
            span { class: "w-9 shrink-0 font-mono text-xs text-fg-faint", {team.key.clone()} }
            span { class: "flex-1 min-w-0 truncate text-sm text-fg", {team.name.clone()} }
            if is_saved {
                span { class: "text-[11px] text-fg-faint shrink-0", {t!("Added", context: "import source")} }
            }
        }
    }
}
