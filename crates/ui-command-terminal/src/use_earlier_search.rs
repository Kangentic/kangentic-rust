//! The search in the ended conversations: in their names at once, and in their text once the main process answers.

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::{IndexMap, IndexSet};
use kangentic_artifact_viewer::bridge::messages::sessions::SearchCommandTerminalHistory;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::js;
use kangentic_shared_types::{CommandTerminalHistoryEntry, CommandTerminalHistorySearchResult, Number};
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_hooks::reactive::{Live, Whole, use_live, use_memo_with};
use kangentic_ui_hooks::search_as_typed::SearchAsTyped;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::{Rows, Shared};
use serde::Serialize;

use crate::command_terminal_page::{CommandTerminalPage, use_command_terminal_page};
use crate::earlier_search::{EarlierMatch, HighlightedText, MatchedRange, match_earlier_entries};

/// How long the typing rests at most before the text is searched. 0.74.0 always waits for it.
const TEXT_SEARCH_REST_MS: f64 = 200.0;

/// What is searched: the project, and what is typed.
type SearchKey = (String, String);
type TextSearch = SearchAsTyped<SearchKey, Result<CommandTerminalHistorySearchResult, CaughtError>>;

/// Runs a search among the work of the page.
struct PageWork(CommandTerminalPage);

impl Spawn for PageWork {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        drop(self.0.start(work));
    }
}

/// The searches in the text of the ended conversations. The newest answer goes to `answer`.
fn text_search(page: CommandTerminalPage, answer: Live<Option<TextAnswer>>) -> TextSearch {
    let timers = Rc::clone(&page.windows.timers);
    let work = Rc::new(PageWork(page.clone()));
    let ask = move |(project_id, query): &SearchKey| {
        let asked = page.ask(SearchCommandTerminalHistory {
            project_id: project_id.clone(),
            query: query.clone(),
        });
        Box::pin(asked) as LocalBoxFuture<'static, _>
    };
    let hear = move |(project_id, query): SearchKey, result: Result<_, CaughtError>| {
        let result = result.unwrap_or(CommandTerminalHistorySearchResult {
            indexing_off: false,
            hits: Vec::new(),
        });
        answer.set(|Whole(answer)| {
            *answer = Some(TextAnswer {
                project_id,
                query,
                result,
            });
        });
    };
    SearchAsTyped::new(TEXT_SEARCH_REST_MS, timers, work, Box::new(ask), Box::new(hear))
}

#[derive(Clone, PartialEq)]
struct TextAnswer {
    project_id: String,
    query: String,
    result: CommandTerminalHistorySearchResult,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlierSearch {
    /// Whether anything is typed.
    pub active: bool,
    pub name_matches: Vec<EarlierMatch>,
    /// Rows found by their text alone.
    pub text_matches: Vec<EarlierMatch>,
    /// The text of the conversations is still searched for what is typed now.
    pub text_pending: bool,
    /// The settings keep the text of conversations out of the index.
    pub indexing_off: bool,
}

/// A place in a text, which the main process counts in whole units.
fn units(place: Number) -> usize {
    place.get() as usize
}

/// What the main process found, without the rows that already show by their name.
fn text_matches(
    answer: Option<&TextAnswer>,
    name_matches: &[EarlierMatch],
    entries: &[Shared<CommandTerminalHistoryEntry>],
) -> Vec<EarlierMatch> {
    let Some(answer) = answer else {
        return Vec::new();
    };
    let shown: IndexSet<&str> = name_matches
        .iter()
        .map(|found| found.entry.agent_session_id.as_str())
        .collect();
    let by_id: IndexMap<&str, &Shared<CommandTerminalHistoryEntry>> = entries
        .iter()
        .map(|entry| (entry.agent_session_id.as_str(), entry))
        .collect();
    let hits = answer.result.hits.iter().filter_map(|hit| {
        let id = hit.agent_session_id.as_str();
        let entry = by_id.get(id).filter(|_| !shown.contains(id))?;
        Some(EarlierMatch {
            entry: Shared::clone(entry),
            name_match: None,
            snippet: Some(HighlightedText {
                text: hit.snippet.clone(),
                range: MatchedRange {
                    match_start: units(hit.match_start),
                    match_end: units(hit.match_end),
                },
            }),
        })
    });
    hits.collect()
}

pub fn use_earlier_search(
    project_id: Option<&str>,
    entries: &Rows<CommandTerminalHistoryEntry>,
    query: &str,
) -> EarlierSearch {
    let page = use_command_terminal_page();
    let project_id = project_id.filter(|id| !id.is_empty()).map(str::to_owned);
    let trimmed = js::trim(query).to_owned();
    let answer = use_hook(Live::<Option<TextAnswer>>::default);
    let search = use_hook(|| text_search(page, answer.clone()));
    let wanted = project_id.clone().filter(|_| !trimmed.is_empty());
    let wanted = wanted.map(|project_id| (project_id, trimmed.clone()));
    use_effect_on(wanted, move |wanted| search.want(wanted.clone()));

    // An answer for the start of what is typed now stays until the next one comes.
    let is_held = |answer: &TextAnswer| {
        let typed = trimmed.to_lowercase();
        !trimmed.is_empty()
            && Some(&answer.project_id) == project_id.as_ref()
            && typed.starts_with(&answer.query.to_lowercase())
    };
    let held = use_live(&answer).filter(is_held);
    let name_matches = use_memo_with((entries.clone(), trimmed.clone()), |(entries, query)| {
        match_earlier_entries(entries, query)
    });
    let is_answered = held.as_ref().is_some_and(|answer| answer.query == trimmed);
    EarlierSearch {
        active: !trimmed.is_empty(),
        text_matches: text_matches(held.as_ref(), &name_matches, entries),
        name_matches,
        text_pending: !trimmed.is_empty() && !is_answered,
        indexing_off: is_answered && held.is_some_and(|answer| answer.result.indexing_off),
    }
}
