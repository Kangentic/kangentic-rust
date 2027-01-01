//! The table of every task that an agent answers from (`answer-tasks.ts`).

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_shared_content::retrieval::task_fields::{
    KnowledgeGraphTaskFacts, KnowledgeGraphTaskField, KnowledgeGraphTaskFieldKind, constant_fields,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    KnowledgeGraphClustering, KnowledgeGraphGranularity, KnowledgeGraphNode, Number,
};
use serde::{Deserialize, Serialize};

use crate::search::board_task_facts::BoardTaskFacts;
use crate::search::query_text::UNTITLED_CONVERSATION;

/// The most tasks a table holds. The cheapest are left out.
pub const MAX_TASK_ROWS: usize = 1_200;
/// How many values of a field the summary names.
const VALUES_NAMED: usize = 6;
const PREFIX_CHARS: usize = 32;

/// A task, or a conversation of no task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerTaskRow {
    #[serde(flatten)]
    pub facts: KnowledgeGraphTaskFacts,
    pub task_id: Option<String>,
    pub title: String,
    /// The task's id, or `conversation:` and the document's key.
    pub key: String,
    pub doc_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// What leads the ticket of a task from another project than the open one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_prefix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerTableProject {
    pub name: String,
    /// None for the open project.
    pub ref_prefix: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerTaskTable {
    pub rows: Vec<AnswerTaskRow>,
    /// How many tasks did not fit.
    pub dropped_tasks: usize,
    pub conversation_count: usize,
    /// Whether the user filtered the map, so that some tasks are left out.
    pub scoped: bool,
    pub earliest_ms: Option<Number>,
    pub latest_ms: Option<Number>,
    /// Only in a table of several projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<AnswerTableProject>>,
}

/// The time from the first activity to the last.
#[derive(Default)]
struct Span {
    earliest: Option<Number>,
    latest: Option<Number>,
}

impl Span {
    fn include(&mut self, from: Option<Number>, to: Option<Number>) {
        if let Some(from) = from
            && self.earliest.is_none_or(|earliest| from < earliest)
        {
            self.earliest = Some(from);
        }
        if let Some(to) = to
            && self.latest.is_none_or(|latest| to > latest)
        {
            self.latest = Some(to);
        }
    }
}

/// None is a number that was never recorded, which is not 0.
fn add_metric(current: Option<Number>, next: Option<Number>) -> Option<Number> {
    let Some(next) = next else {
        return current;
    };
    Some(Number::new(current.map_or(0.0, Number::get) + next.get()))
}

/// The dearest first, and only as many as fit. Also how many did not.
fn dearest(mut rows: Vec<AnswerTaskRow>) -> (Vec<AnswerTaskRow>, usize) {
    let cost = |row: &AnswerTaskRow| row.facts.cost_usd.map_or(0.0, Number::get);
    rows.sort_by(|left, right| cost(right).total_cmp(&cost(left)));
    let dropped = rows.len().saturating_sub(MAX_TASK_ROWS);
    rows.truncate(MAX_TASK_ROWS);
    (rows, dropped)
}

fn region_label(
    clustering: Option<&KnowledgeGraphClustering>,
    node: &KnowledgeGraphNode,
) -> Option<String> {
    let clustering = clustering?;
    let cluster = node.clusters.get(&clustering.granularity)?;
    let region = clustering
        .regions
        .iter()
        .rfind(|region| region.id == *cluster)?;
    Some(region.label.clone())
}

fn row_of(node: &KnowledgeGraphNode, key: String, region: Option<String>) -> AnswerTaskRow {
    AnswerTaskRow {
        facts: KnowledgeGraphTaskFacts {
            display_id: node.display_id,
            sessions: Some(Number::new(1.0)),
            cost_usd: node.cost_usd,
            duration_ms: node.duration_ms,
            tokens: node.tokens,
            outcome: node.outcome,
            last_activity_ms: node.last_activity_ms,
            region,
            agent: node.agent.clone(),
            model: node.model.clone(),
            ..KnowledgeGraphTaskFacts::default()
        },
        task_id: node.task_id.clone(),
        title: node
            .title
            .clone()
            .unwrap_or_else(|| UNTITLED_CONVERSATION.to_owned()),
        key,
        doc_keys: vec![node.doc_key.clone()],
        project_id: None,
        ref_prefix: None,
    }
}

