//! What a launch printed, told as a word.

use std::rc::Rc;

use serde::Deserialize;
use serde_json::json;

use crate::reports::output_class::{
    ShellLineState, TypedInput, classify_launch_output, launch_output_detail_tags,
    line_too_long_sentence, missing_program_of, newest_line_of, other_from_of,
    shell_at_bare_prompt, shell_line_state_of, unrecognized_term_of,
};
use crate::testing::agent::FakeAgent;

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[derive(Default)]
struct Typed {
    typed_line: Option<String>,
    command_head: Option<String>,
    user_typed: bool,
    on_host: bool,
    shim_programs: Vec<String>,
}

// runs-here: it reads text only, and `OtherFrom::Shell` shares its name with a type that starts processes
#[test]
fn a_launch_dies_of_what_its_output_says() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "launch-output") {
        let text: String = case.argument(0);
        let of_each: Vec<_> = case
            .argument::<Vec<Typed>>(1)
            .iter()
            .map(|input| {
                let programs = || Rc::from(input.shim_programs.clone());
                let typed = TypedInput {
                    typed_line: input.typed_line.as_deref(),
                    typed_line_echo: None,
                    command_head: input.command_head.as_deref(),
                    user_typed: input.user_typed,
                    on_host: input.on_host,
                    shim_programs: Some(&programs),
                };
                let output_class = classify_launch_output(&text, None, None, typed);
                json!([
                    output_class,
                    launch_output_detail_tags(&text, output_class, None, typed),
                    unrecognized_term_of(&text, typed),
                    missing_program_of(&text, typed),
                ])
            })
            .collect();
        case.assert_returns(&json!([
            other_from_of(&text),
            shell_at_bare_prompt(&text),
            newest_line_of(&text, None),
            line_too_long_sentence(&text),
            of_each,
        ]));
    }
}

// runs-here: it reads text only, and `OtherFrom::Shell` shares its name with a type that starts processes
#[test]
fn an_agent_names_its_own_failures_first() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "launch-output-of-agent")
    {
        let agent: FakeAgent = case.argument(0);
        let resumed: Option<String> = case.argument(1);
        let typed = TypedInput::default();
        let output_class =
            classify_launch_output("Killed", Some(&agent), resumed.as_deref(), typed);
        case.assert_returns(&json!([
            output_class,
            launch_output_detail_tags("Killed", output_class, Some(&agent), typed),
        ]));
    }
}

/// A shell that may still run the typed line is waited on, and one that stopped short of it is not. The first taken for
/// the second ends a start that was only slow.
// runs-here: it reads text only, and `OtherFrom::Shell` shares its name with a type that starts processes
#[test]
fn a_shell_that_may_still_run_its_line_is_told_from_one_that_stopped() {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "newer/shell-line-states")
    {
        let (text, typed_line): (String, Option<String>) = (case.argument(0), case.argument(1));
        case.assert_returns(&json!([
            newest_line_of(&text, typed_line.as_deref()),
            match shell_line_state_of(&text, typed_line.as_deref()) {
                ShellLineState::Waiting => "waiting",
                ShellLineState::Stopped => "stopped",
            },
        ]));
    }
}
