//! Ranked tasks, as an agent reads them.

use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_retrieval_index::search::board_task_facts::BoardTaskFacts;
use kangentic_retrieval_index::search::query_text::PASSAGES_SHOWN;
use kangentic_retrieval_index::search::related_work::{RelatedWork, RelatedWorkTask};
use kangentic_retrieval_index::search::retrieval_queries::RankedRelatedWork;
use kangentic_shared_content::retrieval::task_fields::KnowledgeGraphTaskField;
use kangentic_shared_domain::js::{length, to_fixed};

use super::words::iso_date;
use crate::js::filled;

/// The longest a list of ranked tasks gets, in UTF-16 units.
pub const RANKED_TASKS_RESPONSE_CHARS: usize = 30_000;

/// Room for the lines after the tasks.
const TAIL_RESERVE: usize = 300;

const READ_TURNS_HINT: &str = "Read the turns around a task's best passage with kangentic_get_transcript: { sessionId, aroundUuid: <turnUuid>, context: 3 }";

/// What the board knows of a task, on one line.
#[must_use]
pub fn facts_inline(board: &BoardTaskFacts) -> String {
    let facts = board.facts();
    let shown = |field: KnowledgeGraphTaskField| {
        field
            .display(&facts, Locale::En, &TimeZone::UTC)
            .filter(|text| !text.is_empty())
    };
    let counted = |field, one: &str, many: &str| {
        let count = shown(field)?;
        let noun = if count == "1" { one } else { many };
        Some(format!("{count} {noun}"))
    };
    let lines = [
        shown(KnowledgeGraphTaskField::LinesAdded),
        shown(KnowledgeGraphTaskField::LinesRemoved),
    ];
    let lines: Vec<_> = lines.into_iter().flatten().collect();
    let parts = [
        shown(KnowledgeGraphTaskField::CostUsd),
        shown(KnowledgeGraphTaskField::Duration),
        shown(KnowledgeGraphTaskField::Tokens).map(|tokens| format!("{tokens} tokens")),
        counted(
            KnowledgeGraphTaskField::Sessions,
            "conversation",
            "conversations",
        ),
        counted(KnowledgeGraphTaskField::Files, "file", "files"),
        (!lines.is_empty()).then(|| format!("{} lines", lines.join("/"))),
        shown(KnowledgeGraphTaskField::Outcome),
        shown(KnowledgeGraphTaskField::Pr),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn name_of(task: &RelatedWorkTask) -> String {
    match task.display_id {
        Some(number) => format!("#{number} {}", task.title),
        None => format!("{} (a conversation with no task)", task.title),
    }
}

fn match_of(task: &RelatedWorkTask) -> String {
    format!(
        "strength {}, {} {}, {} to {}",
        to_fixed(task.strength, 2),
        task.matches,
        if task.matches == 1 {
            "match"
        } else {
            "matches"
        },
        iso_date(task.first_ms),
        iso_date(task.last_ms),
    )
}

/// `, taskId: t, sessionId: s, turnUuid: u`, with what is known of them.
fn ids_of(task: &RelatedWorkTask) -> String {
    let ids = [
        ("taskId", &task.task_id),
        ("sessionId", &task.session_id),
        ("turnUuid", &task.turn_uuid),
    ];
    ids.iter()
        .filter_map(|(name, id)| Some(format!(", {name}: {}", filled(id.as_deref())?)))
        .collect()
}

fn passage_of<'a>(task: &RelatedWorkTask, related: &'a RelatedWork) -> Option<&'a str> {
    filled(
        related
            .passages
            .get(&task.best_chunk_id?)
            .map(String::as_str),
    )
}

/// The ranked tasks for an agent at work: the first few with their summary and best passage, and as many of
/// the rest as fit.
#[must_use]
pub fn format_ranked_tasks_for_agents(
    header: &str,
    handed: &[RelatedWorkTask],
    ranked: &RankedRelatedWork,
) -> String {
    if handed.is_empty() {
        return format!("{header}\nNo tasks matched.");
    }
    let related = &ranked.related;
    let keyword_only = if related.semantic {
        ""
    } else {
        " Matched by keyword only, because the Knowledge Graph's local model is off or not ready."
    };
    let intro = format!(
        "{header} strength is relative to the best match (1.00), and matches counts the passages that matched. The first {PASSAGES_SHOWN} carry a summary where one was written and their best passage.{keyword_only}"
    );
    let mut blocks = Vec::new();
    let mut used = length(&intro) + TAIL_RESERVE;
    for (index, task) in handed.iter().enumerate() {
        let (name, matched) = (name_of(task), match_of(task));
        let task_id = filled(task.task_id.as_deref());
        let facts = task_id.and_then(|id| ranked.facts_by_task_id.get(id));
        let facts = facts.map(facts_inline).filter(|facts| !facts.is_empty());
        let block = if index < PASSAGES_SHOWN {
            let summary = task_id
                .and_then(|id| filled(ranked.summary_by_task_id.get(id).map(String::as_str)));
            let mut lines = vec![format!("- {name} ({matched}{})", ids_of(task))];
            lines.extend(facts.map(|facts| format!("  facts: {facts}")));
            lines.extend(summary.map(|summary| format!("  summary: {summary}")));
            lines.extend(
                passage_of(task, related).map(|passage| format!("  passage: \"{passage}\"")),
            );
            lines.join("\n")
        } else {
            let id = task_id.map_or_else(String::new, |id| format!(", taskId: {id}"));
            let facts = facts.map_or_else(String::new, |facts| format!(" - {facts}"));
            format!("- {name} ({matched}{id}){facts}")
        };
        let size = length(&block) + 1;
        if used + size > RANKED_TASKS_RESPONSE_CHARS {
            break;
        }
        used += size;
        blocks.push(block);
    }
    let hidden = match handed.len() - blocks.len() {
        0 => String::new(),
        hidden => {
            format!(
                "{hidden} more related task(s) not shown. Add words to the query to narrow it.\n"
            )
        }
    };
    format!(
        "{intro}\n\n{}\n{hidden}{READ_TURNS_HINT}",
        blocks.join("\n")
    )
}

/// The ranked tasks for an answer chat.
#[must_use]
pub fn format_related_tasks(query: &str, related: &RelatedWork) -> String {
    if related.handed.is_empty() {
        return format!("No tasks have conversations matching \"{query}\".");
    }
    let keyword_only = if related.semantic {
        ""
    } else {
        " Matched by keyword only, because the embedding layer is off."
    };
    let row = |task: &RelatedWorkTask| {
        let passage = passage_of(task, related);
        let passage = passage.map_or_else(String::new, |passage| format!(" - \"{passage}\""));
        format!(
            "- {} ({}{}){passage}",
            name_of(task),
            match_of(task),
            ids_of(task)
        )
    };
    let rows: Vec<_> = related.handed.iter().map(row).collect();
    format!(
        "{} of {} related task(s) for \"{query}\", strongest first. strength is relative to the best match (1.00), and matches counts the passages that matched.{keyword_only}\n\n{}\n{READ_TURNS_HINT}",
        related.handed.len(),
        related.ranked.len(),
        rows.join("\n"),
    )
}