/// Adds another conversation of the same task.
fn add_node(row: &mut AnswerTaskRow, node: &KnowledgeGraphNode, region: Option<String>) {
    let facts = &mut row.facts;
    facts.sessions = add_metric(facts.sessions, Some(Number::new(1.0)));
    row.doc_keys.push(node.doc_key.clone());
    facts.cost_usd = add_metric(facts.cost_usd, node.cost_usd);
    facts.duration_ms = add_metric(facts.duration_ms, node.duration_ms);
    facts.tokens = add_metric(facts.tokens, node.tokens);
    if let Some(at) = node.last_activity_ms
        && facts.last_activity_ms.is_none_or(|last| at > last)
    {
        facts.last_activity_ms = Some(at);
        facts.model.clone_from(&node.model);
        facts.agent.clone_from(&node.agent);
    }
    facts.outcome = facts.outcome.or(node.outcome);
    facts.display_id = facts.display_id.or(node.display_id);
    if facts.region.is_none() {
        facts.region = region;
    }
}

/// The tasks of a project, from the conversations on its map and from its board. With `scope_doc_keys` only
/// those conversations count, and no task of the board that has none.
#[must_use]
pub fn build_answer_task_table(
    nodes: &[KnowledgeGraphNode],
    clusterings: &[KnowledgeGraphClustering],
    granularity: KnowledgeGraphGranularity,
    scope_doc_keys: Option<&HashSet<String>>,
    board_tasks: &[BoardTaskFacts],
) -> AnswerTaskTable {
    let clustering = clusterings
        .iter()
        .find(|entry| entry.granularity == granularity)
        .or_else(|| clusterings.first());
    let mut by_task: IndexMap<String, AnswerTaskRow> = IndexMap::new();
    let mut span = Span::default();
    let mut conversation_count = 0;
    for node in nodes {
        if scope_doc_keys.is_some_and(|scope| !scope.contains(&node.doc_key)) {
            continue;
        }
        conversation_count += 1;
        span.include(node.last_activity_ms, node.last_activity_ms);
        let key = node
            .task_id
            .clone()
            .unwrap_or_else(|| format!("conversation:{}", node.doc_key));
        let region = region_label(clustering, node);
        match by_task.get_mut(&key) {
            Some(row) => add_node(row, node, region),
            None => {
                by_task.insert(key.clone(), row_of(node, key, region));
            }
        }
    }
    let board_by_task: HashMap<&str, &BoardTaskFacts> = board_tasks
        .iter()
        .map(|task| (task.task_id.as_str(), task))
        .collect();
    for row in by_task.values_mut() {
        let Some(board) = row.task_id.as_deref().and_then(|id| board_by_task.get(id)) else {
            continue;
        };
        row.facts.files_changed = board.files_changed;
        row.facts.lines_added = board.lines_added;
        row.facts.lines_removed = board.lines_removed;
        row.facts.pr_number = board.pr_number;
        row.facts.pr_state.clone_from(&board.pr_state);
    }
    if scope_doc_keys.is_none() {
        for task in board_tasks {
            if by_task.contains_key(&task.task_id) {
                continue;
            }
            let row = AnswerTaskRow {
                facts: task.facts(),
                task_id: Some(task.task_id.clone()),
                title: task.title.clone(),
                key: task.task_id.clone(),
                doc_keys: Vec::new(),
                project_id: None,
                ref_prefix: None,
            };
            by_task.insert(task.task_id.clone(), row);
            span.include(task.last_activity_ms, task.last_activity_ms);
        }
    }
    let (rows, dropped_tasks) = dearest(by_task.into_values().collect());
    AnswerTaskTable {
        rows,
        dropped_tasks,
        conversation_count,
        scoped: scope_doc_keys.is_some(),
        earliest_ms: span.earliest,
        latest_ms: span.latest,
        projects: None,
    }
}

