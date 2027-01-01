//! The child window of the app that a pane's page fills. Hiding, cutting and moving a pane all act on this
//! window. The page is never told it is hidden, so an agent can still drive it and get pictures of it.

#[cfg(any(target_os = "linux", test))]
mod frame;
#[cfg(any(windows, target_os = "linux", test))]
mod title;
#[cfg(windows)]
mod win32;
#[cfg(target_os = "linux")]
mod x11;

use std::sync::Arc;
use std::time::Duration;

use kangentic_browser_pane::{PaneError, Rect, Tint, WindowHandle};

/// A pane's window, by the system's own handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Host(pub(crate) isize);

/// The system's windows. Every method runs on the thread that owns the app's windows, and none waits for a page.
pub(crate) trait HostWindows: Send + Sync {
    /// A hidden child of `parent`, or a window that is never on the screen. `gone` runs when the window is
    /// destroyed, by whoever.
    fn create(
        &self,
        parent: Option<WindowHandle>,
        bounds: Rect,
        gone: Box<dyn FnOnce() + Send>,
    ) -> Result<Host, PaneError>;
    fn destroy(&self, host: Host);
    fn place(&self, host: Host, bounds: Rect) -> Result<(), PaneError>;
    /// Above every other child of its parent, without taking the keyboard.
    fn raise(&self, host: Host) -> Result<(), PaneError>;
    /// Hiding gives the keyboard back to the window around it when the page has it.
    fn show(&self, host: Host, is_shown: bool);
    /// Whether the user's mouse reaches the page. Without, it goes to what is under the window. Chromium gets an
    /// agent's clicks without the window, so they reach the page all the same.
    fn take_input(&self, host: Host, takes: bool) -> Result<(), PaneError>;
    /// Put a color over the page. X11 has no see-through window inside a window, and macOS has none here either.
    fn tint(&self, _host: Host, _tint: Tint) -> Result<(), PaneError> {
        Ok(())
    }
    /// Lay a picture of the page over it, because Chromium empties the window of a page that rests. X11 says itself what is
    /// covered, and macOS keeps the last picture.
    fn keep_picture(&self, _host: Host) {}
    /// Lay one color over the page like such a picture. Windows shows white where a page has not drawn yet.
    fn cover(&self, _host: Host, _color: [u8; 3]) {}
    /// Take the picture away after this time. Nothing happens when there is none.
    fn let_picture_go(&self, _host: Host, _after: Duration) {}
    fn set_parent(&self, host: Host, parent: WindowHandle) -> Result<(), PaneError>;
    /// Show the window everywhere except under these holes, measured from its own corner. The holes also let the
    /// mouse through.
    fn cut(&self, host: Host, bounds: Rect, holes: &[Rect]) -> Result<(), PaneError>;
    /// The app's own page fills this window, and draws the title bar of the one around it. The window moves by these
    /// areas in the page's own pixels, and not by one that begins with a no. `scale` is the one of the main screen, and
    /// Windows asks the window for its own. macOS asks the page itself.
    fn frame(
        &self,
        _host: Host,
        _bounds: Rect,
        _areas: &[(bool, Rect)],
        _scale: f64,
    ) -> Result<(), PaneError> {
        Ok(())
    }
}

/// The windows of this computer.
pub(super) fn system() -> Arc<dyn HostWindows> {
    #[cfg(windows)]
    {
        Arc::new(win32::Win32Windows)
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(x11::X11Windows)
    }
    #[cfg(all(target_os = "macos", feature = "engine"))]
    {
        Arc::new(crate::in_app::mac::views::Views)
    }
    #[cfg(not(any(
        windows,
        target_os = "linux",
        all(target_os = "macos", feature = "engine")
    )))]
    {
        Arc::new(NoWindows)
    }
}

/// A build for macOS without Chromium.
#[cfg(not(any(
    windows,
    target_os = "linux",
    all(target_os = "macos", feature = "engine")
)))]
struct NoWindows;

