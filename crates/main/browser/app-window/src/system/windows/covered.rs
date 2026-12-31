//! Whether other windows cover one of the app's whole, so that its page can rest. Chromium asks that of a window that stands by
//! itself, and a page of the app's lies in a window inside another one.
//!
//! Windows says when a window comes, goes, moves or takes the front, and only then somebody looks. What counts as cover is what
//! Chromium counts. In doubt a window is seen.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tao::platform::windows::WindowExtWindows as _;
use tao::window::Window;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{COMPLEXREGION, GetWindowRgnBox};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, OpenInputDesktop,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CLOAKED, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, EnumWindows,
    GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetLayeredWindowAttributes, GetSystemMetrics, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, KillTimer, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LWA_COLORKEY,
    OBJID_WINDOW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SetTimer, WINEVENT_OUTOFCONTEXT, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::BOOL;

/// How long a window is covered before its page rests. Somebody who goes through his windows waits for none.
const COVERED_FOR: Duration = Duration::from_secs(1);
/// The same for a window that has just come. Its page draws its board first.
const FIRST_COVERED_FOR: Duration = Duration::from_secs(10);
/// What Windows says at one moment is looked at once.
const TOGETHER: Duration = Duration::from_millis(16);
/// How far apart two looks are while some program shows, hides or moves its windows all the time. A look takes a fifth of a millisecond.
const APART: Duration = Duration::from_millis(150);
/// What all programs tell. Where a window lies is only asked of those that cover one.
const TOLD: [(u32, u32); 6] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH),
    (EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// Hidden or minimized. Whoever hid it takes care of its page.
    Away,
    Seen,
    Covered,
}

struct Watched {
    hears: Rc<dyn Fn(bool)>,
    /// Since when it is not [`Sight::Away`].
    came: Option<Instant>,
    covered_since: Option<Instant>,
    is_covered: bool,
}

impl Watched {
    /// What to tell, if it is news, and when to look again.
    fn now(&mut self, sight: Sight, now: Instant) -> (Option<bool>, Option<Duration>) {
        if sight == Sight::Away {
            self.came = None;
        } else {
            self.came.get_or_insert(now);
        }
        if sight != Sight::Covered {
            self.covered_since = None;
            let was_covered = std::mem::replace(&mut self.is_covered, false);
            return (was_covered.then_some(false), None);
        }
        if self.is_covered {
            return (None, None);
        }
        let covered_at = *self.covered_since.get_or_insert(now) + COVERED_FOR;
        let drawn_at = self.came.map_or(now, |came| came + FIRST_COVERED_FOR);
        let left = covered_at.max(drawn_at).saturating_duration_since(now);
        self.is_covered = left.is_zero();
        (
            self.is_covered.then_some(true),
            (!self.is_covered).then_some(left),
        )
    }
}

