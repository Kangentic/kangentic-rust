//! The list of Trello boards to import from.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{ExternalSource, TrelloBoardSummary};
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_hooks::ipc_error::rejection_message;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::connect::trello::group_boards::group_boards_by_workspace;
use crate::import::import_providers::SourcePickerProps;
use crate::import::import_submenu::{ImportSubmenuBack, ImportSubmenuHeader};
use crate::messages::ListTrelloBoards;
use kangentic_ui_common::asking::{ask, go_on, use_life};

#[component]
pub fn TrelloBoardPicker(props: SourcePickerProps) -> Element {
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
    let mut boards = use_signal(|| None::<Vec<TrelloBoardSummary>>);
    let mut load_error = use_signal(|| None::<String>);
    use_effect_on((), move |()| {
        let (core, outside, life) = (core.clone(), outside.clone(), life.clone());
        drop(go_on(async move {
            let answer = ask(&core, ListTrelloBoards {}).await;
            if let Err(error) = &answer {
                outside.report_renderer_failure("trello", "list-boards", error);
            }
            if life.is_over() {
                return;
            }
            match answer {
                Ok(result) => match result.error.filter(|error| !error.is_empty()) {
                    Some(error) => onauthfailed.call(error),
                    None => boards.set(Some(result.boards)),
                },
                Err(error) => load_error.set(Some(rejection_message(&error).to_owned())),
            }
        }));
    });
    let shown_boards = boards.read();
    let groups = shown_boards
        .as_deref()
        .map(group_boards_by_workspace)
        .unwrap_or_default();
    let is_loading = shown_boards.is_none() && load_error.read().is_none();
    let is_empty = shown_boards.as_ref().is_some_and(Vec::is_empty);
    let saved_source = |board: &TrelloBoardSummary| {
        let mut sources = existing_sources.iter();
        sources
            .find(|source| {
                source.source.known() == Some(ExternalSource::Trello)
                    && source.repository == board.short_link
            })
            .cloned()
    };
    let groups = groups.into_iter().enumerate().map(|(index, group)| {
        let rows = group.boards.into_iter().map(|board| {
            let saved_source = saved_source(&board);
            let is_saved = saved_source.is_some();
            let TrelloBoardSummary {
                id,
                short_link,
                name,
                url,
                ..
            } = board;
            let open = move |_| match &saved_source {
                Some(source) => onopenexisting.call(source.clone()),
                None => onpick.call(url.clone()),
            };
            rsx! {
                button {
                    key: "{id}",
                    r#type: "button",
                    disabled: busy,
                    onclick: open,
                    class: "flex items-center gap-2.5 w-full pl-5 pr-3 py-1.5 text-left hover:bg-surface-hover/40 transition-colors disabled:opacity-50",
                    "data-testid": "trello-board-{short_link}",
                    span { class: "flex-1 min-w-0 truncate text-sm text-fg", {name} }
                    if is_saved {
                        span { class: "text-[11px] text-fg-faint shrink-0", {t!("Added", context: "import source")} }
                    }
                }
            }
        });
        rsx! {
            div { key: "{index}", "data-testid": "trello-workspace-group",
                div { class: "px-3 pt-2 pb-1 text-[11px] font-semibold uppercase tracking-wider text-fg-faint truncate",
                    {group.name.unwrap_or_else(|| t!("Other boards"))}
                }
                {rows}
            }
        }
    });
    rsx! {
        div { "data-testid": "trello-board-picker",
            ImportSubmenuHeader {
                icon: provider.icon.draw(),
                heading: provider.label.show(),
                trailing: busy.then(|| rsx! {
                    Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin text-fg-faint" }
                }),
            }
            if is_loading {
                div { class: "flex justify-center py-4", "data-testid": "trello-board-picker-loading",
                    Icon { icon: LOADER_CIRCLE, size: 16.0, class: "animate-spin text-fg-faint" }
                }
            }
            if let Some(load_error) = load_error() {
                p { class: "px-3 py-3 text-xs text-danger", "data-testid": "trello-board-picker-load-error",
                    {load_error}
                }
            }
            if is_empty {
                div { class: "px-3 py-3 text-sm text-fg-faint", "data-testid": "trello-board-picker-empty",
                    {t!("No open boards are visible to this token.")}
                }
            }
            if groups.len() > 0 {
                div { class: "max-h-[320px] overflow-y-auto", {groups} }
            }
            if let Some(error) = error.filter(|error| !error.is_empty()) {
                p { class: "px-3 pb-2 text-xs text-danger", "data-testid": "import-source-error", {error} }
            }
            ImportSubmenuBack { onback }
        }
    }
}
