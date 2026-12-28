//! The ended conversations of a project, for the list below the terminals.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_artifact_viewer::bridge::messages::sessions::{
    ListCommandTerminalHistory, OnCommandTerminalHistoryChanged,
};
use kangentic_shared_types::CommandTerminalHistoryEntry;
use kangentic_ui_hooks::reactive::{Live, Whole, use_live, use_memo_with, use_store};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_stores_board::{Rows, Shared};

use crate::command_terminal_page::use_command_terminal_page;

/// The answer of the main process, and the rows that were taken away since.
#[derive(Clone, PartialEq)]
struct LoadedHistory {
    project_id: String,
    entries: Rows<CommandTerminalHistoryEntry>,
    /// The newest read when each row was taken away. A read after that one says itself whether it is gone.
    hidden: IndexMap<String, u64>,
}

#[derive(Clone, PartialEq)]
pub struct CommandTerminalHistory {
    /// The conversations that no terminal shows now.
    pub entries: Rows<CommandTerminalHistoryEntry>,
    /// Takes a row away before the main process says so.
    pub hide: Callback<String>,
}

pub fn use_command_terminal_history(project_id: Option<&str>) -> CommandTerminalHistory {
    let page = use_command_terminal_page();
    let project_id = project_id.filter(|id| !id.is_empty()).map(str::to_owned);
    let loaded = use_hook(Live::<Option<LoadedHistory>>::default);
    let newest_read = use_hook(|| Rc::new(Cell::new(0_u64)));

    use_effect_on(project_id.clone(), {
        let (page, loaded, newest_read) = (page.clone(), loaded.clone(), Rc::clone(&newest_read));
        move |project_id| {
            let project_id = project_id.clone()?;
            let life = Life::default();
            let load = {
                let (page, life, project_id) = (page.clone(), life.clone(), project_id.clone());
                move || {
                    let read = newest_read.get() + 1;
                    newest_read.set(read);
                    let answer = page.ask(ListCommandTerminalHistory {
                        project_id: project_id.clone(),
                    });
                    let (loaded, newest_read) = (loaded.clone(), Rc::clone(&newest_read));
                    let (life, project_id) = (life.clone(), project_id.clone());
                    drop(page.start(async move {
                        let Ok(entries) = answer.await else {
                            return;
                        };
                        if life.is_over() || read != newest_read.get() {
                            return;
                        }
                        loaded.set(|Whole(loaded)| {
                            let before = loaded
                                .take()
                                .filter(|before| before.project_id == project_id);
                            let mut hidden = before.map(|before| before.hidden).unwrap_or_default();
                            hidden.retain(|_, hidden_at| *hidden_at >= read);
                            *loaded = Some(LoadedHistory {
                                project_id,
                                entries: Shared::new(
                                    entries.into_iter().map(Shared::new).collect(),
                                ),
                                hidden,
                            });
                        });
                    }));
                }
            };
            load();
            let changes = page.hear(move |changed: OnCommandTerminalHistoryChanged| {
                if changed.project_id == project_id {
                    load();
                }
            });
            Some((life.end_on_drop(), changes))
        }
    });

    let live_ids = use_store(page.sessions.store(), |state| {
        let ids = state.sessions.iter().filter_map(|session| {
            let id = session.agent_session_id.clone()?;
            (!id.is_empty()).then_some(id)
        });
        ids.collect::<Vec<String>>()
    });
    let hide = use_callback({
        let loaded = loaded.clone();
        move |agent_session_id: String| {
            let newest_read = newest_read.get();
            loaded.set(|Whole(loaded)| {
                if let Some(loaded) = loaded {
                    loaded.hidden.insert(agent_session_id, newest_read);
                }
            });
        }
    });
    let entries = use_memo_with(
        (use_live(&loaded), project_id, live_ids),
        |(loaded, project_id, live_ids)| {
            let ours = |loaded: &&LoadedHistory| Some(&loaded.project_id) == project_id.as_ref();
            let Some(loaded) = loaded.as_ref().filter(ours) else {
                return Shared::default();
            };
            let live: IndexSet<&String> = live_ids.iter().collect();
            let is_shown = |entry: &&Shared<CommandTerminalHistoryEntry>| {
                !live.contains(&entry.agent_session_id)
                    && !loaded.hidden.contains_key(&entry.agent_session_id)
            };
            Shared::new(loaded.entries.iter().filter(is_shown).cloned().collect())
        },
    );
    CommandTerminalHistory { entries, hide }
}
