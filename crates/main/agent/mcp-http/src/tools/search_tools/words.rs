//! What a search over everything found, as an agent reads it.

use jiff::Timestamp;
use kangentic_retrieval_index::search::retrieval_queries::ProjectCommitHit;
use kangentic_shared_domain::js::{to_fixed, to_iso_string};
use kangentic_shared_types::{Number, SearchHit, ValueLocation};

use super::SearchScope;
use crate::js::{cut, filled};

/// The day of a moment, or `?` for one nobody knows.
pub(super) fn iso_date(moment: Option<Number>) -> String {
    let moment = moment.and_then(|moment| Timestamp::from_millisecond(moment.get() as i64).ok());
    moment.map_or_else(|| "?".to_owned(), |moment| cut(&to_iso_string(moment), 10))
}

/// The lines of the hits, by what was found.
#[derive(Default)]
struct Sections {
    tasks: Vec<String>,
    backlog: Vec<String>,
    session_events: Vec<String>,
    projects: Vec<String>,
    conversations: Vec<String>,
    commits: Vec<String>,
}

impl Sections {
    fn add(&mut self, hit: &SearchHit) {
        match hit {
            SearchHit::Task {
                project_name,
                snippet,
                task_id,
                display_id,
                task_title,
                archived,
                snippet_field,
                ..
            } => {
                let archived = if *archived { " [archived]" } else { "" };
                self.tasks.push(format!(
                    "- [#{display_id}] {task_title}{archived} (project: {project_name}, taskId: {task_id}, match: {snippet_field}) - {snippet}"
                ));
            }
            SearchHit::Backlog {
                project_name,
                snippet,
                backlog_id,
                backlog_title,
                snippet_field,
                ..
            } => self.backlog.push(format!(
                "- {backlog_title} (project: {project_name}, backlogId: {backlog_id}, match: {snippet_field}) - {snippet}"
            )),
            SearchHit::SessionEvent {
                project_name,
                snippet,
                task_id,
                task_title,
                session_id,
                agent_name,
                event_type,
                ..
            } => self.session_events.push(format!(
                "- [{event_type}] {task_title} via {agent_name} (project: {project_name}, taskId: {task_id}, sessionId: {session_id}) - {snippet}"
            )),
            SearchHit::Project {
                project_id,
                project_name,
                snippet,
                project_path,
                location,
                ..
            } => {
                let place = match location {
                    ValueLocation::Host => " on its host",
                    ValueLocation::Local => "",
                };
                self.projects.push(format!(
                    "- {project_name} (id: {project_id}, path: {project_path}{place}) - {snippet}"
                ));
            }
            SearchHit::Conversation {
                project_name,
                snippet,
                task_title,
                session_id,
                agent_name,
                turn_uuid,
                score,
                ..
            } => self.conversations.push(format!(
                "- [{}] {task_title} via {agent_name} (project: {project_name}, sessionId: {session_id}, turnUuid: {}) - {snippet}",
                to_fixed(score.get(), 3),
                turn_uuid.as_deref().unwrap_or("n/a"),
            )),
        }
    }

    fn add_commit(&mut self, hit: &ProjectCommitHit) {
        let (commit, project) = (&hit.commit, &hit.project_name);
        let from = match (commit.display_id, filled(commit.task_title.as_deref())) {
            (Some(number), Some(title)) => format!(
                "from #{number} {title} (project: {project}, taskId: {})",
                commit.task_id.as_deref().unwrap_or("null"),
            ),
            _ => format!("no task linked (project: {project})"),
        };
        self.commits.push(format!(
            "- {} {} {} - {from}",
            cut(&commit.sha, 10),
            iso_date(Some(commit.committed_ms)),
            commit.subject,
        ));
    }
}

/// `formatHits`
#[must_use]
pub fn format_hits(
    query: &str,
    hits: &[SearchHit],
    commits: &[ProjectCommitHit],
    note: Option<&str>,
    scope: SearchScope,
) -> String {
    let note = note.map_or_else(String::new, |note| format!("\n{note}"));
    if hits.is_empty() && commits.is_empty() {
        return format!("No hits matching \"{query}\".{note}");
    }
    let mut found = Sections::default();
    hits.iter().for_each(|hit| found.add(hit));
    commits.iter().for_each(|hit| found.add_commit(hit));
    let summary = format!(
        "Found {} hit(s) for \"{query}\" (scope: {}; tasks: {}, backlog: {}, session_event: {}, project: {}, conversation: {}, commit: {})",
        hits.len() + commits.len(),
        match scope {
            SearchScope::Current => "current",
            SearchScope::All => "all",
        },
        found.tasks.len(),
        found.backlog.len(),
        found.session_events.len(),
        found.projects.len(),
        found.conversations.len(),
        found.commits.len(),
    );
    let sections = [
        ("Tasks", found.tasks, ""),
        ("Backlog", found.backlog, ""),
        ("Session Events", found.session_events, ""),
        ("Projects", found.projects, ""),
        (
            "Conversations",
            found.conversations,
            "\nRead the turns around a hit with kangentic_get_transcript: { sessionId, aroundUuid: <turnUuid>, context: 3 }",
        ),
        (
            "Commits",
            found.commits,
            "\nA commit is linked to the task whose conversation first wrote its subject.",
        ),
    ];
    let sections: Vec<_> = sections
        .into_iter()
        .filter(|(_, lines, _)| !lines.is_empty())
        .map(|(title, lines, hint)| format!("## {title}\n{}{hint}", lines.join("\n")))
        .collect();
    format!("{summary}\n\n{}{note}", sections.join("\n\n"))
}
