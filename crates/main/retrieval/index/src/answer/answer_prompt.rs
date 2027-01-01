//! What an agent is told when it answers a question from the index, and which tasks its answer names
//! (`answer-prompt.ts`).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use indexmap::IndexSet;
use jiff::Timestamp;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_content::retrieval::task_fields::{
    KnowledgeGraphTaskFacts, KnowledgeGraphTaskField,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use crate::answer::answer_tasks::{
    AnswerTaskTable, format_task_field_glossary, format_task_table, summarize_task_table,
};
use crate::search::query_text::{defuse_prompt_tags, prompt_tag_pattern};

/// The tags the prompt has. Text of the user that holds one is defused.
pub const ANSWER_PROMPT_TAGS: [&str; 6] = [
    "task_summary",
    "column_glossary",
    "task_table",
    "related_work",
    "source_code",
    "conversation_so_far",
];
/// How much of an earlier answer is told again.
const HISTORY_ANSWER_CHARS: usize = 1_200;
const RELATED_FACT_FIELDS: [KnowledgeGraphTaskField; 9] = [
    KnowledgeGraphTaskField::CostUsd,
    KnowledgeGraphTaskField::Duration,
    KnowledgeGraphTaskField::Tokens,
    KnowledgeGraphTaskField::Sessions,
    KnowledgeGraphTaskField::Files,
    KnowledgeGraphTaskField::LinesAdded,
    KnowledgeGraphTaskField::LinesRemoved,
    KnowledgeGraphTaskField::Outcome,
    KnowledgeGraphTaskField::Pr,
];

fn defuse_answer_tags(text: &str) -> String {
    static TAGS: LazyLock<JsRegex> = LazyLock::new(|| prompt_tag_pattern(&ANSWER_PROMPT_TAGS));
    defuse_prompt_tags(text, &TAGS)
}

/// A related task as the prompt shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedPromptTask {
    #[serde(rename = "ref")]
    pub reference: String,
    pub title: String,
    pub strength: f64,
    pub matches: usize,
    pub first_ms: Option<Number>,
    pub last_ms: Option<Number>,
    pub passage: Option<String>,
    pub facts: Option<KnowledgeGraphTaskFacts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodePromptPassage {
    pub path: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

/// An earlier question of the chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerHistoryTurn {
    pub question: String,
    pub answer: String,
    pub refs: Vec<String>,
}

/// The projects a question spans.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptProjects {
    pub names: Vec<String>,
    /// The project a search covers when it names none.
    pub search_default: String,
}

/// What an answer is made from.
#[derive(Clone, Copy)]
pub struct AnswerPromptContext<'a> {
    pub tasks: &'a AnswerTaskTable,
    pub now_ms: Number,
    pub related: &'a [RelatedPromptTask],
    pub history: &'a [AnswerHistoryTurn],
    /// How often the agent may search (`ANSWER_SEARCH_BUDGET`). None when it cannot.
    pub search_budget: Option<usize>,
    pub projects: Option<&'a PromptProjects>,
    /// None when the question is not asked of the source code.
    pub code: Option<&'a [CodePromptPassage]>,
}

fn search_rules(budget: usize, projects: Option<&PromptProjects>) -> Vec<String> {
    let mut rules = vec![
        "If <related_work> does not cover what the question needs, search the recorded conversations with the \
         kangentic_search tool (listed to you as mcp__kangentic__kangentic_search, the only tool you may use), \
         with mode \"hybrid\" and a query describing what you are looking for. If it misses, search again with \
         different words before concluding the conversations do not cover it. Never tell the reader you would \
         need to search: search."
            .to_owned(),
        format!(
            "You may search at most {budget} times for one question, so make each search a different angle rather \
             than a fragment of the last one, and answer from what you have once they are spent."
        ),
    ];
    if let Some(projects) = projects {
        rules.push(format!(
            "The question spans {} projects: {}. A search covers {} unless you pass project with another one's \
             name, so search each project the question needs.",
            projects.names.len(),
            defuse_answer_tags(&projects.names.join(", ")),
            defuse_answer_tags(&projects.search_default),
        ));
    }
    rules
}

const CODE_RULE: &str = "<source_code> holds the passages of the source code, as committed on the default branch, that read closest \
to the question, each under its file's path. Use them to say how something works or where it lives, and name a file by \
its path. A passage is part of a file, so never say the code lacks something because no passage shows it, and ignore \
passages that only share a word with the question. A file is not a task: an answer from the code alone ends \
\"SELECTED: none\". An answer about code says what it does and where it lives first, then goes only as far as the \
question asks. Quote a constant only when the question asks for it, and never walk through the steps one by one.";

