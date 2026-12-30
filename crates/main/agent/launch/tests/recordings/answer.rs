use kangentic_agent_launch::answer::*;
use kangentic_shared_types::AgentCallUsage;
use serde_json::{Map, Value, json};

use crate::{assert_constant, each_case};

/// The thoughts of a model are no part of what it answers.
#[test]
fn leaves_out_a_part_of_a_message_it_does_not_show() {
    let line = json!({ "type": "assistant", "message": { "content": [
        { "type": "thinking", "text": "hmm" },
        { "type": "text", "text": "Yes." },
    ] } })
    .to_string();
    let shown = AnswerStreamEvent::Text {
        text: "Yes.".to_owned(),
    };
    assert_eq!(AnswerStreamReducer::default().read(&line), [shown]);
    assert_eq!(extract_streamed_answer(&line, |_| {}).unwrap(), "Yes.");
}

#[test]
fn reads_an_answer_while_it_is_written() {
    assert_constant(
        "answer-budgets",
        &(
            ANSWER_TIMEOUT_MS,
            ANSWER_STREAM_OUTPUT_BUDGET,
            ANSWER_JSON_OUTPUT_BUDGET,
        ),
    );
    assert_eq!(
        ANSWER_DEFAULTS.timeout.as_millis(),
        u128::from(ANSWER_TIMEOUT_MS)
    );
    assert_eq!(ANSWER_DEFAULTS.output_budget * 2, ANSWER_JSON_OUTPUT_BUDGET);
    each_case("answer-stream", |case| {
        let mut reducer = AnswerStreamReducer::default();
        let lines: Vec<String> = case.argument(0);
        let events: Vec<_> = lines.iter().map(|line| reducer.read(line)).collect();
        case.assert_returns(&events);
    });
    each_case("answer-stream-lines", |case| {
        let mut stream = StreamLines::default();
        let mut push = |chunk: &String| {
            let mut lines = Vec::new();
            stream.push(chunk, |line| lines.push(line.to_owned()));
            lines
        };
        let chunks: Vec<String> = case.argument(0);
        case.assert_returns(&chunks.iter().map(&mut push).collect::<Vec<_>>());
    });
}

fn outcome(answer: Result<String, AnswerFailed>, usage: &[AgentCallUsage]) -> Value {
    match answer {
        Ok(answer) => json!({ "answer": answer, "usage": usage }),
        Err(failed) => json!({ "failed": failed.to_string(), "usage": usage }),
    }
}

#[test]
fn takes_the_answer_out_of_the_output() {
    each_case("answer-usage", |case| {
        case.assert_returns(&usage_from_result_record(
            &case.argument::<Map<String, Value>>(0),
        ));
    });
    each_case("answer-json-result", |case| {
        let mut seen = Vec::new();
        let answer = extract_json_result(&case.argument::<String>(0), |usage| seen.push(usage));
        case.assert_returns(&outcome(answer, &seen));
    });
    each_case("answer-streamed", |case| {
        let mut seen = Vec::new();
        let answer = extract_streamed_answer(&case.argument::<String>(0), |usage| seen.push(usage));
        case.assert_returns(&outcome(answer, &seen));
    });
    each_case("answer-last-turn", |case| {
        case.assert_result(&extract_last_turn_answer(&case.argument::<String>(0)));
    });
    each_case("answer-clean", |case| {
        case.assert_returns(&(ANSWER_DEFAULTS.shape)(&case.argument::<String>(0)));
    });
}
