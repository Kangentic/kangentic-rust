//! Where windows and displays are, in the pixels of a display at scale 1.
//!
//! The system counts in the pixels of the glass, and two displays can have two scales. So each display keeps its own
//! corner, and what lies on it is measured from there in its own scale. A display never gets larger by that, so none
//! covers another. With one display at the corner of the desktop these are the numbers Electron has.

use kangentic_agents_antigravity_qwen::pop_out::{Display, Rect};
use tauri::{AppHandle, Manager as _, PhysicalPosition, PhysicalSize, WebviewWindow};

use crate::window_messages::{Desks, DisplayPlace, Place};

/// A place on the glass.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Glass {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Screen {
    whole: Glass,
    /// Without the taskbar.
    work: Glass,
    scale: f64,
}

impl Screen {
    fn place(self, on_glass: Glass) -> Place {
        Place {
            x: self.whole.x + (on_glass.x - self.whole.x) / self.scale,
            y: self.whole.y + (on_glass.y - self.whole.y) / self.scale,
            width: on_glass.width / self.scale,
            height: on_glass.height / self.scale,
        }
    }

    fn glass(self, place: Place) -> Glass {
        Glass {
            x: self.whole.x + (place.x - self.whole.x) * self.scale,
            y: self.whole.y + (place.y - self.whole.y) * self.scale,
            width: place.width * self.scale,
            height: place.height * self.scale,
        }
    }
}

/// How much two spans have in common. Below zero it is how far they are apart.
fn common(start: f64, length: f64, other: f64, other_length: f64) -> f64 {
    (start + length).min(other + other_length) - start.max(other)
}

/// The screen that holds most of a place, or the nearest when none holds any of it.
fn most_on(screens: &[Screen], common_with: impl Fn(&Screen) -> (f64, f64)) -> Option<&Screen> {
    let rank = |screen: &Screen| {
        let (width, height) = common_with(screen);
        if width > 0.0 && height > 0.0 {
            width * height
        } else {
            width.min(0.0) + height.min(0.0)
        }
    };
    screens
        .iter()
        .max_by(|one, other| rank(one).total_cmp(&rank(other)))
}

fn place_of(screens: &[Screen], on_glass: Glass) -> Option<Place> {
    let holds = |screen: &Screen| {
        let whole = screen.whole;
        (
            common(on_glass.x, on_glass.width, whole.x, whole.width),
            common(on_glass.y, on_glass.height, whole.y, whole.height),
        )
    };
    Some(most_on(screens, holds)?.place(on_glass))
}

fn glass_of(screens: &[Screen], place: Place) -> Option<Glass> {
    let holds = |screen: &Screen| {
        let whole = screen.place(screen.whole);
        (
            common(place.x, place.width, whole.x, whole.width),
            common(place.y, place.height, whole.y, whole.height),
        )
    };
    Some(most_on(screens, holds)?.glass(place))
}

