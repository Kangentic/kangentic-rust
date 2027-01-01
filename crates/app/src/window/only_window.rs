//! `app.requestSingleInstanceLock()`: a second start shows the window that is open, and ends.
//!
//! The window's program holds a locked file in the data folder. The system lets go of it when the program ends, however
//! it ends. The core cannot be asked instead, because it goes on without a window, and a window opens before it answers.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use kangentic_core_link::{Request, Role, Window};
use kangentic_run_guard::RunGuard;

use crate::window::calls::let_another_program_come_to_the_front;
use kangentic_run_guard::held_file::HeldFile;
use kangentic_window_link::{OpenWaiting, SecondStart};

const LOCK_FILE: &str = "window.lock";

/// How long a second start looks for the window. The first one may still wait for its core, or may be about to end.
const LOOKS_FOR: Duration = Duration::from_secs(15);

const LOOKS_AGAIN: Duration = Duration::from_millis(100);

/// How long the core may take to answer.
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

/// The core gives the window that waits less than this. After it the start opens a window of its own.
const SHOWS_WITHIN: Duration = Duration::from_secs(3);

/// Held for as long as the window's program runs.
#[derive(Debug)]
pub struct OnlyWindow {
    _file: HeldFile,
}

/// None when another program holds it.
pub fn claim(data_dir: &Path) -> io::Result<Option<OnlyWindow>> {
    fs::create_dir_all(data_dir)?;
    let held = HeldFile::if_free(&data_dir.join(LOCK_FILE))?;
    Ok(held.map(|file| OnlyWindow { _file: file }))
}

/// Asks the core to show the window that is open. It starts no core, and never takes the place of one.
async fn show_the_other(guard: &RunGuard) -> bool {
    ask(guard, &SecondStart {}, ANSWERS_WITHIN).await
}

/// For a start that takes no lock. The browser of the window that waits has the folder that the one of this start needs.
pub async fn end_the_waiting_one(guard: &RunGuard, asked: &OpenWaiting) {
    ask(guard, asked, SHOWS_WITHIN).await;
}

async fn ask(guard: &RunGuard, message: &impl Request<Answer = bool>, within: Duration) -> bool {
    let asked = async {
        let core = Window::connect(guard, Role::Core).await?;
        core.request(message).await
    };
    let answer = tokio::time::timeout(within, asked).await;
    matches!(answer, Ok(Ok(true)))
}

/// Whether this program may open the main window. When it may not, the window that is open came to the front.
pub enum Start {
    Opens(OnlyWindow),
    IsOpen,
}

/// `waiting` asks for the window that the core may have ready. It takes the lock from this program, which ends then. One that does
/// not fit ends itself.
///
/// # Errors
/// When the file cannot be used, which says nothing about another window.
pub async fn start(guard: &RunGuard, waiting: Option<&OpenWaiting>) -> io::Result<Start> {
    let began = Instant::now();
    loop {
        // Again each time: the other one may have ended, as it does when the app starts itself again.
        if let Some(only) = claim(guard.data_dir())? {
            if let Some(asked) = waiting {
                let_another_program_come_to_the_front();
                if ask(guard, asked, SHOWS_WITHIN).await {
                    return Ok(Start::IsOpen);
                }
            }
            return Ok(Start::Opens(only));
        }
        let_another_program_come_to_the_front();
        if show_the_other(guard).await || began.elapsed() > LOOKS_FOR {
            return Ok(Start::IsOpen);
        }
        tokio::time::sleep(LOOKS_AGAIN).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_core_link::{Failure, Services};
    use kangentic_window_link::OpenKind;

    #[test]
    fn one_program_holds_the_window_until_it_ends() {
        let folder = tempfile::tempdir().unwrap();
        // The folder of a first start is not there yet.
        let data_dir = folder.path().join("data");
        let first = claim(&data_dir).unwrap();
        assert!(first.is_some());
        assert!(claim(&data_dir).unwrap().is_none());
        drop(first);
        assert!(claim(&data_dir).unwrap().is_some());
    }

    #[tokio::test]
    async fn a_start_opens_a_window_unless_the_core_shows_the_one_that_waits() {
        for is_shown in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let guard = RunGuard::new(folder.path()).unwrap();
            let mut services = Services::new();
            services
                .answer(move |_, _: OpenWaiting| async move { Ok::<_, Failure>(is_shown) })
                .unwrap();
            let core = kangentic_core_link::claim(&guard, Role::Core).unwrap();
            tokio::spawn(core.serve(services, std::future::pending()));
            let asked = OpenWaiting {
                build: Some("1".to_owned()),
                kind: OpenKind {
                    unfocused: false,
                    names_folder: false,
                },
            };
            let started = start(&guard, Some(&asked)).await.unwrap();
            assert_eq!(matches!(started, Start::IsOpen), is_shown);
            // The window that waited takes it now.
            assert_eq!(claim(guard.data_dir()).unwrap().is_some(), is_shown);
        }
    }

    #[tokio::test]
    async fn a_start_without_the_lock_has_the_core_end_the_window_that_waits() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (told, mut hears) = tokio::sync::mpsc::unbounded_channel();
        let mut services = Services::new();
        services
            .answer(move |_, asked: OpenWaiting| {
                let _ = told.send(asked);
                async move { Ok::<_, Failure>(false) }
            })
            .unwrap();
        let core = kangentic_core_link::claim(&guard, Role::Core).unwrap();
        tokio::spawn(core.serve(services, std::future::pending()));
        let asked = OpenWaiting {
            build: None,
            kind: OpenKind {
                unfocused: true,
                names_folder: true,
            },
        };
        end_the_waiting_one(&guard, &asked).await;
        assert_eq!(hears.recv().await, Some(asked));
    }

    #[tokio::test]
    async fn a_second_start_opens_a_window_once_the_first_has_ended() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let first = claim(guard.data_dir()).unwrap();
        let second = tokio::spawn({
            let guard = guard.clone();
            async move { start(&guard, None).await }
        });
        // No core runs there, so nobody can show the first window.
        tokio::time::sleep(LOOKS_AGAIN * 3).await;
        assert!(!second.is_finished());
        drop(first);
        assert!(matches!(second.await.unwrap().unwrap(), Start::Opens(_)));
    }
}
