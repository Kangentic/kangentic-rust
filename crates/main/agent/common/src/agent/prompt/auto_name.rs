//! `auto-name.ts`: a short title for a task, asked of an agent's CLI.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_shared_domain::js;
use regex::Regex;
use serde_json::{Map, Value};

use crate::agent::cli::cli_print::{
    CliPrintDefaults, CliPrintError, CliRuns, RunCliPrintOptions, parse_json_line,
    pick_string_field,
};
use crate::agent::lines_of;

const PROMPT_BUDGET: usize = 4000;
const OUTPUT_BUDGET: usize = 2048;
const TITLE_LIMIT: usize = 80;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// `SUMMARIZE_JSON_OUTPUT_BUDGET`: for a CLI that wraps the title in JSON.
pub const SUMMARIZE_JSON_OUTPUT_BUDGET: usize = 16 * 1024;

const SYSTEM_PROMPT_PREFIX: &str = concat!(
    "Summarize the following task description as a concise imperative title (4-8 words). ",
    "Use Title Case. No quotes, no trailing period, no markdown formatting. ",
    "Output exactly one line, the title only.\n\nTask description:\n"
);

/// `buildSummarizePrompt(input)`
#[must_use]
pub fn build_summarize_prompt(input: &str) -> String {
    format!(
        "{SYSTEM_PROMPT_PREFIX}{}",
        js::first_units(js::trim(input), PROMPT_BUDGET)
    )
}

/// `cleanSummarizeOutput(raw)`: the first line that says something, without the marks around it.
#[must_use]
pub fn clean_summarize_output(raw: &str) -> String {
    static FENCED: LazyLock<Regex> = LazyLock::new(|| crate::pattern(r"(?s)```.*?```"));
    let text = FENCED.replace_all(raw, " ").replace('`', "");
    let first_line = lines_of(&text)
        .map(js::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let cleaned = first_line
        .trim_start_matches(['\'', '"', '\u{201c}', '\u{2018}'])
        .trim_end_matches(['\'', '"', '\u{201d}', '\u{2019}'])
        .trim_start_matches(|character| "*_>-#".contains(character) || js::is_space(character))
        .trim_end_matches(|character| ".!?".contains(character) || js::is_space(character));
    let cleaned = js::trim(cleaned);
    if js::length(cleaned) <= TITLE_LIMIT {
        return cleaned.to_owned();
    }
    let cut = js::first_units(cleaned, TITLE_LIMIT);
    let cut =
        cut.trim_end_matches(|character| "-_,;:".contains(character) || js::is_space(character));
    js::trim(cut).to_owned()
}

const FINAL_MESSAGE_TYPES: [&str; 5] = ["assistant", "message", "completion", "result", "final"];

/// `extractFinalAssistantText(stdout)`: what the agent said last in a stream of JSON lines. The stream itself
/// when nothing in it can be read.
#[must_use]
pub fn extract_final_assistant_text(stdout: &str) -> String {
    let records: Vec<Map<String, Value>> = lines_of(stdout).filter_map(parse_json_line).collect();
    let is_final = |record: &&Map<String, Value>| {
        let kind = record.get("type").and_then(Value::as_str);
        kind.is_some_and(|kind| FINAL_MESSAGE_TYPES.contains(&kind))
    };
    let newest_first = || records.iter().rev();
    newest_first()
        .filter(is_final)
        .find_map(pick_assistant_text)
        .or_else(|| newest_first().find_map(pick_assistant_text))
        .unwrap_or(stdout)
        .to_owned()
}

fn pick_assistant_text(record: &Map<String, Value>) -> Option<&str> {
    ["text", "finalText", "content", "delta"]
        .into_iter()
        .find_map(|key| pick_string_field(record, key))
        .or_else(|| pick_assistant_message(record))
}

fn pick_assistant_message(record: &Map<String, Value>) -> Option<&str> {
    match record.get("message")? {
        Value::Object(inner) => {
            pick_string_field(inner, "content").or_else(|| pick_string_field(inner, "text"))
        }
        _ => pick_string_field(record, "message"),
    }
}

/// `titleFromAnswer(answer)`
///
/// # Errors
/// When nothing is left of the answer.
pub fn title_from_answer(answer: &str) -> Result<String, CliPrintError> {
    let title = clean_summarize_output(answer);
    if title.is_empty() {
        return Err(CliPrintError::EmptyOutput);
    }
    Ok(title)
}

/// `runCliPrintSummarize(options)`: [`CliRuns::run_cli_print`] for a title.
pub fn run_cli_print_summarize(
    runs: &Arc<CliRuns>,
    options: RunCliPrintOptions,
) -> impl Future<Output = Result<String, CliPrintError>> + Send + 'static {
    let defaults = CliPrintDefaults {
        timeout: DEFAULT_TIMEOUT,
        output_budget: OUTPUT_BUDGET,
        shape: clean_summarize_output,
    };
    runs.run_cli_print(options, defaults)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::{Case, load};

    fn cases(name: &str) -> impl Iterator<Item = Case> {
        load(env!("CARGO_MANIFEST_DIR"), name).into_iter()
    }

    #[test]
    fn asks_for_and_reads_a_title_as_the_original() {
        for case in cases("summarize-prompt") {
            case.assert_returns(&build_summarize_prompt(&case.argument::<String>(0)));
        }
        for case in cases("summarize-output") {
            case.assert_returns(&clean_summarize_output(&case.argument::<String>(0)));
        }
        for case in cases("final-assistant-text") {
            case.assert_returns(&extract_final_assistant_text(&case.argument::<String>(0)));
        }
        for case in cases("title-from-answer") {
            case.assert_result(&title_from_answer(&case.argument::<String>(0)));
        }
    }
}
