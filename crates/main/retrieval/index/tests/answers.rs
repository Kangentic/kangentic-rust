//! What an agent is told when it answers from the index, and which tasks its answer names, against recordings
//! of the original.

use std::collections::{HashMap, HashSet};

use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::answer::answer_prompt::{
    AnswerHistoryTurn, AnswerPromptContext, CodePromptPassage, PromptProjects, RelatedPromptTask,
    build_answer_prompt, build_follow_up_prompt, format_code_passages, format_related_work,
    parse_answer_refs,
};
use kangentic_retrieval_index::answer::answer_tasks::{
    AnswerTablePart, AnswerTaskRow, AnswerTaskTable, build_answer_task_table,
    format_task_field_glossary, format_task_table, merge_answer_task_tables, ref_prefix_for,
    summarize_task_table, task_ref,
};
use kangentic_retrieval_index::search::board_task_facts::BoardTaskFacts;
use kangentic_shared_types::{
    KnowledgeGraphClustering, KnowledgeGraphGranularity, KnowledgeGraphNode, Number,
};
use serde::Deserialize;
use serde_json::{Value, json};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    nodes: Vec<KnowledgeGraphNode>,
    clusterings: Vec<KnowledgeGraphClustering>,
    granularity: KnowledgeGraphGranularity,
    scope: Option<HashSet<String>>,
    board: Vec<BoardTaskFacts>,
    name: String,
    ref_prefix: Option<String>,
}

/// The table of one project, or the one of them all.
fn table_of(parts: Vec<Part>) -> AnswerTaskTable {
    let alone = parts.len() == 1;
    let mut parts: Vec<AnswerTablePart> = parts
        .into_iter()
        .enumerate()
        .map(|(index, part)| AnswerTablePart {
            table: build_answer_task_table(
                &part.nodes,
                &part.clusterings,
                part.granularity,
                part.scope.as_ref(),
                &part.board,
            ),
            project_id: format!("p{index}"),
            name: part.name,
            ref_prefix: part.ref_prefix,
        })
        .collect();
    if alone {
        parts.remove(0).table
    } else {
        merge_answer_task_tables(&parts)
    }
}

fn plain_row(row: &AnswerTaskRow) -> Value {
    let facts = &row.facts;
    let first = json!([
        facts.display_id,
        facts.sessions,
        facts.cost_usd,
        facts.duration_ms,
        facts.tokens,
        facts.outcome,
        facts.last_activity_ms,
        facts.region,
        facts.agent,
        facts.model,
        facts.files_changed,
        facts.lines_added,
        facts.lines_removed,
        facts.pr_number,
        facts.pr_state,
    ]);
    json!([
        row.key,
        row.task_id,
        row.doc_keys,
        row.title,
        row.project_id,
        row.ref_prefix,
        first
    ])
}

#[test]
fn tables_every_task_as_the_original() {
    for case in cases("answer-tables") {
        let table = table_of(case.argument(0));
        let refs: Vec<String> = table
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| task_ref(row.facts.display_id, row.ref_prefix.as_deref(), index))
            .collect();
        let mut plain = json!(table);
        plain["rows"] = table.rows.iter().map(plain_row).collect();
        case.assert_returns(&json!({
            "table": plain,
            "refs": refs,
            "text": format_task_table(&table),
            "summary": summarize_task_table(&table),
            "glossary": format_task_field_glossary(Some(&table)),
        }));
    }
    for case in cases("glossary-alone") {
        case.assert_returns(&format_task_field_glossary(None));
    }
    for case in cases("ref-prefix") {
        case.assert_returns(&ref_prefix_for(
            &case.argument::<String>(0),
            &case.argument(1),
        ));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Context {
    #[serde(default)]
    now_ms: Option<Number>,
    related: Vec<RelatedPromptTask>,
    #[serde(default)]
    history: Vec<AnswerHistoryTurn>,
    can_search: bool,
    projects: Option<PromptProjects>,
    code: Option<Vec<CodePromptPassage>>,
}

#[test]
fn tells_an_agent_what_the_original_tells_it() {
    let budget: Vec<Case> = cases("search-budget");
    let search_budget = 4;
    budget[0].assert_returns(&search_budget);
    for case in cases("answer-prompts") {
        let table = table_of(case.argument(1));
        let context: Context = case.argument(2);
        let prompt = build_answer_prompt(
            &case.argument::<String>(0),
            &AnswerPromptContext {
                tasks: &table,
                now_ms: context.now_ms.unwrap_or(Number::ZERO),
                related: &context.related,
                history: &context.history,
                search_budget: context.can_search.then_some(search_budget),
                projects: context.projects.as_ref(),
                code: context.code.as_deref(),
            },
        );
        case.assert_returns(&prompt);
    }
    for case in cases("follow-up-prompts") {
        let context: Context = case.argument(1);
        case.assert_returns(&build_follow_up_prompt(
            &case.argument::<String>(0),
            &context.related,
            context.can_search,
            context.code.as_deref(),
        ));
    }
    for case in cases("prompt-parts") {
        let (related, code): (Vec<_>, Vec<_>) = (case.argument(0), case.argument(1));
        case.assert_returns(&[format_related_work(&related), format_code_passages(&code)]);
    }
}

#[test]
fn reads_the_tasks_an_answer_names_as_the_original() {
    let resolvable: HashMap<String, String> = [
        ("#378", "t378"),
        ("#377", "t377"),
        ("#2", "t2"),
        ("C4", "c4"),
        ("#88", "open88"),
        ("mobile-app#88", "mobile88"),
        ("#7", ""),
    ]
    .map(|(name, key)| (name.to_owned(), key.to_owned()))
    .into();
    let trusted: HashSet<String> = ["t378", "t377", "c4", "open88", "mobile88"]
        .map(str::to_owned)
        .into();
    for case in cases("answer-refs") {
        case.assert_returns(&parse_answer_refs(
            &case.argument::<String>(0),
            &resolvable,
            &trusted,
        ));
    }
}
