//! `program-status-parser.ts`: what Codex says about itself in its terminal, from 0.171.0 on.
//!
//! A record with no `id` is about the session. One with an `id` is about a dialog Codex shows before the session
//! starts, and stays `blocked` until the same `id` is cleared.

use std::cmp::Ordering;

use kangentic_agent_launch::launch::cli_version_tag;
use kangentic_agent_launch::terminal::{
    ProgramStatusParser, ProgramStatusParserOptions, program_status_records,
};
use kangentic_shared_domain::release::compare_versions;
use kangentic_shared_types::{AgentStartupScreen, PermissionWaitKind};

use crate::shared::js_regex;

const DIALOG_SCREENS: [(&str, AgentStartupScreen); 2] = [
    ("startup/trust", AgentStartupScreen::TrustPrompt),
    ("startup/hooks", AgentStartupScreen::HooksReview),
];

/// The first release that writes the records.
const RECORDS_SINCE: &str = "0.171.0";

/// `new CodexProgramStatusParser()`: one for each session.
#[must_use]
pub fn codex_program_status_parser() -> ProgramStatusParser {
    let wait_kinds = [
        ("question", PermissionWaitKind::Question),
        ("permission", PermissionWaitKind::Approval),
    ];
    let settled_states = ["idle", "done", "error", "clear"];
    ProgramStatusParser::new(ProgramStatusParserOptions {
        wait_kinds: wait_kinds
            .into_iter()
            .map(|(name, kind)| (name.to_owned(), kind))
            .collect(),
        settled_states: settled_states.into_iter().map(str::to_owned).collect(),
        ignores_records_with_id: true,
        dialog_screens: DIALOG_SCREENS
            .into_iter()
            .map(|(id, screen)| (id.to_owned(), screen))
            .collect(),
        max_carry: None,
    })
}

/// `codexRecordsEveryTurn(cliVersion)`: whether a session of this Codex with no record at all ran no turn.
#[must_use]
pub fn codex_records_every_turn(cli_version: Option<&str>) -> bool {
    let version = cli_version_tag(cli_version);
    js_regex!(r"^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$").is_match(version)
        && compare_versions(version, RECORDS_SINCE) != Ordering::Less
}

/// `codexOpenStartupDialog(rawOutput)`: the newest dialog that was opened and not cleared.
#[must_use]
pub fn codex_open_startup_dialog(raw_output: &str) -> Option<AgentStartupScreen> {
    let mut open = None;
    for fields in program_status_records(raw_output) {
        let Some(id) = fields.get("id") else { continue };
        let Some((_, screen)) = DIALOG_SCREENS.iter().find(|(dialog, _)| dialog == id) else {
            continue;
        };
        if fields.get("state").is_some_and(|state| state == "blocked") {
            open = Some(*screen);
        } else if open == Some(*screen) {
            open = None;
        }
    }
    open
}