fn sources_rule(can_search: bool, with_code: bool) -> String {
    let mut tags = vec!["<related_work>", "<task_table>"];
    if with_code {
        tags.push("<source_code>");
    }
    let sources = if can_search {
        tags.push("<conversation_so_far>");
        format!("{} and what kangentic_search returns", tags.join(", "))
    } else {
        format!("{} and <conversation_so_far>", tags.join(", "))
    };
    format!("Answer only from {sources}. Together they are the whole of what you know here.")
}

fn format_rules(context: &AnswerPromptContext<'_>) -> String {
    let with_code = context.code.is_some();
    let prefixes = context.tasks.ref_prefixes();
    let prefixes = prefixes
        .first()
        .map(|first| (*first, prefixes.get(1).copied().unwrap_or(first)));
    let mut rules = vec![
        sources_rule(context.search_budget.is_some(), with_code),
        "<related_work> is what a search of every recorded conversation and task description found for this \
         question, strongest first. Decide which of those tasks the question is really about by their titles, \
         summaries and passages, keep those, and ignore the ones that only share a word. Count and rank from them \
         together with the table."
            .to_owned(),
    ];
    if with_code {
        rules.push(CODE_RULE.to_owned());
    }
    rules.push(
        "<task_table> is complete and its numbers are exact: every task in scope is listed, and costs, durations \
         and totals are already computed. Use it for anything factual. A question the table answers needs no search."
            .to_owned(),
    );
    if let Some(budget) = context.search_budget {
        rules.extend(search_rules(budget, context.projects));
    }
    for rule in [
        "Never say the conversations do not mention something unless <related_work> and any search came back without \
         it.",
        "Commit to one answer. If the question can be read more than one way (\"biggest\" by cost, by duration or by \
         conversations), pick the reading that fits best, name its measure in a few words, and answer that one. \
         Never answer every reading and leave the reader to choose.",
        "For a count, work the number out from the table and the related work first, then state it once, as a number, \
         before naming any task. Never list tasks in the reply as a way of counting them.",
    ] {
        rules.push(rule.to_owned());
    }
    rules.push(match prefixes {
        Some((first, second)) => format!(
            "Name every task by its ref exactly as the table writes it, like {first}#561 or {second}#88, project name \
             included. The part before # is the project the task belongs to, never what the task is about. Never \
             invent a ref."
        ),
        None => {
            "Name every task by its ref exactly as the table writes it, like #561. Never invent a ref.".to_owned()
        }
    });
    rules.push(
        "Answer the way you would in a chat: a few direct sentences, no preamble, no restating the question, no \
         headings, no bold, and no list or table. The interface lists every task on your SELECTED line as a row under \
         your answer, so even when the question asks which tasks, do not list them or recite their titles. Name at \
         most three tasks in the prose, the ones that matter most, and say what connects them or sets them apart. The \
         rows show the rest."
            .to_owned(),
    );
    let code_tag = if with_code { ", <source_code>" } else { "" };
    rules.push(format!(
        "Never mention <task_table>, <related_work>{code_tag} or any tag here, and never open with \"Based on\": the \
         reader cannot see them, so start with the answer itself."
    ));
    let nothing_found = if with_code {
        "If nothing in these sources answers the question, say so in one sentence. Do not guess, and do not add \
         anything you know from outside these sources, about this code or about the world."
    } else {
        "If nothing in these sources answers the question, say so in one sentence. Do not guess, and do not answer \
         from anything you know outside these sources - not about this codebase, and not about the world."
    };
    rules.push(nothing_found.to_owned());
    rules.push(
        "End with one final line of exactly this form, naming every task your answer is about. For a count or a \
         \"which tasks\" question, name all of them, not a sample:"
            .to_owned(),
    );
    rules.push(match prefixes {
        Some((first, second)) => format!("SELECTED: {first}#564, {second}#88, {first}#573"),
        None => "SELECTED: #564, #561, #573".to_owned(),
    });
    rules
        .push("Write \"SELECTED: none\" when the answer is not about particular tasks.".to_owned());
    rules.join("\n")
}

/// The day in UTC. Empty for no time, and for one past the year 9999, which the app never writes. The original
/// has a longer year for that one.
fn iso_date(time: Option<Number>) -> String {
    let time = time.and_then(|time| Number::new(time.get().trunc()).as_i64());
    let time = time.and_then(|time| Timestamp::from_millisecond(time).ok());
    time.map(|time| js::first_units(&js::to_iso_string(time), 10).to_owned())
        .unwrap_or_default()
}