/// How an answer names the task in this row: its ticket, or `C` and a number for a conversation of no task.
#[must_use]
pub fn task_ref(display_id: Option<Number>, ref_prefix: Option<&str>, index: usize) -> String {
    display_id.map_or_else(
        || format!("C{}", index + 1),
        |id| format!("{}#{id}", ref_prefix.unwrap_or_default()),
    )
}

fn row_ref((index, row): (usize, &AnswerTaskRow)) -> String {
    task_ref(row.facts.display_id, row.ref_prefix.as_deref(), index)
}

/// A short name for a project that no other project in the table has.
#[must_use]
pub fn ref_prefix_for(name: &str, taken: &HashSet<String>) -> String {
    let lowercase = name.to_lowercase();
    let words: Vec<&str> = lowercase
        .split(|character: char| !matches!(character, 'a'..='z' | '0'..='9'))
        .filter(|word| !word.is_empty())
        .collect();
    let mut base = words.join("-");
    base.truncate(PREFIX_CHARS);
    let base = match base.trim_end_matches('-') {
        "" => "project",
        base => base,
    };
    if !taken.contains(base) {
        return base.to_owned();
    }
    let mut suffix = 2;
    loop {
        let name = format!("{base}-{suffix}");
        if !taken.contains(&name) {
            return name;
        }
        suffix += 1;
    }
}

/// A project's table before it joins the others.
#[derive(Debug, Clone, PartialEq)]
pub struct AnswerTablePart {
    pub table: AnswerTaskTable,
    pub project_id: String,
    pub name: String,
    pub ref_prefix: Option<String>,
}

#[must_use]
pub fn merge_answer_task_tables(parts: &[AnswerTablePart]) -> AnswerTaskTable {
    let mut rows = Vec::new();
    let mut span = Span::default();
    for part in parts {
        rows.extend(part.table.rows.iter().map(|row| {
            AnswerTaskRow {
                project_id: Some(part.project_id.clone()),
                ref_prefix: filled(part.ref_prefix.as_ref())
                    .or(row.ref_prefix.as_ref())
                    .cloned(),
                ..row.clone()
            }
        }));
        span.include(part.table.earliest_ms, part.table.latest_ms);
    }
    let (rows, dropped) = dearest(rows);
    AnswerTaskTable {
        rows,
        dropped_tasks: dropped
            + parts
                .iter()
                .map(|part| part.table.dropped_tasks)
                .sum::<usize>(),
        conversation_count: parts.iter().map(|part| part.table.conversation_count).sum(),
        scoped: parts.iter().any(|part| part.table.scoped),
        earliest_ms: span.earliest,
        latest_ms: span.latest,
        projects: Some(
            parts
                .iter()
                .map(|part| AnswerTableProject {
                    name: part.name.clone(),
                    ref_prefix: part.ref_prefix.clone(),
                })
                .collect(),
        ),
    }
}

