//! What two threads do to the same files. The original does each of these things in one go, so nothing else happens
//! in the middle of one.

use std::sync::Arc;

use kangentic_agent_grok::{AnswerOptions, GrokAdapter, Retrieval};

use crate::computer::Printed;
use crate::finish;
use crate::overlapping::*;

#[test]
fn keeps_the_grok_hooks_of_a_starting_session_when_another_ends() {
    let computer = computer();
    let disk = &computer.disk;
    let grok = Arc::new(GrokAdapter::new(computer.services()));
    let hooks = "/p/.grok/hooks/kangentic.json";
    grok.build_command(&session("a", "/p")).unwrap();
    let (starting, ending) = (Arc::clone(&grok), Arc::clone(&grok));
    let start = move || drop(starting.build_command(&session("b", "/p")).unwrap());
    let end = move || ending.remove_hooks("/p", Some("a"));
    assert!(!overtakes(disk, ("write", hooks), start, end));
    assert!(disk.files().contains_key(hooks));
    grok.remove_hooks("/p", Some("b"));
    assert!(!disk.files().contains_key(hooks));
}

/// A question writes the same config a session of the folder does.
#[test]
fn writes_the_config_of_a_question_in_one_go() {
    let computer = computer();
    let _started = computer.print_from_cli(Printed::default());
    let grok = Arc::new(GrokAdapter::new(computer.services()));
    grok.build_command(&session("a", "/answers")).unwrap();
    let (asking, ending) = (Arc::clone(&grok), Arc::clone(&grok));
    let ask = move || {
        let retrieval = Retrieval {
            url: "http://127.0.0.1:4100/mcp/p/answer-1".to_owned(),
            token: "secret".to_owned(),
        };
        let options = AnswerOptions {
            retrieval: Some(retrieval),
            ..AnswerOptions::default()
        };
        // The CLI prints nothing, so there is no answer.
        let answer = asking.answer_from_context("Why?", "/usr/bin/grok", "/answers", options);
        assert!(finish(answer).is_err());
    };
    let end = move || ending.remove_hooks("/answers", Some("a"));
    let config = ("read", "/answers/.grok/config.toml");
    assert!(!overtakes(&computer.disk, config, ask, end));
}

#[test]
fn keeps_the_grok_trust_of_a_folder_while_a_project_moves() {
    let computer = computer();
    let disk = &computer.disk;
    let trusted = "/home/dev/.grok/trusted_folders.toml";
    disk.put(trusted, format!("[folders.'{OLD}']\ntrusted = true\n"));
    let grok = Arc::new(GrokAdapter::new(computer.services()));
    let (starting, moving) = (Arc::clone(&grok), Arc::clone(&grok));
    let trust = move || finish(starting.ensure_trust(WORKTREE, None));
    let relocate = move || moving.on_project_relocated(OLD, NEW);
    assert!(!overtakes(disk, ("read", trusted), trust, relocate));
    let tables = &disk.files()[trusted];
    for folder in [NEW, WORKTREE] {
        assert!(
            tables.contains(&format!("[folders.'{folder}']")),
            "{tables}"
        );
    }
    assert!(!tables.contains(OLD), "{tables}");
}
