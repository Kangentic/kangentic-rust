//! A window that is there and shows nothing, until the core lets it (`core/waiting_window.rs`).
//!
//! The thread that hears the core ends the program itself, and asks nobody. So nothing that is stuck keeps one behind.

use std::io::{self, BufRead as _, Write as _};
use std::process;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use kangentic_app_core::windows::{saved_window_bounds, window_background_color};
use kangentic_run_guard::RunGuard;
use tauri::{Manager as _, Theme, WebviewWindow};
use tokio::sync::watch;

use super::{AnswersTheCore, settings_of};
use crate::core::{OPEN, SHOWN, SHOWS_WITHIN};
use crate::displays::{as_displays, desks, place, put_at};
use crate::marks::mark;
use crate::only_window;
use crate::opened_later::OPEN_PAGE;
use crate::pages::color;
use crate::window_calls::show_without_focus;
use crate::window_crashes::end_with_the_page;
use crate::window_rest::set_rest;

/// By then the page's program is compiled, and the browser can give back what that took.
const UNTIL_IT_RESTS: Duration = Duration::from_secs(5);

/// The start that asked for this window holds the lock until it hears that it shows.
const LOCK_IS_FREE_WITHIN: Duration = Duration::from_secs(3);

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
            // The start that asked opens one of its own.
            process::exit(1);
        }
    });
    made
}

fn open(is_made: &mpsc::Receiver<Ready>) -> Result<(), Box<dyn std::error::Error>> {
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
        let shows = show(&shown, &guard, unfocused);
        // Nobody waits for it any more when it took too long.
        let _ = done.send(shows);
        // Last, so the core never hears how the window stood while it waited.
        answer(&shown);
    })?;
    is_done.recv_timeout(SHOWS_WITHIN)??;
    let mut output = io::stdout().lock();
    writeln!(output, "{SHOWN}")?;
    output.flush()?;
    let looks_until = std::time::Instant::now() + LOCK_IS_FREE_WITHIN;
    while std::time::Instant::now() < looks_until {
        if let Some(only) = only_window::claim(&data_dir)? {
            // For as long as this program runs.
            std::mem::forget(only);
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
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
    // The page draws while the window comes. It has its size by now, which says how many cards it draws first.
    if unfocused {
        window.eval(OPEN_PAGE)?;
        show_without_focus(window, maximize, false)?;
    } else {
        if maximize {
            window.maximize()?;
        }
        window.eval(OPEN_PAGE)?;
        window.show()?;
        window.set_focus()?;
    }
    mark("window-opens");
    Ok(())
}
