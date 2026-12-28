//! How many automations a column runs, in the tip of its header.

use kangentic_i18n::t;
use kangentic_shared_types::DEFAULT_AGENT;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::board::{AutomationCounts, select_automation_counts};
use kangentic_ui_stores_board::screen::{BOARD, use_shown};

use crate::board_page::use_board_page;

/// Which moments have automations decides the sentence, so that a translator sees each one whole.
fn automations_run_sentence(counts: AutomationCounts) -> Option<String> {
    let AutomationCounts {
        enter,
        turn_end,
        exit,
    } = counts;
    let total = enter + turn_end + exit;
    #[rustfmt::skip]
    let sentence = match (enter > 0, turn_end > 0, exit > 0) {
        (false, false, false) => return None,
        (true, true, true) => t!("{total, plural, one {# automation runs here: {enterCount} on enter, {turnEndCount} at a turn end, {exitCount} on exit} other {# automations run here: {enterCount} on enter, {turnEndCount} at a turn end, {exitCount} on exit}}", total = total, enterCount = enter, turnEndCount = turn_end, exitCount = exit),
        (true, true, false) => t!("{total, plural, one {# automation runs here: {enterCount} on enter, {turnEndCount} at a turn end} other {# automations run here: {enterCount} on enter, {turnEndCount} at a turn end}}", total = total, enterCount = enter, turnEndCount = turn_end),
        (true, false, true) => t!("{total, plural, one {# automation runs here: {enterCount} on enter, {exitCount} on exit} other {# automations run here: {enterCount} on enter, {exitCount} on exit}}", total = total, enterCount = enter, exitCount = exit),
        (false, true, true) => t!("{total, plural, one {# automation runs here: {turnEndCount} at a turn end, {exitCount} on exit} other {# automations run here: {turnEndCount} at a turn end, {exitCount} on exit}}", total = total, turnEndCount = turn_end, exitCount = exit),
        (true, false, false) => t!("{total, plural, one {# automation runs here: {enterCount} on enter} other {# automations run here: {enterCount} on enter}}", total = total, enterCount = enter),
        (false, true, false) => t!("{total, plural, one {# automation runs here: {turnEndCount} at a turn end} other {# automations run here: {turnEndCount} at a turn end}}", total = total, turnEndCount = turn_end),
        (false, false, true) => t!("{total, plural, one {# automation runs here: {exitCount} on exit} other {# automations run here: {exitCount} on exit}}", total = total, exitCount = exit),
    };
    Some(sentence)
}

/// `useColumnAutomationSentence`: `None` for a column that runs none.
#[must_use]
pub fn use_column_automation_sentence(swimlane_id: &str) -> Option<String> {
    let page = use_board_page();
    let agents = use_store(page.configs.store(), |state| state.agent_list.clone());
    let default_agent = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref()?;
        Some(project.default_agent.clone())
    });
    let default_agent = default_agent.unwrap_or_else(|| DEFAULT_AGENT.to_owned());
    let of = (swimlane_id.to_owned(), agents, default_agent, page);
    let counts = use_shown(
        &BOARD,
        of,
        |board, (swimlane_id, agents, default_agent, page)| {
            select_automation_counts(board, swimlane_id, |automations, lane| {
                let agent_name = lane.agent_override.as_ref().unwrap_or(default_agent);
                let agent = agents.iter().find(|agent| agent.name == *agent_name);
                page.others.runnable_automation_counts(
                    automations,
                    lane,
                    agent.and_then(|agent| agent.reports_turn_end),
                    agent.and_then(|agent| agent.reports_user_messages),
                )
            })
        },
    );
    automations_run_sentence(counts)
}

/// The two lines of a column header's tip. An empty label keeps it shut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnHeaderTip {
    pub label: String,
    pub detail: Option<String>,
}

#[must_use]
pub fn column_header_tip(
    description: Option<&str>,
    automation_sentence: Option<String>,
) -> ColumnHeaderTip {
    match description.filter(|text| !text.is_empty()) {
        Some(text) => ColumnHeaderTip {
            label: text.to_owned(),
            detail: automation_sentence,
        },
        None => ColumnHeaderTip {
            label: automation_sentence.unwrap_or_default(),
            detail: None,
        },
    }
}
