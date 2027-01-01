//! `--status` and `--restart`: whether the last save is on the screen of a preview, for whoever edits.
//!
//! With `--wait`, the answer comes once the last save is on the screen, has failed or needs a restart. The program can still be
//! built behind a page that has it. The supervisor answers a question only after it has seen every save from before it, so an "up to
//! date" is never the one from before the edit.

use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use crate::error::AppError;
use kangentic_preview::files::{Files, Running, is_alive, running_previews};
use kangentic_preview::state::{Report, State};

const LOOK_AGAIN: Duration = Duration::from_millis(50);
/// A supervisor that runs answers within a second. It can be at the end of a page, which takes some.
const ANSWERS_WITHIN: Duration = Duration::from_secs(30);

/// How long `--wait` waits when nobody says it. A whole page takes most of it.
pub const PATIENCE: Duration = Duration::from_secs(300);

/// What was asked, as the options say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Question {
    pub port: Option<u16>,
    pub restarts: bool,
    /// `None` for the state as it is now.
    pub patience: Option<Duration>,
}

/// The exit codes. An agent goes by them, and the words are for people.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    UpToDate,
    /// There is no preview, or one that does not say.
    NotThere,
    Failed,
    RestartNeeded,
    /// It is still built, and the time is over.
    Building,
}

impl Answer {
    fn code(self) -> u8 {
        match self {
            Self::UpToDate => 0,
            Self::NotThere => 1,
            Self::Failed => 2,
            Self::RestartNeeded => 3,
            Self::Building => 4,
        }
    }

    fn of(state: &State) -> Self {
        match state {
            State::UpToDate | State::OnScreen { .. } => Self::UpToDate,
            State::Building { .. } => Self::Building,
            State::Failed { .. } => Self::Failed,
            State::RestartNeeded { .. } => Self::RestartNeeded,
        }
    }
}

pub fn ask(worktree: &Path, question: Question) -> Result<ExitCode, AppError> {
    let mut running = running_previews(worktree);
    running.retain(|preview| {
        !preview.is_ending && question.port.is_none_or(|port| port == preview.port)
    });
    // One of the Electron app has no state, and never answers.
    let answers = |preview: &&Running| Files::new(worktree, preview.port).state().exists();
    let Some(preview) = running.iter().find(answers).or(running.first()) else {
        println!("[preview] No preview of this worktree runs.");
        return Ok(ExitCode::from(Answer::NotThere.code()));
    };
    let files = Files::new(worktree, preview.port);
    let runs = || files.runs(preview.pid, is_alive);
    let answer = hear(&files, question, runs)?;
    Ok(ExitCode::from(answer.code()))
}

fn hear(files: &Files, question: Question, runs: impl Fn() -> bool) -> Result<Answer, AppError> {
    let id = uuid::Uuid::new_v4().to_string();
    files
        .ask(&id, question.restarts)
        .map_err(AppError::io("cannot ask the preview"))?;
    if let Some(patience) = question.patience {
        println!("[preview] Waiting for up to {} s.", patience.as_secs());
    }
    // A question for the state now waits only until it is heard.
    let patience = question.patience.unwrap_or(ANSWERS_WITHIN);
    let asked = Instant::now();
    loop {
        let report = Report::read(&files.state());
        let is_answered = report
            .as_ref()
            .is_some_and(|report| report.answers.contains(&id));
        if let Some(report) = &report
            && is_answered
            && (question.patience.is_none() || !matches!(report.state, State::Building { .. }))
        {
            return Ok(say(&report.state));
        }
        if !runs() {
            println!("[preview] The preview has ended.");
            return Ok(Answer::NotThere);
        }
        if asked.elapsed() > patience {
            return Ok(match report {
                Some(report) if is_answered => {
                    println!("[preview] The time is over.");
                    say(&report.state)
                }
                // Its restart or its build holds the answer up.
                Some(Report {
                    state: state @ State::Building { .. },
                    ..
                }) => {
                    println!("[preview] The time is over.");
                    say(&state)
                }
                // It says how far it was, and had no time to look at the last save.
                Some(_) if patience < ANSWERS_WITHIN => {
                    println!("[preview] The time is over, and the preview has not answered yet.");
                    Answer::Building
                }
                _ => {
                    println!(
                        "[preview] The preview does not answer. One of the Electron app never does."
                    );
                    Answer::NotThere
                }
            });
        }
        thread::sleep(LOOK_AGAIN);
    }
}

