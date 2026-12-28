//! Tasks, changed files, commits and code as passages of the index, against what the original makes of them.

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_embedder::change::{
    ChangedFile, change_record_chunks, changed_files_from_chunk_texts, path_words,
    repo_relative_path,
};
use kangentic_retrieval_embedder::code::{
    code_chunks, is_indexable_code_path, names_code_identifier, split_markdown_frontmatter,
};
use kangentic_retrieval_embedder::commit::{
    commit_chunks, commit_link_phrase, commit_subject_of, parse_commit_log, subject_for_agents,
    without_trailers,
};
use kangentic_retrieval_embedder::task::{parse_labels, record_changed_ms, task_record_chunks};
use serde::Serialize;
use serde_json::json;

fn text(case: &Case, index: usize) -> String {
    case.argument::<Option<String>>(index).unwrap_or_default()
}

/// Every recorded call of a function of one text.
fn compare<Answer: Serialize>(fixture: &str, port: impl Fn(&str) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&text(&case, 0)));
    }
}

fn recorded(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

#[test]
fn finds_the_files_a_conversation_changed() {
    for case in recorded("changed-files") {
        let texts: Vec<String> = case.argument(0);
        let tools: Vec<FileChangeTool> = case.argument(1);
        let files = changed_files_from_chunk_texts(texts.iter().map(String::as_str), &tools);
        case.assert_returns(&files);
    }
}

#[test]
fn takes_a_path_from_the_repository_on() {
    for (fixture, platform) in [
        ("repo-relative-windows", Platform::Windows),
        ("repo-relative-linux", Platform::Linux),
    ] {
        for case in recorded(fixture) {
            let project: Option<String> = case.argument(1);
            case.assert_returns(&repo_relative_path(
                &text(&case, 0),
                project.as_deref(),
                platform,
            ));
        }
    }
}

#[test]
fn knows_the_words_of_a_path() {
    compare("path-words", path_words);
}

#[test]
fn makes_passages_of_changed_files() {
    for case in recorded("change-chunks") {
        let files: Vec<ChangedFile> = case.argument(0);
        case.assert_returns(&change_record_chunks(files, case.argument(1)));
    }
}

#[test]
fn reads_what_git_log_prints() {
    compare("commit-log", parse_commit_log);
}

#[test]
fn makes_a_passage_of_a_commit() {
    compare("trailers", without_trailers);
    for case in recorded("commit-chunks") {
        case.assert_returns(&commit_chunks(&case.argument(0)));
    }
}

#[test]
fn finds_a_task_by_the_start_of_a_subject() {
    compare("link-phrase", commit_link_phrase);
    compare("commit-subject", |text| {
        json!([commit_subject_of(text), subject_for_agents(text)])
    });
}

#[test]
fn leaves_out_the_files_that_explain_nothing() {
    compare("code-paths", is_indexable_code_path);
}

#[test]
fn makes_passages_of_a_file() {
    compare("frontmatter", |text| {
        let (body, description) = split_markdown_frontmatter(text);
        json!({ "body": body, "description": description })
    });
    for case in recorded("code-chunks") {
        case.assert_returns(&code_chunks(&text(&case, 0), &text(&case, 1)));
    }
}

#[test]
fn knows_a_question_about_a_name_in_the_code() {
    compare("code-identifier", names_code_identifier);
}

#[test]
fn makes_passages_of_a_task() {
    for case in recorded("task-chunks") {
        case.assert_returns(&task_record_chunks(&case.argument(0), &TimeZone::UTC));
    }
    for case in recorded("record-changed") {
        let summary_at: Option<String> = case.argument(1);
        let changed = record_changed_ms(&text(&case, 0), summary_at.as_deref(), &TimeZone::UTC);
        case.assert_returns(&changed);
    }
    for case in recorded("labels") {
        let raw: Option<String> = case.argument(0);
        case.assert_returns(&parse_labels(raw.as_deref()));
    }
}