fn glass(position: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> Glass {
    Glass {
        x: f64::from(position.x),
        y: f64::from(position.y),
        width: f64::from(size.width),
        height: f64::from(size.height),
    }
}

/// The primary one is the first.
fn screens(app: &AppHandle) -> tauri::Result<Vec<Screen>> {
    let primary = app.primary_monitor()?;
    let primary = primary.map(|monitor| *monitor.position());
    let mut screens: Vec<_> = app
        .available_monitors()?
        .iter()
        .map(|monitor| Screen {
            whole: glass(*monitor.position(), *monitor.size()),
            work: glass(monitor.work_area().position, monitor.work_area().size),
            scale: monitor.scale_factor(),
        })
        .collect();
    screens.sort_by_key(|screen| {
        let is_primary =
            primary.is_some_and(|at| screen.whole.x == f64::from(at.x) && screen.whole.y == f64::from(at.y));
        !is_primary
    });
    Ok(screens)
}

pub fn rect(place: Place) -> Rect {
    Rect {
        x: place.x,
        y: place.y,
        width: place.width,
        height: place.height,
    }
}

pub fn place(rect: Rect) -> Place {
    Place {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// The displays, as the crates that hold the logic of the original's windows take them.
pub fn as_displays(desks: &Desks) -> Vec<Display> {
    let displays = desks.displays.iter();
    displays
        .map(|display| Display {
            bounds: rect(display.bounds),
            work_area: rect(display.work_area),
        })
        .collect()
}

pub fn desks(app: &AppHandle) -> tauri::Result<Desks> {
    let displays = screens(app)?
        .iter()
        .map(|screen| DisplayPlace {
            bounds: screen.place(screen.whole),
            work_area: screen.place(screen.work),
            scale: screen.scale,
        })
        .collect();
    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty());
    let platform = match (cfg!(target_os = "linux"), is_wayland) {
        (false, _) => "",
        (true, true) => "wayland",
        (true, false) => "x11",
    };
    Ok(Desks {
        displays,
        platform: platform.to_owned(),
    })
}

/// Where a window is. Around it lies a border that nobody sees, at which it is made larger. Electron's window has that
/// inside, so its place is the one of the page. It is in whole numbers, as Electron's is.
pub fn place_of_window(window: &WebviewWindow) -> tauri::Result<Place> {
    let on_glass = glass(window.inner_position()?, window.inner_size()?);
    let place = place_of(&screens(window.app_handle())?, on_glass).unwrap_or_default();
    Ok(whole(place))
}

/// Rounded to the nearest, so a window that is put where it was says the same place again.
fn whole(place: Place) -> Place {
    Place {
        x: place.x.round(),
        y: place.y.round(),
        width: place.width.round(),
        height: place.height.round(),
    }
}

/// Puts a window at a place, which is its page's.
pub fn put_at(window: &WebviewWindow, place: Place) -> tauri::Result<()> {
    let Some(to) = glass_of(&screens(window.app_handle())?, place) else {
        return Ok(());
    };
    let (outer, inner) = (window.outer_position()?, window.inner_position()?);
    let whole = |length: f64| length.round().clamp(0.0, f64::from(i32::MAX));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a display has far fewer pixels, and the clamp keeps out the rest"
    )]
    let (at, size) = (
        PhysicalPosition::new(
            to.x.round() as i32 - (inner.x - outer.x),
            to.y.round() as i32 - (inner.y - outer.y),
        ),
        PhysicalSize::new(whole(to.width) as u32, whole(to.height) as u32),
    );
    window.set_position(at)?;
    window.set_size(size)?;
    // A move to a display with another scale can leave another size. Asked again on that display, the window takes it.
    if window.inner_size()? != size {
        window.set_size(size)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: f64, width: f64, height: f64, scale: f64) -> Screen {
        let whole = Glass {
            x,
            y: 0.0,
            width,
            height,
        };
        Screen {
            whole,
            work: whole,
            scale,
        }
    }

    #[test]
    fn a_place_is_the_same_glass_again_on_each_display() {
        let screens = [
            screen(0.0, 3840.0, 2160.0, 2.0),
            screen(3840.0, 1920.0, 1080.0, 1.0),
            screen(-2880.0, 2880.0, 1800.0, 1.5),
        ];
        for x in [100.0, 4000.0, -1980.0] {
            let window = Glass {
                x,
                y: 60.0,
                width: 900.0,
                height: 600.0,
            };
            let place = place_of(&screens, window).unwrap();
            assert_eq!(glass_of(&screens, place), Some(window));
        }
        let first = place_of(&screens, screens[0].whole).unwrap();
        assert_eq!((first.width, first.height), (1920.0, 1080.0));
    }

    #[test]
    fn a_window_that_is_put_where_it_was_stays_there() {
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let screens = [screen(0.0, 3840.0, 2160.0, scale)];
            for corner in 0..40 {
                let window = Glass {
                    x: f64::from(corner),
                    y: 60.0,
                    width: f64::from(1000 + corner),
                    height: 601.0,
                };
                let said = whole(place_of(&screens, window).unwrap());
                let put = glass_of(&screens, said).unwrap();
                let there = Glass {
                    x: put.x.round(),
                    y: put.y.round(),
                    width: put.width.round(),
                    height: put.height.round(),
                };
                assert_eq!(whole(place_of(&screens, there).unwrap()), said, "{scale}");
            }
        }
    }

    #[test]
    fn a_place_on_no_display_goes_by_the_nearest() {
        let screens = [
            screen(0.0, 1000.0, 1000.0, 1.0),
            screen(1000.0, 1000.0, 1000.0, 2.0),
        ];
        let away = Place {
            x: 5000.0,
            y: 100.0,
            width: 100.0,
            height: 100.0,
        };
        assert_eq!(glass_of(&screens, away).unwrap().width, 200.0);
        assert_eq!(glass_of(&[], away), None);
    }
}
