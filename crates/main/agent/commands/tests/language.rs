//! What a tool answers stays English in every language of the app. The language is one for the whole process, so this
//! test has a program of its own. It plays the recordings of the crate again, with the same made-up app.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

// The made-up app names these as the crate does.
use kangentic_agent_commands::{
    AskedMove, Caller, CapturedKit, CommandContext, CommandError, ConversationReader,
    ParsedTranscript, ProjectInMove, SavedConversation, SavedFrom, StagedAttachment, Values, app,
    describe_project_move, local_artifacts_move_refusal, move_task_to_project,
    render_structured_transcript, retrieval, run,
};

mod sessions {
    pub mod structured_transcript {
        pub use kangentic_agent_commands::ReadError;
    }
}

#[path = "../src/tests"]
mod tests {
    use kangentic_i18n::{Locale, set_language};
    use kangentic_shared_domain::workflows::refusals;

    #[expect(dead_code, reason = "this test needs less of it")]
    mod world;

    #[test]
    fn a_tool_answers_in_english_whatever_the_language_is() {
        set_language(Locale::De);
        let refusal = refusals::plan_approval_value();
        assert_ne!(
            refusal.show(),
            refusal.english(),
            "the app itself is German"
        );
        for recording in [
            "automation-runs",
            "automations",
            "column-detail",
            "prompts",
            "run-automation",
            "tasks-update",
            "usage-stats",
            "newer/workflows-read",
            "newer/workflows-run",
            "newer/workflows-save",
            "newer/workflows-tasks",
        ] {
            world::replay(recording);
        }
    }
}
