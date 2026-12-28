use indexmap::IndexMap;
use kangentic_agent_launch::launch::*;
use kangentic_shared_types::AgentLaunchOptionInfo;

use crate::{assert_constant, each_case};

#[test]
fn names_a_version() {
    each_case("cli-version-tag", |case| {
        case.assert_returns(&cli_version_tag(
            case.argument::<Option<String>>(0).as_deref(),
        ));
    });
}

#[test]
fn finds_the_server_of_a_project() {
    each_case("resolve-execution-target", |case| {
        let (servers, execution) = (case.argument(1), case.argument(2));
        case.assert_result(&resolve_execution_target(
            &case.argument::<String>(0),
            &servers,
            &execution,
        ));
    });
}

#[test]
fn waits_between_two_looks() {
    each_case("first-message-scan", |case| {
        let delay =
            next_first_message_scan_delay_ms(case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&delay);
    });
}

#[test]
fn takes_the_users_options() {
    each_case("resolve-launch-options", |case| {
        let options: Vec<AgentLaunchOptionInfo> = case.argument(1);
        let configured: IndexMap<String, IndexMap<String, bool>> = case.argument(2);
        case.assert_returns(&resolve_launch_options(
            &case.argument::<String>(0),
            &options,
            &configured,
        ));
    });
}

#[test]
fn knows_a_plain_path() {
    each_case("is-plain-relative-path", |case| {
        case.assert_returns(&is_plain_relative_path(&case.argument::<String>(0)));
    });
}

#[test]
fn says_what_a_server_answered() {
    assert_constant(
        "server-probe-messages",
        &[
            no_server_url_status(),
            wrong_username_or_password_status(),
            wrong_password_status(),
            password_required_status(),
            server_http_error_status(503),
            server_http_error_status(1234),
            unhealthy_server_status(),
            probe_failure_status(Some("connect ECONNREFUSED")),
            probe_failure_status(None),
        ],
    );
}

#[test]
fn counts_the_calls_of_an_hour() {
    each_case("summarize-slots", |case| {
        let slots = SummarizeSlots::new();
        let calls: Vec<(f64, i64)> = case.argument(0);
        let taken: Vec<bool> = calls
            .into_iter()
            .map(|(limit, now)| slots.try_acquire(limit, now))
            .collect();
        case.assert_returns(&taken);
    });
}

#[test]
fn knows_what_an_agent_can_do() {
    each_case("workflow-agent-capability", |case| {
        let resume = ConversationResume {
            supports_caller_session_id: case.argument(3),
            captures_interactive_session_id: case.argument(4),
            creates_session_id: case.argument(5),
        };
        let facts = WorkflowAgentFacts {
            has_mcp_per_session: case.argument(0),
            mcp_misses_first_turn: case.argument(1),
            types_fresh_prompt: case.argument(2),
            resume,
        };
        case.assert_returns(&[
            can_be_workflow_agent(facts),
            can_resume_conversation_by_id(resume),
        ]);
    });
    each_case("turn-user-messages", |case| {
        case.assert_returns(&can_read_turn_user_messages(TurnMessageReading {
            parses_transcript_window: case.argument(0),
            locates_session_history_file: case.argument(1),
            reads_queued_user_messages: case.argument(2),
        }));
    });
}
