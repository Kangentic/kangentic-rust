//! Keeps where the main window was left: `saveWindowBounds()`. The window's program reads it before there is a core.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use kangentic_activity_tracking::TimerId;
use kangentic_config::config::Values;
use kangentic_shared_types::Number;
use serde_json::json;

use crate::desk::Desk;
use crate::window_messages::{Happened, Standing};
use kangentic_window::desktop::Desktop;

/// How long a window has to stand still before its place is saved.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// What to save of a window that stands like this. Nothing of a minimized one, and of a maximized one not its size,
/// which is the display's.
fn place_to_save(now: Standing) -> Option<Values> {
    if now.minimized {
        return None;
    }
    let mut change = Values::from_iter([("windowMaximized".to_owned(), json!(now.maximized))]);
    if !now.maximized {
        let bounds = json!({
            "x": Number::new(now.bounds.x),
            "y": Number::new(now.bounds.y),
            "width": Number::new(now.bounds.width),
            "height": Number::new(now.bounds.height),
        });
        change.insert("windowBounds".to_owned(), bounds);
    }
    Some(change)
}

pub fn keep_the_place(desk: &Desk, desktop: &Desktop) {
    let (configs, timers, link) = (
        desk.configs.clone(),
        Rc::clone(&desk.timers),
        desktop.link.clone(),
    );
    let waiting = Rc::<Cell<Option<TimerId>>>::default();
    desktop.on_happened(Rc::new(move |page, what| {
        if page.is_some() || !matches!(what, Happened::Moved | Happened::Resized) {
            return;
        }
        if let Some(timer) = waiting.take() {
            timers.clear(timer);
        }
        let (configs, link) = (configs.clone(), link.clone());
        waiting.set(Some(timers.after(SAVE_DELAY, move || {
            if let Some(change) = link.standing(None).and_then(place_to_save) {
                // It is written without anybody waiting for the answer.
                drop(configs.save_later(&change));
            }
        })));
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window_messages::Place;

    #[test]
    fn a_maximized_window_keeps_the_place_it_goes_back_to() {
        let bounds = Place {
            x: 10.0,
            y: 20.0,
            width: 1000.0,
            height: 700.0,
        };
        let now = Standing {
            bounds,
            ..Standing::default()
        };
        let saved = |now| place_to_save(now).map(|change| json!(change));
        let place = json!({ "x": 10, "y": 20, "width": 1000, "height": 700 });
        assert_eq!(
            saved(now),
            Some(json!({ "windowMaximized": false, "windowBounds": place }))
        );
        let maximized = Standing {
            maximized: true,
            ..now
        };
        assert_eq!(saved(maximized), Some(json!({ "windowMaximized": true })));
        let minimized = Standing {
            minimized: true,
            ..now
        };
        assert_eq!(saved(minimized), None);
    }
}