#[cfg(not(any(
    windows,
    target_os = "linux",
    all(target_os = "macos", feature = "engine")
)))]
impl HostWindows for NoWindows {
    fn create(
        &self,
        _: Option<WindowHandle>,
        _: Rect,
        _: Box<dyn FnOnce() + Send>,
    ) -> Result<Host, PaneError> {
        Err(PaneError::Unavailable)
    }
    fn destroy(&self, _: Host) {}
    fn place(&self, _: Host, _: Rect) -> Result<(), PaneError> {
        Err(PaneError::Unavailable)
    }
    fn raise(&self, _: Host) -> Result<(), PaneError> {
        Err(PaneError::Unavailable)
    }
    fn show(&self, _: Host, _: bool) {}
    fn take_input(&self, _: Host, _: bool) -> Result<(), PaneError> {
        Err(PaneError::Unavailable)
    }
    fn set_parent(&self, _: Host, _: WindowHandle) -> Result<(), PaneError> {
        Err(PaneError::Unavailable)
    }
    fn cut(&self, _: Host, _: Rect, _: &[Rect]) -> Result<(), PaneError> {
        Err(PaneError::Unavailable)
    }
}

/// The holes that touch a pane, cut to it and measured from its own corner. Both arguments are measured from the
/// window's corner.
pub(super) fn holes_in_pane(pane: Rect, holes: &[Rect]) -> Vec<Rect> {
    holes
        .iter()
        .filter(|hole| !hole.is_empty())
        .filter_map(|hole| pane.overlap(*hole))
        .map(|hole| Rect::new(hole.x - pane.x, hole.y - pane.y, hole.width, hole.height))
        .collect()
}

/// What is left of an area without this part of it, as areas that do not overlap.
#[cfg(any(
    windows,
    target_os = "linux",
    all(target_os = "macos", feature = "engine"),
    test
))]
fn rest_of(area: Rect, taken: Rect) -> Vec<Rect> {
    let Some(cut) = area.overlap(taken) else {
        return vec![area];
    };
    let (right, bottom) = (area.x + area.width, area.y + area.height);
    let (cut_right, cut_bottom) = (cut.x + cut.width, cut.y + cut.height);
    let around = [
        Rect::new(area.x, area.y, area.width, cut.y - area.y),
        Rect::new(area.x, cut_bottom, area.width, bottom - cut_bottom),
        Rect::new(area.x, cut.y, cut.x - area.x, cut.height),
        Rect::new(cut_right, cut.y, right - cut_right, cut.height),
    ];
    around.into_iter().filter(|part| !part.is_empty()).collect()
}

/// What is left of a pane with holes in it, as rectangles that do not overlap, measured like the holes from the
/// pane's own corner.
#[cfg(any(
    target_os = "linux",
    all(target_os = "macos", feature = "engine"),
    test
))]
pub(crate) fn parts_around(pane: Rect, holes: &[Rect]) -> Vec<Rect> {
    let mut parts = vec![Rect::new(0, 0, pane.width, pane.height)];
    for hole in holes {
        let before = parts.into_iter();
        parts = before.flat_map(|part| rest_of(part, *hole)).collect();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_around_holes_cover_everything_else_once() {
        let pane = Rect::new(100, 50, 12, 9);
        let is_in = |area: &Rect, x: i32, y: i32| {
            (area.x..area.x + area.width).contains(&x)
                && (area.y..area.y + area.height).contains(&y)
        };
        for holes in [
            vec![],
            vec![Rect::new(3, 2, 4, 3)],
            vec![Rect::new(0, 0, 5, 5), Rect::new(3, 3, 9, 2)],
            vec![Rect::new(0, 0, 12, 9)],
        ] {
            let parts = parts_around(pane, &holes);
            for (x, y) in (0..pane.width).flat_map(|x| (0..pane.height).map(move |y| (x, y))) {
                let is_hole = holes.iter().any(|hole| is_in(hole, x, y));
                let covers = parts.iter().filter(|part| is_in(part, x, y)).count();
                assert_eq!(covers, usize::from(!is_hole), "{x},{y} with {holes:?}");
            }
        }
    }

    #[test]
    fn a_hole_is_cut_to_the_pane_and_one_beside_it_is_left_out() {
        let pane = Rect::new(100, 50, 400, 300);
        let menu = Rect::new(80, 100, 120, 1000);
        let beside = Rect::new(500, 50, 40, 40);
        let empty = Rect::new(150, 100, 0, 40);
        let inside_out = Rect::new(150, 100, -20, 40);
        assert_eq!(
            holes_in_pane(pane, &[menu, beside, empty, inside_out]),
            [Rect::new(0, 50, 100, 250)]
        );
    }
}
