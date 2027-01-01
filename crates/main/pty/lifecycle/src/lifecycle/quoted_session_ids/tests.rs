use std::cell::RefCell;

use kangentic_port_fixtures::load;
use serde_json::json;

use super::*;
use crate::lifecycle::session_id_manager::{SessionIdScanner, scan_scrollback};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");
const QUOTED: &str = "019d60ac-b67c-7a22-bcbb-af55c8295c38";

/// `SEARCHES` of the recorder: how each kind of agent looks for its id.
fn search(name: &str, text: &str) -> Option<String> {
    let id = match name {
        "uuid" => "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
        "native" => "ses_[A-Za-z0-9]+",
        _ => r"\S+",
    };
    let pattern = Regex::new(&format!(r"(?i)session id:\s+({id})")).unwrap();
    let found = pattern.captures(text)?[1].to_owned();
    Some(match name {
        "rewrites" => format!("session_{QUOTED}"),
        _ => found,
    })
}

#[test]
fn each_text_that_could_be_an_id_is_noted_once() {
    for case in load(CRATE, "newer/quoted-id-tokens") {
        let text: String = case.argument(0);
        let own: Option<String> = case.argument(1);
        case.assert_returns(&quoted_id_tokens(&text, own.as_deref()));
    }
}

#[test]
fn a_sent_id_is_known_again_and_another_one_is_left_alone() {
    for case in load(CRATE, "newer/is-quoted-session-id") {
        let captured: String = case.argument(0);
        let tokens: Vec<String> = case.argument(1);
        case.assert_returns(&is_quoted_session_id(&captured, &tokens));
    }
}

#[test]
fn the_search_goes_on_behind_each_sent_id() {
    for case in load(CRATE, "newer/match-unquoted-session-id") {
        let (text, name): (String, String) = (case.argument(0), case.argument(1));
        let tokens: Vec<String> = case.argument(2);
        let asked = RefCell::new(Vec::new());
        let from_output = |text: &str| {
            asked.borrow_mut().push(text.to_owned());
            search(&name, text)
        };
        let found = match_unquoted_session_id(&text, from_output, &tokens);
        case.assert_returns(&json!({ "found": found, "asked": asked.take() }));
    }
}

#[test]
fn both_scans_of_the_output_pass_over_the_sent_ids() {
    for case in load(CRATE, "newer/session-id-scanner-sent-ids") {
        let (chunks, name): (Vec<String>, String) = (case.argument(0), case.argument(1));
        let tokens: Vec<String> = case.argument(2);
        let from_output = |text: &str| search(&name, text);
        let mut scanner = SessionIdScanner::default();
        let found: Vec<_> = chunks
            .iter()
            .map(|chunk| scanner.scan_chunk(chunk, from_output, &tokens))
            .collect();
        let scrollback = scan_scrollback(&chunks.concat(), from_output, &tokens);
        case.assert_returns(&json!({ "chunks": found, "scrollback": scrollback }));
    }
}