thread_local! {
    static WATCHED: RefCell<HashMap<isize, Watched>> = RefCell::default();
    /// The programs whose windows cover one of ours, with what tells of their places.
    static COVERING: RefCell<HashMap<u32, HWINEVENTHOOK>> = RefCell::default();
    static TIMER: Cell<usize> = const { Cell::new(0) };
    /// When the timer rings for what Windows has said.
    static RINGS_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    static LOOKED_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Whether this program may ask what a person sees. It may not while the screen is locked.
    static MAY_ASK: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Tells `hears` each time that the window is covered whole, or is not any more.
pub fn follow_cover(window: &Window, hears: impl Fn(bool) + 'static) {
    if MAY_ASK.get().is_none() {
        MAY_ASK.set(Some(shows_our_desktop()));
        for (first, last) in TOLD {
            // The app has windows until it ends, and Windows takes the hook back then.
            hook(first, last, 0);
        }
    }
    let watched = Watched {
        hears: Rc::new(hears),
        came: None,
        covered_since: None,
        is_covered: false,
    };
    WATCHED.with(|all| all.borrow_mut().insert(window.hwnd(), watched));
    look_in(TOGETHER);
}

fn hook(first: u32, last: u32, process: u32) -> HWINEVENTHOOK {
    // SAFETY: `told` lives as long as the program, and is called on this thread, which takes messages.
    unsafe {
        SetWinEventHook(
            first,
            last,
            None,
            Some(told),
            process,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    }
}

extern "system" fn told(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let is_of_a_window = || {
        // SAFETY: the call only reads, and takes any handle.
        object == OBJID_WINDOW.0 && unsafe { GetAncestor(window, GA_ROOT) } == window
    };
    let now = Instant::now();
    let looked = LOOKED_AT.get().map(|at| now.duration_since(at));
    let wait = wait_after(event, looked);
    let is_sooner = RINGS_AT.get().is_none_or(|at| now + wait < at);
    if is_sooner && (event == EVENT_SYSTEM_DESKTOPSWITCH || is_of_a_window()) {
        RINGS_AT.set(Some(now + wait));
        look_in(wait);
    }
}

/// How soon to look after an event, when the last look was so long ago. What a person does to a window waits for nothing.
fn wait_after(event: u32, looked: Option<Duration>) -> Duration {
    let is_of_a_person = event < EVENT_OBJECT_SHOW;
    match looked {
        Some(looked) if !is_of_a_person => APART.saturating_sub(looked).max(TOGETHER),
        _ => TOGETHER,
    }
}

fn look_in(wait: Duration) {
    let wait = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: `rings` lives as long as the program. With the number of a timer it is set anew.
    TIMER.set(unsafe { SetTimer(None, TIMER.get(), wait, Some(rings)) });
}

extern "system" fn rings(_: HWND, _: u32, timer: usize, _: u32) {
    // SAFETY: the timer is of this thread. One that has gone needs nothing more.
    let _ = unsafe { KillTimer(None, timer) };
    TIMER.set(0);
    RINGS_AT.set(None);
    look();
    LOOKED_AT.set(Some(Instant::now()));
}

fn look() {
    let is_locked = MAY_ASK.get() == Some(true) && !shows_our_desktop();
    let mut seen = Looked {
        left: WATCHED.with(|all| all.borrow().keys().copied().collect()),
        above: Vec::new(),
        sights: Vec::new(),
        covering: Vec::new(),
    };
    // It ends with an error when `next` has seen enough.
    // SAFETY: `seen` outlives the call, and `next` takes it for what it is.
    let _ = unsafe { EnumWindows(Some(next), LPARAM(&raw mut seen as isize)) };
    let now = Instant::now();
    let mut news = Vec::new();
    let mut again: Option<Duration> = None;
    WATCHED.with(|all| {
        let mut all = all.borrow_mut();
        // What is not among the windows has been closed.
        all.retain(|window, _| !seen.left.contains(window));
        for (window, sight) in &seen.sights {
            let Some(watched) = all.get_mut(window) else {
                continue;
            };
            let sight = if is_locked && *sight == Sight::Seen {
                Sight::Covered
            } else {
                *sight
            };
            let (is_news, wait) = watched.now(sight, now);
            news.extend(is_news.map(|is_covered| (Rc::clone(&watched.hears), is_covered)));
            again = again.into_iter().chain(wait).min();
        }
    });
    listen_to(&seen.covering);
    if let Some(wait) = again {
        look_in(wait.max(TOGETHER));
    }
    // Without the list, because whoever hears it may open a window.
    for (hears, is_covered) in news {
        hears(is_covered);
    }
}

/// Hears of each place that the windows of these programs take, and of no other.
fn listen_to(programs: &[u32]) {
    COVERING.with(|covering| {
        let mut covering = covering.borrow_mut();
        covering.retain(|program, hook| {
            let stays = programs.contains(program);
            if !stays {
                // One of a program that has ended is gone already.
                // SAFETY: the hook was made on this thread.
                let _ = unsafe { UnhookWinEvent(*hook) };
            }
            stays
        });
        for program in programs {
            let place = EVENT_OBJECT_LOCATIONCHANGE;
            covering
                .entry(*program)
                .or_insert_with(|| hook(place, place, *program));
        }
    });
}

/// What one walk through the windows finds, from the first to the last.
struct Looked {
    /// The windows of ours that were not met yet.
    left: Vec<isize>,
    /// Where the windows lie that cover what is behind them, and whose they are.
    above: Vec<(RECT, u32)>,
    sights: Vec<(isize, Sight)>,
    covering: Vec<u32>,
}

extern "system" fn next(window: HWND, looked: LPARAM) -> BOOL {
    // SAFETY: `look` hands this in, and waits until the walk is over.
    let looked = unsafe { &mut *(looked.0 as *mut Looked) };
    let number = window.0 as isize;
    if let Some(at) = looked.left.iter().position(|left| *left == number) {
        looked.left.swap_remove(at);
        let sight = sight_of(window, &looked.above);
        if sight == Sight::Covered {
            let ours = place_of(window).unwrap_or_default();
            let lie_over_it = looked
                .above
                .iter()
                .filter(|(place, _)| !is_empty(cut_to(ours, *place)));
            looked
                .covering
                .extend(lie_over_it.map(|(_, program)| *program));
        }
        looked.sights.push((number, sight));
    }
    if looked.left.is_empty() {
        return false.into();
    }
    if let Some(place) = covers(window) {
        let mut program = 0;
        // SAFETY: `program` outlives the call, which takes any handle.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut program)) };
        looked.above.push((place, program));
    }
    true.into()
}

fn sight_of(window: HWND, above: &[(RECT, u32)]) -> Sight {
    // SAFETY: the calls only read, and take any handle.
    let (is_there, is_in_front) = unsafe {
        let is_there = IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool();
        (is_there, GetForegroundWindow() == window)
    };
    if !is_there {
        return Sight::Away;
    }
    // Somebody types into the one in front, whatever lies over it.
    if is_in_front {
        return Sight::Seen;
    }
    // On another desktop.
    if is_cloaked(window) {
        return Sight::Covered;
    }
    let is_covered = place_of(window).is_some_and(|place| {
        is_nothing_left(
            cut_to(place, all_screens()),
            above.iter().map(|(place, _)| *place),
        )
    });
    if is_covered {
        Sight::Covered
    } else {
        Sight::Seen
    }
}

/// Whether these places take all of an area. One without a size is no area.
fn is_nothing_left(area: RECT, places: impl Iterator<Item = RECT>) -> bool {
    if is_empty(area) {
        return false;
    }
    let mut left = vec![area];
    for place in places {
        left = left
            .into_iter()
            .flat_map(|part| without(part, place))
            .collect();
        if left.is_empty() {
            return true;
        }
    }
    false
}

const fn is_empty(area: RECT) -> bool {
    area.left >= area.right || area.top >= area.bottom
}

fn cut_to(area: RECT, other: RECT) -> RECT {
    RECT {
        left: area.left.max(other.left),
        top: area.top.max(other.top),
        right: area.right.min(other.right),
        bottom: area.bottom.min(other.bottom),
    }
}

/// What is left of an area under a place: above it, below it, and at both of its sides.
fn without(area: RECT, place: RECT) -> impl Iterator<Item = RECT> {
    let hidden = cut_to(area, place);
    let parts = if is_empty(hidden) {
        [area, RECT::default(), RECT::default(), RECT::default()]
    } else {
        let (top, bottom) = (hidden.top, hidden.bottom);
        [
            RECT {
                bottom: top,
                ..area
            },
            RECT {
                top: bottom,
                ..area
            },
            RECT {
                top,
                bottom,
                right: hidden.left,
                ..area
            },
            RECT {
                top,
                bottom,
                left: hidden.right,
                ..area
            },
        ]
    };
    parts.into_iter().filter(|part| !is_empty(*part))
}

fn all_screens() -> RECT {
    // SAFETY: the calls only read.
    let [left, top, width, height] = unsafe {
        [
            SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
            SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN,
        ]
        .map(|what| GetSystemMetrics(what))
    };
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// Where a window lies when nothing shows through it. These are the rules of Chromium's `IsWindowVisibleAndFullyOpaque`.
fn covers(window: HWND) -> Option<RECT> {
    // SAFETY: the calls only read, take any handle, and write to what outlives them.
    let is_solid = unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let extended = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        let mut class = [0; 32];
        let length = usize::try_from(GetClassNameW(window, &mut class)).unwrap_or_default();
        let class = String::from_utf16_lossy(class.get(..length).unwrap_or_default());
        may_cover(style, extended, &class)
            && (extended & WS_EX_LAYERED.0 == 0 || is_layer_solid(window))
            && GetWindowRgnBox(window, &mut RECT::default()) != COMPLEXREGION
    };
    if !is_solid || is_cloaked(window) {
        return None;
    }
    place_of(window)
}

/// Whether a window of this kind stays and is solid. A menu goes again, and what lies in the taskbar's list no more is often larger
/// than what it shows.
fn may_cover(style: u32, extended: u32, class: &str) -> bool {
    let is_taskbar = class == "Shell_TrayWnd";
    let is_passing = style & WS_POPUP.0 != 0 && !class.starts_with("Chrome_WidgetWin_");
    extended & WS_EX_TRANSPARENT.0 == 0
        && (is_taskbar || (extended & WS_EX_TOOLWINDOW.0 == 0 && !is_passing))
}

fn is_layer_solid(window: HWND) -> bool {
    let (mut alpha, mut flags) = (0, LAYERED_WINDOW_ATTRIBUTES_FLAGS::default());
    let mut color = COLORREF::default();
    // SAFETY: the call takes any handle, and all three outlive it. It fails for a window that draws its own see-through parts.
    let is_known = unsafe {
        GetLayeredWindowAttributes(
            window,
            Some(&raw mut color),
            Some(&raw mut alpha),
            Some(&raw mut flags),
        )
    };
    is_known.is_ok()
        && !flags.contains(LWA_COLORKEY)
        && (!flags.contains(LWA_ALPHA) || alpha == 255)
}

/// Asks the part of Windows that lays the windows over each other.
fn asked<T: Default>(window: HWND, what: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut answer = T::default();
    // SAFETY: `answer` outlives the call, which hears how large it is.
    let is_known = unsafe {
        DwmGetWindowAttribute(
            window,
            what,
            (&raw mut answer).cast(),
            size_of::<T>() as u32,
        )
    };
    is_known.is_ok().then_some(answer)
}

fn is_cloaked(window: HWND) -> bool {
    asked::<u32>(window, DWMWA_CLOAKED).is_some_and(|why| why != 0)
}

/// Without the edges that nobody sees.
fn place_of(window: HWND) -> Option<RECT> {
    asked(window, DWMWA_EXTENDED_FRAME_BOUNDS)
}

/// Whether the screen shows the desktop with the programs, and not the one of the lock screen.
fn shows_our_desktop() -> bool {
    // SAFETY: the desktop is closed again right away.
    unsafe {
        let desktop = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS);
        // It is ours, so it can be closed.
        desktop.map(|desktop| drop(CloseDesktop(desktop))).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use tauri_runtime::RuntimeInitArgs;
    use tauri_runtime::window::WindowBuilder as _;
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, WS_CAPTION, WS_VISIBLE,
    };

    use super::*;
    use crate::builder::Builder;

    fn place(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_window_is_covered_when_nothing_of_it_is_left() {
        let ours = place(100, 100, 500, 400);
        let covered = |places: &[RECT]| is_nothing_left(ours, places.iter().copied());
        assert!(!covered(&[]));
        assert!(covered(&[ours]));
        assert!(covered(&[place(0, 0, 900, 900)]));
        // One pixel is left, at each side in turn.
        for (left, top, right, bottom) in [(1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1)] {
            assert!(!covered(&[place(
                100 + left,
                100 + top,
                500 - right,
                400 - bottom
            )]));
        }
        // Two that cover it together, and the same with a gap between them.
        assert!(covered(&[place(0, 0, 300, 900), place(300, 0, 900, 900)]));
        assert!(!covered(&[place(0, 0, 300, 900), place(301, 0, 900, 900)]));
        // A hole in the middle, until something lies in it.
        let around = [
            place(0, 0, 900, 200),
            place(0, 300, 900, 900),
            place(0, 200, 200, 300),
            place(300, 200, 900, 300),
        ];
        assert!(!covered(&around));
        let with_the_middle: Vec<RECT> = around
            .into_iter()
            .chain([place(200, 200, 300, 300)])
            .collect();
        assert!(covered(&with_the_middle));
        // Beside it.
        assert!(!covered(&[place(500, 100, 900, 400)]));
    }

    #[test]
    fn only_what_is_on_a_screen_has_to_be_covered_and_nothing_is_no_window() {
        let screens = place(0, 0, 1000, 800);
        let half_out = cut_to(place(800, 0, 1200, 800), screens);
        assert!(is_nothing_left(
            half_out,
            [place(800, 0, 1000, 800)].into_iter()
        ));
        let outside = cut_to(place(1100, 0, 1200, 800), screens);
        assert!(!is_nothing_left(outside, [screens].into_iter()));
    }

    #[test]
    fn a_menu_a_floating_and_a_see_through_window_cover_nothing() {
        let (usual, popup) = ((WS_CAPTION | WS_VISIBLE).0, (WS_POPUP | WS_VISIBLE).0);
        assert!(may_cover(usual, 0, "Notepad"));
        assert!(!may_cover(usual, WS_EX_TRANSPARENT.0, "Notepad"));
        assert!(!may_cover(usual, WS_EX_TOOLWINDOW.0, "Notepad"));
        assert!(!may_cover(popup, 0, "#32768"));
        // A window of a browser or an Electron app, and the taskbar.
        assert!(may_cover(popup, 0, "Chrome_WidgetWin_1"));
        assert!(may_cover(popup, WS_EX_TOOLWINDOW.0, "Shell_TrayWnd"));
    }

    fn watched() -> Watched {
        Watched {
            hears: Rc::new(|_| {}),
            came: None,
            covered_since: None,
            is_covered: false,
        }
    }

    #[test]
    fn a_window_rests_late_and_is_back_at_once() {
        let mut window = watched();
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        assert_eq!(window.now(Sight::Seen, at(0)), (None, None));
        let second = Duration::from_secs(1);
        assert_eq!(window.now(Sight::Covered, at(20)), (None, Some(second)));
        assert_eq!(window.now(Sight::Covered, at(21)), (Some(true), None));
        assert_eq!(window.now(Sight::Covered, at(22)), (None, None), "no news");
        assert_eq!(window.now(Sight::Seen, at(23)), (Some(false), None));
        // Somebody goes through his windows: each second begins anew.
        assert_eq!(window.now(Sight::Covered, at(24)), (None, Some(second)));
        assert_eq!(window.now(Sight::Seen, at(24)), (None, None));
        assert_eq!(window.now(Sight::Covered, at(25)), (None, Some(second)));
        assert_eq!(window.now(Sight::Covered, at(26)), (Some(true), None));
        // Its page has another reason to rest now, and hears that this one is gone.
        assert_eq!(window.now(Sight::Away, at(27)), (Some(false), None));
    }

    #[test]
    fn a_window_that_opens_behind_others_draws_its_board_first() {
        let mut window = watched();
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        // It waits hidden for as long as it likes, and that is no time to draw in.
        assert_eq!(window.now(Sight::Away, at(0)), (None, None));
        let left = |seconds| (None, Some(Duration::from_secs(seconds)));
        assert_eq!(window.now(Sight::Covered, at(100)), left(10));
        assert_eq!(window.now(Sight::Covered, at(104)), left(6));
        assert_eq!(window.now(Sight::Covered, at(110)), (Some(true), None));
    }

    #[test]
    fn a_busy_program_is_looked_at_now_and_then_and_a_person_at_once() {
        let ago = |milliseconds| Some(Duration::from_millis(milliseconds));
        for event in [
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_CLOAKED,
        ] {
            assert_eq!(wait_after(event, None), TOGETHER);
            assert_eq!(wait_after(event, ago(1000)), TOGETHER);
            assert_eq!(wait_after(event, ago(0)), APART);
            assert_eq!(wait_after(event, ago(50)), Duration::from_millis(100));
        }
        for event in [
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_MOVESIZEEND,
            EVENT_SYSTEM_MINIMIZEEND,
            EVENT_SYSTEM_DESKTOPSWITCH,
        ] {
            assert_eq!(wait_after(event, ago(0)), TOGETHER);
        }
    }

    // runs-here: its window is never on the screen, and goes with the test
    #[test]
    fn a_window_that_is_hidden_hears_nothing_and_one_that_is_gone_is_forgotten() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = Builder::new().visible(false).build(&events).unwrap();
        let heard = Rc::new(Cell::new(0));
        let hears = Rc::clone(&heard);
        follow_cover(&window, move |_| hears.set(hears.get() + 1));
        look();
        let count = || WATCHED.with(|all| all.borrow().len());
        assert_eq!((heard.get(), count()), (0, 1));
        drop(window);
        // The window goes with a message to itself.
        let mut message = MSG::default();
        // SAFETY: `message` outlives both calls.
        while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: as above.
            unsafe { DispatchMessageW(&raw const message) };
        }
        look();
        assert_eq!((heard.get(), count()), (0, 0));
    }

    /// What a look costs on this computer, with the windows that are open on it.
    // runs-here: it only asks Windows which windows there are
    #[test]
    fn a_look_takes_a_moment() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = Builder::new().visible(false).build(&events).unwrap();
        follow_cover(&window, |_| {});
        let begins = Instant::now();
        for _ in 0..100 {
            look();
        }
        let one = begins.elapsed() / 100;
        println!("one look: {one:?}");
        assert!(one < Duration::from_millis(20), "{one:?}");
    }
}