fn say(state: &State) -> Answer {
    match state {
        State::UpToDate => println!("[preview] Up to date: the last save is on the screen."),
        State::OnScreen { what, since } => {
            println!(
                "[preview] The last save is on the screen. Still building {what}, since {since}."
            );
        }
        State::Building { what, since } => println!("[preview] Building {what}, since {since}."),
        State::Failed { what, words } => println!("[preview] Failed: {what}.\n{words}"),
        State::RestartNeeded { file, why } => {
            println!("[preview] A restart is needed for {file}. {why}");
        }
    }
    Answer::of(state)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const PATIENT: Option<Duration> = Some(Duration::from_secs(5));
    const A_SECOND: Option<Duration> = Some(Duration::from_secs(1));

    fn with_patience(patience: Option<Duration>) -> Question {
        Question {
            port: None,
            restarts: false,
            patience,
        }
    }

    fn building() -> State {
        State::Building {
            what: "the page".to_owned(),
            since: "now".to_owned(),
        }
    }

    /// Plays a supervisor: it says each state in turn, one a look, and answers the question from `answers_from` on.
    fn play(states: Vec<State>, answers_from: usize, patience: Option<Duration>) -> Answer {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::new(worktree.path(), 5174);
        files.make_folders().unwrap();
        let (looks, asked) = (Cell::new(0), Cell::new(None));
        let runs = || {
            let look = looks.get();
            looks.set(look + 1);
            let mut id = asked.take();
            for (new, wants_restart) in files.take_questions() {
                assert!(!wants_restart);
                id = Some(new);
            }
            asked.set(id.clone());
            let Some(state) = states.get(look) else {
                return false;
            };
            let report = Report {
                state: state.clone(),
                is_page_behind: false,
                answers: id
                    .filter(|_| look >= answers_from)
                    .map(|id| vec!["of somebody else".to_owned(), id])
                    .unwrap_or_default(),
            };
            report.write(&files.state()).unwrap();
            true
        };
        hear(&files, with_patience(patience), runs).unwrap()
    }

    #[test]
    fn an_answer_from_before_the_question_does_not_count() {
        let failed = State::Failed {
            what: "the page".to_owned(),
            words: "error".to_owned(),
        };
        let states = vec![State::UpToDate, State::UpToDate, building(), failed];
        assert_eq!(play(states, 2, PATIENT), Answer::Failed);
    }

    #[test]
    fn without_a_wait_it_is_the_state_of_now() {
        assert_eq!(play(vec![building(); 3], 0, None), Answer::Building);
    }

    #[test]
    fn a_time_that_is_over_and_a_preview_that_is_gone_are_no_success() {
        assert_eq!(play(vec![building(); 99], 0, A_SECOND), Answer::Building);
        assert_eq!(
            play(vec![State::UpToDate; 99], 99, A_SECOND),
            Answer::Building
        );
        let longest = Some(Duration::from_secs(u64::MAX));
        assert_eq!(play(vec![State::UpToDate; 3], 0, longest), Answer::UpToDate);
        assert_eq!(play(vec![building()], 0, PATIENT), Answer::NotThere);
    }

    #[test]
    fn each_answer_has_a_code_of_its_own() {
        let needed = State::RestartNeeded {
            file: "window.rs".to_owned(),
            why: "It runs.".to_owned(),
        };
        assert_eq!(play(vec![needed; 3], 0, PATIENT), Answer::RestartNeeded);
        let all = [
            Answer::UpToDate,
            Answer::NotThere,
            Answer::Failed,
            Answer::RestartNeeded,
            Answer::Building,
        ];
        assert_eq!(all.map(Answer::code), [0, 1, 2, 3, 4]);
    }
}