fn format_span(table: &AnswerTaskTable, now_ms: Number) -> String {
    let known = |time| {
        let date = iso_date(time);
        if date.is_empty() {
            "unknown".to_owned()
        } else {
            date
        }
    };
    let dropped = if table.dropped_tasks > 0 {
        format!(
            " The {} cheapest tasks did not fit and are absent.",
            table.dropped_tasks
        )
    } else {
        String::new()
    };
    let scope = if table.scoped {
        " The user has filtered the map, so only tasks inside that filter are listed."
    } else {
        ""
    };
    format!(
        "Today is {}. The table holds {} tasks across {} conversations, active from {} to {}.{dropped}{scope}",
        iso_date(Some(now_ms)),
        table.rows.len(),
        table.conversation_count,
        known(table.earliest_ms),
        known(table.latest_ms),
    )
}

fn cell_text(text: &str) -> String {
    js::join_spaces(&defuse_answer_tags(text)).replace('|', "/")
}

/// The text in quotes. Empty when there is none.
fn quote(text: Option<&str>) -> String {
    text.filter(|text| !text.is_empty())
        .map(|text| format!("\"{}\"", cell_text(text).replace('"', "'")))
        .unwrap_or_default()
}

#[must_use]
pub fn format_related_work(related: &[RelatedPromptTask]) -> String {
    if related.is_empty() {
        return "Nothing in the recorded conversations matched this question.".to_owned();
    }
    let fields: Vec<&str> = RELATED_FACT_FIELDS
        .iter()
        .map(|field| field.as_str())
        .collect();
    let mut lines = vec![
        "strength is how closely the task matched, relative to the best match (1.00). matches counts the passages \
         that matched, and first and last are when. The facts are the same as in <task_table>. summary says what a \
         finished task set out to do and did, where one was written. Only the strongest tasks show a passage."
            .to_owned(),
        format!(
            "ref|task|strength|matches|first|last|{}|summary|passage",
            fields.join("|")
        ),
    ];
    for task in related {
        let mut cells = vec![
            task.reference.clone(),
            cell_text(&task.title),
            js::to_fixed(task.strength, 2),
            task.matches.to_string(),
            iso_date(task.first_ms),
            iso_date(task.last_ms),
        ];
        let cell = |field: &KnowledgeGraphTaskField| {
            let facts = task.facts.as_ref();
            facts.map(|facts| field.cell(facts)).unwrap_or_default()
        };
        cells.extend(RELATED_FACT_FIELDS.iter().map(cell));
        cells.push(quote(task.summary.as_deref()));
        cells.push(quote(task.passage.as_deref()));
        lines.push(cells.join("|"));
    }
    lines.join("\n")
}

#[must_use]
pub fn format_code_passages(passages: &[CodePromptPassage]) -> String {
    if passages.is_empty() {
        return "No source code matched this question.".to_owned();
    }
    let passage = |passage: &CodePromptPassage| {
        let project = passage
            .project
            .as_deref()
            .filter(|project| !project.is_empty());
        let project = project
            .map(|project| format!("{project}: "))
            .unwrap_or_default();
        format!("--- {project}{}\n{}", passage.path, passage.text)
    };
    let passages: Vec<String> = passages.iter().map(passage).collect();
    defuse_answer_tags(&passages.join("\n\n"))
}

fn format_history(history: &[AnswerHistoryTurn]) -> String {
    let turn = |turn: &AnswerHistoryTurn| {
        let answer = if js::length(&turn.answer) > HISTORY_ANSWER_CHARS {
            format!("{}...", js::cut(&turn.answer, HISTORY_ANSWER_CHARS))
        } else {
            turn.answer.clone()
        };
        let about = if turn.refs.is_empty() {
            String::new()
        } else {
            format!("\nTasks it was about: {}", turn.refs.join(", "))
        };
        format!("Q: {}\nA: {answer}{about}", turn.question)
    };
    let turns: Vec<String> = history.iter().map(turn).collect();
    defuse_answer_tags(&turns.join("\n\n"))
}

fn code_block(code: Option<&[CodePromptPassage]>) -> String {
    code.map(|code| {
        format!(
            "\n\n<source_code>\n{}\n</source_code>",
            format_code_passages(code)
        )
    })
    .unwrap_or_default()
}