fn filled(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

impl AnswerTaskTable {
    /// The short names of the projects that have one.
    pub(crate) fn ref_prefixes(&self) -> Vec<&str> {
        let projects = self.projects.iter().flatten();
        projects
            .filter_map(|project| filled(project.ref_prefix.as_ref()))
            .map(String::as_str)
            .collect()
    }

    /// The fields that say the same for every task.
    fn constant_fields(&self) -> Vec<KnowledgeGraphTaskField> {
        let facts: Vec<KnowledgeGraphTaskFacts> =
            self.rows.iter().map(|row| row.facts.clone()).collect();
        constant_fields(&facts)
    }
}

/// One line for each task, without the fields that are the same for all.
#[must_use]
pub fn format_task_table(table: &AnswerTaskTable) -> String {
    let constant = table.constant_fields();
    let columns: Vec<KnowledgeGraphTaskField> = KnowledgeGraphTaskField::ALL
        .iter()
        .copied()
        .filter(|field| !constant.contains(field) && *field != KnowledgeGraphTaskField::Ticket)
        .collect();
    let mut lines = vec!["ref|task".to_owned()];
    for field in &columns {
        lines[0].push('|');
        lines[0].push_str(field.as_str());
    }
    for (index, row) in table.rows.iter().enumerate() {
        let title = js::join_spaces(&row.title).replace('|', "/");
        let mut line = format!("{}|{title}", row_ref((index, row)));
        for field in &columns {
            line.push('|');
            line.push_str(&field.cell(&row.facts));
        }
        lines.push(line);
    }
    lines.join("\n")
}

fn sum_of(rows: &[AnswerTaskRow], field: KnowledgeGraphTaskField) -> Option<Number> {
    rows.iter()
        .filter_map(|row| field.sort_value(&row.facts))
        .fold(None, |total, value| add_metric(total, Some(value)))
}

fn top_refs(rows: &[AnswerTaskRow], field: KnowledgeGraphTaskField) -> String {
    let mut ranked: Vec<(f64, String)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            Some((field.sort_value(&row.facts)?.get(), row_ref((index, row))))
        })
        .collect();
    ranked.sort_by(|left, right| right.0.total_cmp(&left.0));
    let refs: Vec<String> = ranked.into_iter().take(5).map(|(_, name)| name).collect();
    refs.join(" ")
}

/// A total as the field writes it.
fn total_cell(field: KnowledgeGraphTaskField, total: Number) -> String {
    let mut facts = KnowledgeGraphTaskFacts::default();
    match field {
        KnowledgeGraphTaskField::CostUsd => facts.cost_usd = Some(total),
        KnowledgeGraphTaskField::Duration => facts.duration_ms = Some(total),
        KnowledgeGraphTaskField::Tokens => facts.tokens = Some(total),
        KnowledgeGraphTaskField::Sessions => facts.sessions = Some(total),
        KnowledgeGraphTaskField::Files => facts.files_changed = Some(total),
        KnowledgeGraphTaskField::LinesAdded => facts.lines_added = Some(total),
        KnowledgeGraphTaskField::LinesRemoved => facts.lines_removed = Some(total),
        _ => {}
    }
    field.cell(&facts)
}

fn cell_or_none(field: KnowledgeGraphTaskField, row: &AnswerTaskRow) -> String {
    let cell = field.cell(&row.facts);
    if cell.is_empty() {
        "(none)".to_owned()
    } else {
        cell
    }
}

fn numbers_line(rows: &[AnswerTaskRow], field: KnowledgeGraphTaskField) -> Option<String> {
    let mut parts = Vec::new();
    if field.kind() == KnowledgeGraphTaskFieldKind::Measure
        && let Some(total) = sum_of(rows, field)
    {
        parts.push(format!("total {}", total_cell(field, total)));
    }
    let head = top_refs(rows, field);
    if !head.is_empty() {
        parts.push(format!("highest first {head}"));
    }
    (!parts.is_empty()).then(|| format!("{field}: {}", parts.join(", ")))
}

fn values_line(rows: &[AnswerTaskRow], field: KnowledgeGraphTaskField) -> String {
    let mut counts: IndexMap<String, Vec<String>> = IndexMap::new();
    for (index, row) in rows.iter().enumerate() {
        let refs = counts.entry(cell_or_none(field, row)).or_default();
        refs.push(row_ref((index, row)));
    }
    counts.sort_by(|_, left, _, right| right.len().cmp(&left.len()));
    let mut rendered: Vec<String> = counts
        .iter()
        .take(VALUES_NAMED)
        .map(|(value, refs)| {
            if refs.len() <= 4 {
                format!("{value} ({})", refs.join(" "))
            } else {
                format!("{value} {}", refs.len())
            }
        })
        .collect();
    if counts.len() > VALUES_NAMED {
        rendered.push(format!("+{} more", counts.len() - VALUES_NAMED));
    }
    format!("{field}: {}", rendered.join(", "))
}

