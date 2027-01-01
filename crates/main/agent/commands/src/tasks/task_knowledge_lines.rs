//! What the Knowledge Graph knows of a task, as lines of an answer: `task-knowledge-lines.ts`.

use indexmap::IndexMap;
use kangentic_retrieval_index::search::task_knowledge::TaskKnowledge;
use kangentic_shared_domain::js::first_units;

use crate::app::{Knowledge, TaskKnowledgeRead};

pub(crate) const TASK_KNOWLEDGE_MATCH_LIMIT: usize = 5;
const KNOWLEDGE_GRAPH_SETTINGS: &str = "Settings > Knowledge Graph";

fn iso_day(iso: &str) -> &str {
    first_units(iso, 10)
}

/// `; and 3 more`, or nothing.
fn and_more(count: usize, listed: usize) -> String {
    match count.saturating_sub(listed) {
        0 => String::new(),
        more => format!("; and {more} more"),
    }
}

/// `taskKnowledgeLines`
pub(crate) fn task_knowledge_lines(
    knowledge: &TaskKnowledge,
    finished: bool,
    summaries_on: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    if finished {
        lines.push(match &knowledge.summary {
            Some(summary) => format!("  summary ({}): {}", iso_day(&summary.written_at), summary.text),
            None if summaries_on => "  summary: not written yet".to_owned(),
            None => format!(
                "  summary: none written (Task summaries are switched off in {KNOWLEDGE_GRAPH_SETTINGS})"
            ),
        });
    }
    if knowledge.commit_count > 0 {
        let commits = knowledge.commits.iter().map(|commit| {
            let (sha, day) = (first_units(&commit.sha, 10), iso_day(&commit.committed_at));
            format!("{sha} {day} {}", commit.subject)
        });
        lines.push(format!(
            "  commits linked by subject ({}, newest first): {}{}",
            knowledge.commit_count,
            commits.collect::<Vec<_>>().join("; "),
            and_more(knowledge.commit_count, knowledge.commits.len())
        ));
    } else if finished {
        lines.push("  commits: none linked to this task".to_owned());
    }
    if knowledge.changed_file_count > 0 {
        lines.push(format!(
            "  changed files ({}, most-changed first): {}{}",
            knowledge.changed_file_count,
            knowledge.changed_files.join(", "),
            and_more(knowledge.changed_file_count, knowledge.changed_files.len())
        ));
    }
    lines
}

#[derive(Debug, Default)]
pub(crate) struct KnownOfTasks {
    pub(crate) lines_by_task: IndexMap<String, Vec<String>>,
    pub(crate) notes: Vec<String>,
    pub(crate) knowledge_by_task: IndexMap<String, TaskKnowledge>,
}

/// `taskKnowledgeFor`: of the first few tasks. Each comes with whether it is finished.
pub(crate) async fn task_knowledge_for(
    source: &dyn Knowledge,
    tasks: &[(String, bool)],
) -> KnownOfTasks {
    let mut known = KnownOfTasks::default();
    if tasks.is_empty() {
        return known;
    }
    let shown = &tasks[..tasks.len().min(TASK_KNOWLEDGE_MATCH_LIMIT)];
    let ids: Vec<String> = shown.iter().map(|(id, _)| id.clone()).collect();
    let (summaries_on, mut by_task) = match source.of_tasks(&ids).await {
        TaskKnowledgeRead::IndexOn {
            summaries_on,
            by_task,
        } => (summaries_on, by_task),
        TaskKnowledgeRead::IndexOff => {
            known.notes.push(format!(
                "The Knowledge Graph index is off ({KNOWLEDGE_GRAPH_SETTINGS}), so no summary, linked commits or changed files are shown."
            ));
            return known;
        }
    };
    for (id, finished) in shown {
        let Some(knowledge) = by_task.shift_remove(id) else {
            continue;
        };
        let lines = task_knowledge_lines(&knowledge, *finished, summaries_on);
        known.knowledge_by_task.insert(id.clone(), knowledge);
        if !lines.is_empty() {
            known.lines_by_task.insert(id.clone(), lines);
        }
    }
    if tasks.len() > shown.len() {
        known.notes.push(format!(
            "Summaries, commits and changed files show for the first {TASK_KNOWLEDGE_MATCH_LIMIT} matches. Look one up by displayId for its details."
        ));
    }
    known
}