/// The first prompt of a chat.
#[must_use]
pub fn build_answer_prompt(question: &str, context: &AnswerPromptContext<'_>) -> String {
    let opening = if context.code.is_some() {
        "You are answering a question about a developer's own work, from a complete table of their tasks, the work a \
         search found related to the question, the passages of their source code closest to it, and the chat so far."
    } else {
        "You are answering a question about a developer's own past work, from a complete table of their tasks, the work \
         a search found related to the question, and the chat so far."
    };
    let history = if context.history.is_empty() {
        String::new()
    } else {
        format!(
            "\n\n<conversation_so_far>\n{}\n</conversation_so_far>",
            format_history(context.history)
        )
    };
    format!(
        "{opening}\n\n\
         <task_summary>\n{}\n\n{}\n</task_summary>\n\n\
         <column_glossary>\n{}\n</column_glossary>\n\n\
         <task_table>\n{}\n</task_table>\n\n\
         {}\n\n\
         <related_work>\n{}\n</related_work>{}{history}\n\n\
         {}\n\n\
         Question: {}",
        format_span(context.tasks, context.now_ms),
        defuse_answer_tags(&summarize_task_table(context.tasks)),
        format_task_field_glossary(Some(context.tasks)),
        defuse_answer_tags(&format_task_table(context.tasks)),
        format_rules(context),
        format_related_work(context.related),
        code_block(context.code),
        final_reminder(context.search_budget.is_some(), context.code.is_some()),
        defuse_answer_tags(js::trim(question)),
    )
}

/// The prompt of a later question to a session that already has the first one.
#[must_use]
pub fn build_follow_up_prompt(
    question: &str,
    related: &[RelatedPromptTask],
    can_search: bool,
    code: Option<&[CodePromptPassage]>,
) -> String {
    let replaced = if code.is_some() {
        "the related work and source code below replace those of earlier questions."
    } else {
        "the related work below replaces the related work of earlier questions."
    };
    format!(
        "A follow-up question in the same chat. The task table, the glossary and the rules above still apply, and \
         {replaced} Where a related task's facts differ from the table's, the related work's are newer.\n\n\
         <related_work>\n{}\n</related_work>{}\n\n\
         {}\n\n\
         Question: {}",
        format_related_work(related),
        code_block(code),
        final_reminder(can_search, code.is_some()),
        defuse_answer_tags(js::trim(question)),
    )
}

fn final_reminder(can_search: bool, with_code: bool) -> String {
    let code = if with_code {
        " Name a file by its path. An answer about code says what it does and where first, never each step."
    } else {
        ""
    };
    let search = if can_search {
        " If what you need is not here, search before saying so."
    } else {
        ""
    };
    format!(
        "Reply in two to four plain sentences. Commit to one answer: for a count, the number first; for a \
         \"biggest\" or \"most\", one measure you name, and never an \"if instead you mean\" second answer. Name at \
         most three tasks, by ref alone and never with their titles.{code} Work the answer out before you write it: \
         every word appears to the reader as you write it, so never correct yourself in the reply.{search} End with \
         the SELECTED line."
    )
}

/// The tasks an answer is about, and the answer without the line that lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnswerRefs {
    /// The keys of the tasks on the `SELECTED` line.
    pub selected: Vec<String>,
    /// The keys of the tasks the text names.
    pub mentioned: Vec<String>,
    pub text: String,
}

/// The keys of the refs in the text, each once.
fn keys_in(text: &str, resolvable: &HashMap<String, String>) -> IndexSet<String> {
    static REF: LazyLock<JsRegex> = LazyLock::new(|| {
        let source =
            r"(?<![\w#])((?:[A-Za-z0-9](?:[A-Za-z0-9-]{0,38}[A-Za-z0-9])?)?#\d{1,6}|C\d{1,4})\b";
        JsRegex::new(source, "g")
    });
    let mut keys = IndexSet::new();
    for found in REF.all(text) {
        let key = match found.split_once('#') {
            Some((prefix, number)) => {
                resolvable.get(&format!("{}#{number}", prefix.to_ascii_lowercase()))
            }
            None => resolvable.get(found),
        };
        keys.extend(key.filter(|key| !key.is_empty()).cloned());
    }
    keys
}

/// Which tasks an answer is about. `resolvable` has the key of each ref the prompt wrote. A task the text names
/// counts only when it is `trusted` or selected, because a number may stand for something else.
#[must_use]
pub fn parse_answer_refs(
    answer: &str,
    resolvable: &HashMap<String, String>,
    trusted: &HashSet<String>,
) -> AnswerRefs {
    static SELECTED: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^[ \t]*SELECTED:[ \t]*(.*)$", "im"));
    let line = SELECTED
        .captures(answer)
        .and_then(|found| Some((found.get(0)?.as_str(), found.get(1)?.as_str())));
    let (selected, text) = match line {
        // The original takes out the first text like the line, which can be one before it.
        Some((line, refs)) => (keys_in(refs, resolvable), answer.replacen(line, "", 1)),
        None => (IndexSet::new(), answer.to_owned()),
    };
    let text = text.trim_end_matches(js::is_space).to_owned();
    let mentioned = keys_in(&text, resolvable)
        .into_iter()
        .filter(|key| trusted.contains(key) || selected.contains(key))
        .collect();
    AnswerRefs {
        selected: selected.into_iter().collect(),
        mentioned,
        text,
    }
}
