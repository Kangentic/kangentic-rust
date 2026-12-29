//! How a process ended that goes on without the one that started it.

use std::process::Command;
use std::time::Duration;

use kangentic_core_link::{Ending, start_watched};

const IN_TIME: Duration = Duration::from_secs(20);

/// This test program once more, which only says what it was asked and ends.
fn started_with(word: &str) -> Ending {
    let mut command = Command::new(std::env::current_exe().unwrap());
    let (started, ending) = start_watched(command.arg(word)).unwrap();
    assert_ne!(started.pid, std::process::id());
    ending
}

// runs-here: starts only this test program again, which lists its tests or refuses an unknown word, and ends by itself
#[test]
fn the_code_of_a_process_is_known_once_it_has_ended() {
    assert_eq!(started_with("--list").code_within(IN_TIME), Some(0));
    assert_eq!(started_with("--list").code(), Some(0));
    let refused = started_with("--no-such-word").code();
    assert!(refused.is_some_and(|code| code != 0), "{refused:?}");
}

/// The code of a program that Windows ended for an error, and of one that a signal ended.
// runs-here: starts only a shell that ends itself at once
#[test]
fn the_end_of_a_program_that_failed_has_the_code_the_system_gives_it() {
    let (shell, words, expected) = if cfg!(windows) {
        ("cmd", ["/c", "exit -1073740791"], 0xc000_0409)
    } else {
        ("sh", ["-c", "kill -SEGV $$"], 128 + 11)
    };
    let (_, ending) = start_watched(Command::new(shell).args(words)).unwrap();
    assert_eq!(ending.code(), Some(expected));
}
