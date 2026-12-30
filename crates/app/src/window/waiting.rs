//! A window that is there and shows nothing, until the core lets it (`core/src/window/waiting_window.rs`).
//!
//! The thread that hears the core ends the program itself, and asks nobody. So nothing that is stuck keeps one behind.

use std::io::{self, BufRead as _, Write as _};
use std::process;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use kangentic_core::{ENDS_WITHIN, LOCK_IS_FREE_WITHIN, OPEN, SHOWN, SHOWS_WITHIN};
use kangentic_run_guard::RunGuard;
use kangentic_startup::windows::{saved_window_bounds, window_background_color};
use tokio::sync::watch;

use super::{AnswersTheCore, settings_of};
use crate::displays::{as_displays, desks, place, put_at};
use crate::marks::mark;
use crate::only_window;
use crate::opened_later::OPEN_PAGE;
use crate::pages::color;
use crate::shell::{Manager as _, Theme, WebviewWindow};
use crate::window_calls::show_without_focus;
use crate::window_crashes::end_with_the_page;
use crate::window_rest::set_rest;

/// By then the page's program is compiled, and the browser can give back what that took.
const UNTIL_IT_RESTS: Duration = Duration::from_secs(5);

/// The window, once it is made.
pub struct Ready {
    pub window: WebviewWindow,
    pub guard: RunGuard,
    /// Lets the window look for its core.
    pub opens: watch::Sender<bool>,
    /// Lets it do what the core asks.
    pub answer: AnswersTheCore,
    pub unfocused: bool,
}

/// Hears the core from now on, before there is a window.
pub fn hear_the_core() -> mpsc::Sender<Ready> {
    let (made, is_made) = mpsc::channel();
    // It waits for as long as nobody starts the app.
    thread::spawn(move || {
        let mut word = String::new();
        let read = io::stdin().lock().read_line(&mut word);
        if read.is_err() || word.trim_end() != OPEN {
            // The core is gone, or wants another window.
            process::exit(0);
        }
        if let Err(why) = open(&is_made) {
            eprintln!("kangentic-app: the window that waited was not shown: {why}");
            // Another start has a window of its own, or opens one now.
            process::exit(1);
        }
    });
    made
}

fn open(is_made: &mpsc::Receiver<Ready>) -> Result<(), Box<dyn std::error::Error>> {
    // One limit for all of it, because the core counts from here too.
    let begins_until = Instant::now() + SHOWS_WITHIN;
    let Ready {
        window,
        guard,
        opens,
        answer,
        unfocused,
    } = is_made.recv_timeout(SHOWS_WITHIN)?;
    let data_dir = guard.data_dir().to_owned();
    opens.send_replace(true);
    let (done, is_done) = mpsc::channel();
    let shown = window.clone();
    window.run_on_main_thread(move || {
        if Instant::now() >= begins_until {
            // The start opens one of its own. `done` goes with this, and the program ends.
            return;
        }
        let shows = show(&shown, &guard, unfocused);
        // Nobody waits for it any more when it took too long.
        let _ = done.send(shows);
        // Last, so the core never hears how the window stood while it waited.
        answer(&shown);
    })?;
    let is_heard_until = begins_until + ENDS_WITHIN;
    is_done.recv_timeout(is_heard_until.saturating_duration_since(Instant::now()))??;
    let mut output = io::stdout().lock();
    writeln!(output, "{SHOWN}")?;
    output.flush()?;
    if may_stay(|| only_window::claim(&data_dir), LOCK_IS_FREE_WITHIN) {
        Ok(())
    } else {
        Err("another window is open".into())
    }
}

/// Takes the lock for as long as this program runs. It fails only when another window has opened, which holds it.
fn may_stay<Lock>(mut claim: impl FnMut() -> io::Result<Option<Lock>>, within: Duration) -> bool {
    let looks_until = Instant::now() + within;
    loop {
        match claim() {
            Ok(Some(lock)) => {
                std::mem::forget(lock);
                return true;
            }
            Ok(None) if Instant::now() >= looks_until => return false,
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            // It says nothing about another window, and the start that asked has ended.
            Err(error) => {
                eprintln!("kangentic-app: cannot tell whether a window is open: {error}");
                return true;
            }
        }
    }
}

/// Gives back the memory that loading the page took, and ends the program when its page ends.
pub fn rest(window: &WebviewWindow, is_open: watch::Receiver<bool>) -> tauri::Result<()> {
    end_with_the_page(window, is_open.clone())?;
    let own = window.clone();
    thread::spawn(move || {
        thread::sleep(UNTIL_IT_RESTS);
        let rests = own.with_webview(move |webview| {
            // Asked here, because it can open on this thread.
            if !*is_open.borrow() {
                // It only holds more memory then.
                let _ = set_rest(&webview.controller(), true);
            }
        });
        // It only holds more memory then.
        drop(rests);
    });
    Ok(())
}

/// On the thread of the windows. Everything is read now, because a window can have waited for days.
fn show(window: &WebviewWindow, guard: &RunGuard, unfocused: bool) -> tauri::Result<()> {
    window.with_webview(|webview| {
        // It is slower without it, and works.
        let _ = set_rest(&webview.controller(), false);
    })?;
    let settings = settings_of(guard);
    let settings = settings.as_deref();
    let is_dark = window.theme()? != Theme::Light;
    window.set_background_color(Some(color(window_background_color(settings, is_dark))))?;
    let displays = as_displays(&desks(window.app_handle())?);
    let saved = saved_window_bounds(settings, &displays);
    if let Some(saved) = &saved {
        put_at(window, place(saved.bounds))?;
    }
    let maximize = saved.is_none_or(|saved| saved.maximized) && !unfocused;
    // The page begins once the window has its size, which says how many cards it draws first. A hidden one is maximized
    // only as it shows.
    if unfocused {
        show_without_focus(window, maximize, false)?;
        window.eval(OPEN_PAGE)?;
    } else {
        if maximize {
            window.maximize()?;
        }
        window.show()?;
        window.eval(OPEN_PAGE)?;
        window.set_focus()?;
    }
    mark("window-opens");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_shows_stays_unless_another_one_has_the_lock() {
        let mut looks = 0;
        let later = || {
            looks += 1;
            Ok((looks == 3).then_some(()))
        };
        assert!(
            may_stay(later, Duration::from_secs(30)),
            "the start lets go of it"
        );
        assert_eq!(looks, 3);
        let is_held = || Ok(None::<()>);
        assert!(!may_stay(is_held, Duration::from_millis(30)));
        let is_broken = || Err::<Option<()>, _>(io::ErrorKind::PermissionDenied.into());
        assert!(may_stay(is_broken, Duration::ZERO));
    }
}
