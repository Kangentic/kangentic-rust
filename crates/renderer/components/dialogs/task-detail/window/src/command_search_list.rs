//! The commands and skills of an agent, with a search field: `CommandSearchList.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::agent;
use kangentic_i18n::t;
use kangentic_shared_types::AgentCommand;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{LOADER_CIRCLE, SEARCH};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};

use crate::app::use_task_detail_app;

/// The commands whose name or description has the text in it, in any case.
fn matching(commands: &[AgentCommand], filter: &str) -> Vec<AgentCommand> {
    let filter = filter.to_lowercase();
    let commands = commands.iter().filter(|command| {
        command.name.to_lowercase().contains(&filter)
            || command.description.to_lowercase().contains(&filter)
    });
    commands.cloned().collect()
}

/// It fills the box around it, which gives the size. `onclose` is asked for by Escape.
#[component]
pub fn CommandSearchList(
    cwd: Option<String>,
    onselect: EventHandler<AgentCommand>,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let mut commands = use_signal(Vec::<AgentCommand>::new);
    let mut filter = use_signal(String::new);
    // One before the first row after a key down in an empty list, as in the original.
    let mut selected = use_signal(|| 0_isize);
    let mut loading = use_signal(|| true);
    let (search, list) = (use_element_ref(), use_element_ref());

    use_effect_on(cwd, move |cwd| {
        let asked = app.ask(agent::ListCommands { cwd: cwd.clone() });
        let life = Life::default();
        let ends = life.clone().end_on_drop();
        spawn(async move {
            let answer = asked.await;
            if life.is_over() {
                return;
            }
            // The list stays empty when they could not be read.
            if let Ok(found) = answer {
                commands.set(found);
            }
            loading.set(false);
        });
        ends
    });
    use_effect_on((), {
        let search = search.clone();
        move |()| {
            if let Some(search) = search.get() {
                page::focus(&search);
            }
        }
    });
    use_effect_on(selected(), {
        let list = list.clone();
        move |selected| {
            let rows = list
                .get()
                .map(|list| page::all_in(&list, "[data-command-item]"));
            let row = usize::try_from(*selected).ok().zip(rows);
            if let Some(row) = row.as_ref().and_then(|(place, rows)| rows.get(*place)) {
                page::scroll_to_nearest(row);
            }
        }
    });

    let shown = use_memo(move || matching(&commands.read(), &filter.read()));
    let keydown = move |event: KeyboardEvent| match event.key() {
        Key::ArrowDown => {
            event.prevent_default();
            let last = shown.read().len().cast_signed() - 1;
            selected.set((selected() + 1).min(last));
        }
        Key::ArrowUp => {
            event.prevent_default();
            selected.set((selected() - 1).max(0));
        }
        Key::Enter => {
            event.prevent_default();
            let place = usize::try_from(selected()).ok();
            let command = place.and_then(|place| shown.read().get(place).cloned());
            if let Some(command) = command {
                onselect.call(command);
            }
        }
        Key::Escape => {
            event.prevent_default();
            page::stop(&event);
            onclose.call(());
        }
        _ => {}
    };
    // A command and a skill can have one name. The original gives both the same key, which only warns there.
    let keys = unique_keys(shown.read().iter().map(|command| command.name.as_str()));
    rsx! {
        div { class: "flex flex-col min-h-0 h-full", onkeydown: keydown,
            div { class: "flex items-center gap-2 px-2.5 py-2 border-b border-edge flex-shrink-0",
                Icon { icon: SEARCH, size: 14.0, class: "text-fg-faint flex-shrink-0" }
                input {
                    onmounted: move |event| search.keep(&event),
                    r#type: "text",
                    placeholder: t!("Search commands & skills..."),
                    value: filter(),
                    oninput: move |event| {
                        filter.set(event.value());
                        selected.set(0);
                    },
                    class: "flex-1 min-w-0 bg-transparent text-sm text-fg placeholder-fg-faint outline-none",
                    "data-testid": "command-search-input",
                }
            }
            div { onmounted: move |event| list.keep(&event), class: "overflow-y-auto flex-1 min-h-0",
                if loading() {
                    div { class: "flex items-center justify-center py-6",
                        Icon { icon: LOADER_CIRCLE, size: 16.0, class: "text-fg-faint animate-spin" }
                    }
                } else if shown.read().is_empty() {
                    div { class: "px-3 py-6 text-center text-xs text-fg-faint", {t!("No commands or skills found")} }
                } else {
                    for ((index, command), key) in (0_isize..).zip(shown()).zip(keys) {
                        button {
                            key: "{key}",
                            "data-command-item": "true",
                            onclick: {
                                let command = command.clone();
                                move |_| onselect.call(command.clone())
                            },
                            onmouseenter: move |_| selected.set(index),
                            class: "w-full text-left px-3 py-2 transition-colors",
                            class: if index == selected() { "bg-surface-hover" },
                            div { class: "flex items-center gap-1.5 min-w-0",
                                span { class: "text-xs font-medium text-fg truncate", {command.display_name.clone()} }
                                if !command.argument_hint.is_empty() {
                                    span { class: "text-[10px] font-mono text-fg-disabled truncate", {command.argument_hint.clone()} }
                                }
                            }
                            if !command.description.is_empty() {
                                p { class: "text-[11px] text-fg-faint truncate mt-0.5", {command.description.clone()} }
                            }
                        }
                    }
                }
            }
        }
    }
}