/// The totals and the extremes of the table, so that an agent need not add up.
#[must_use]
pub fn summarize_task_table(table: &AnswerTaskTable) -> String {
    let rows = &table.rows;
    let Some(first) = rows.first() else {
        return "No tasks are indexed for this project.".to_owned();
    };
    let mut lines = vec![format!("tasks: {}", rows.len())];
    lines.extend(summarize_projects(table));
    let constant = table.constant_fields();
    for field in KnowledgeGraphTaskField::ALL.iter().copied() {
        if field == KnowledgeGraphTaskField::Ticket {
            continue;
        }
        if constant.contains(&field) {
            let value = cell_or_none(field, first);
            lines.push(format!("{field}: {value} for all {}", rows.len()));
        } else if field.kind() == KnowledgeGraphTaskFieldKind::Dimension {
            lines.push(values_line(rows, field));
        } else {
            lines.extend(numbers_line(rows, field));
        }
    }
    lines.join("\n")
}

fn summarize_projects(table: &AnswerTaskTable) -> Option<String> {
    let projects = table
        .projects
        .as_ref()
        .filter(|projects| projects.len() >= 2)?;
    let mut by_prefix: HashMap<&str, (usize, Option<Number>)> = HashMap::new();
    for row in &table.rows {
        let entry = by_prefix
            .entry(row.ref_prefix.as_deref().unwrap_or_default())
            .or_default();
        entry.0 += 1;
        entry.1 = add_metric(entry.1, row.facts.cost_usd);
    }
    let part = |project: &AnswerTableProject| {
        let prefix = project.ref_prefix.as_deref().unwrap_or_default();
        let (tasks, cost) = by_prefix.get(prefix).copied().unwrap_or_default();
        let cost = cost.map_or_else(String::new, |cost| {
            format!(
                " cost_usd {}",
                total_cell(KnowledgeGraphTaskField::CostUsd, cost)
            )
        });
        format!("{} {tasks} tasks{cost}, written {prefix}#N", project.name)
    };
    let parts: Vec<String> = projects.iter().map(part).collect();
    Some(format!("projects: {}", parts.join("; ")))
}

/// What each column means.
#[must_use]
pub fn format_task_field_glossary(table: Option<&AnswerTaskTable>) -> String {
    let mut lines = vec![format!(
        "ref - {} C1, C2 and so on are conversations with no board task.",
        describe_ref(table)
    )];
    for field in KnowledgeGraphTaskField::ALL.iter().copied() {
        if field != KnowledgeGraphTaskField::Ticket {
            lines.push(format!("{field} - {}", field.describe()));
        }
    }
    lines.join("\n")
}

fn describe_ref(table: Option<&AnswerTaskTable>) -> String {
    let prefixes = table.map(AnswerTaskTable::ref_prefixes).unwrap_or_default();
    let written = match prefixes[..] {
        [] => {
            return "the task's board ticket, written #529, which is how to name a task in the answer."
                .to_owned();
        }
        [only] => format!("{only}#88"),
        [first, second, ..] => format!("{first}#529 or {second}#88"),
    };
    let has_bare = table
        .and_then(|table| table.projects.as_ref())
        .is_some_and(|projects| projects.len() > prefixes.len());
    let whose = if has_bare {
        "the task's board ticket, written #529 for the open project. A task from another project"
    } else {
        "the task's board ticket. Every task"
    };
    format!(
        "{whose} leads with its project's short name, written {written}. Ticket numbers repeat between projects, \
         so always write the ref whole: it is how to name a task in the answer."
    )
}
