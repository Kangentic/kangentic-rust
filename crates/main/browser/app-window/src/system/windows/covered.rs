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
    EVENT_OBJECT_CLOAKED, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_REORDER,
    EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, EnumWindows,
    GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetDesktopWindow,
    GetForegroundWindow, GetLayeredWindowAttributes, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, KillTimer,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LWA_COLORKEY, OBJID_WINDOW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetTimer, WINEVENT_OUTOFCONTEXT,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::BOOL;

use crate::cover::{Sight, Watched};

mod screen;

/// What Windows says at one moment is looked at once.
const TOGETHER: Duration = Duration::from_millis(16);
/// How far apart two looks are while some program shows, hides or moves its windows all the time. A look takes half a millisecond at the most.
const APART: Duration = Duration::from_millis(150);
/// What a person does to a window. It is always heard.
const DONE: [(u32, u32); 4] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH),
];
/// What a program can do all the time. Where a window lies is only asked of those with one in front of ours.
const BUSY: [(u32, u32); 2] = [
    // With the one between them, that a window comes before or behind another one.
    (EVENT_OBJECT_SHOW, EVENT_OBJECT_REORDER),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];
/// The first and the last event, and the program that they are heard of. 0 is all programs.
type Heard = (u32, u32, u32);

thread_local! {
    static WATCHED: RefCell<HashMap<isize, Watched>> = RefCell::default();
    /// What a busy program can ring all the time: `BUSY`, and the places of the programs with a window in front of one of ours. A window
    /// that grows until it covers ours tells nothing else. None hears between an event and the look that it asked for.
    static RINGING: RefCell<HashMap<Heard, Option<HWINEVENTHOOK>>> = RefCell::default();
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
        for (first, last) in DONE {
            // The app has windows until it ends, and Windows takes the hook back then.
            hook((first, last, 0));
        }
        listen_to(&[]);
        screen::follow();
    }
    let watched = Watched::new(hears);
    WATCHED.with(|all| all.borrow_mut().insert(window.hwnd(), watched));
    look_in(TOGETHER);
}

fn hook((first, last, process): Heard) -> HWINEVENTHOOK {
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
        // SAFETY: the calls only read, and take any handle.
        unsafe {
            match event {
                // The desktop has the order of all windows. In another one it is about the parts of a window.
                EVENT_OBJECT_REORDER => window == GetDesktopWindow(),
                // One that is gone by now has no root, and it may have covered ours.
                EVENT_OBJECT_HIDE if !IsWindow(Some(window)).as_bool() => object == OBJID_WINDOW.0,
                _ => object == OBJID_WINDOW.0 && GetAncestor(window, GA_ROOT) == window,
            }
        }
    };
    let now = Instant::now();
    let looked = LOOKED_AT.get().map(|at| now.duration_since(at));
    let wait = wait_after(event, looked);
    let is_sooner = RINGS_AT.get().is_none_or(|at| now + wait < at);
    if is_sooner && (event == EVENT_SYSTEM_DESKTOPSWITCH || is_of_a_window()) {
        look_in(wait);
        // Without a timer the next event has to ask for the look.
        RINGS_AT.set((TIMER.get() != 0).then_some(now + wait));
        // What comes until then changes nothing, and each event would cost.
        if event >= EVENT_OBJECT_SHOW && TIMER.get() != 0 {
            hear_less();
        }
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
    // Before the look, so that what happens during it is not missed.
    hear_again();
    let is_open = shows_our_desktop();
    if is_open {
        MAY_ASK.set(Some(true));
    }
    look(screen::is_off() || (MAY_ASK.get() == Some(true) && !is_open));
    LOOKED_AT.set(Some(Instant::now()));
}

/// While the screen is locked or off, nobody sees a window that would be seen.
fn look(is_dark: bool) {
    let mut seen = Looked::default();
    WATCHED.with(|all| {
        // SAFETY: the call takes any handle.
        all.borrow_mut()
            .retain(|window, _| unsafe { IsWindow(Some(HWND(*window as *mut _))) }.as_bool());
        for window in all.borrow().keys() {
            seen.ask(*window);
        }
    });
    seen.walk();
    let now = Instant::now();
    let mut news = Vec::new();
    let mut again: Option<Duration> = None;
    WATCHED.with(|all| {
        for (window, watched) in all.borrow_mut().iter_mut() {
            let sights = seen.sights.iter().filter(|(number, _)| number == window);
            for (_, sight) in sights {
                let sight = match *sight {
                    Sight::Seen if is_dark => Sight::Covered,
                    sight => sight,
                };
                let (is_news, wait) = watched.now(sight, now);
                news.extend(is_news.map(|is_covered| (Rc::clone(&watched.hears), is_covered)));
                again = again.into_iter().chain(wait).min();
            }
        }
    });
    // Another program can move ours out from under its cover.
    let is_covered = seen
        .sights
        .iter()
        .any(|(_, sight)| *sight == Sight::Covered);
    seen.in_front.extend(is_covered.then(std::process::id));
    listen_to(&seen.in_front);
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
    let place = EVENT_OBJECT_LOCATIONCHANGE;
    let of_all = BUSY.map(|(first, last)| (first, last, 0));
    let places = programs.iter().map(|program| (place, place, *program));
    let wanted: Vec<Heard> = of_all.into_iter().chain(places).collect();
    RINGING.with(|ringing| {
        let mut ringing = ringing.borrow_mut();
        ringing.retain(|heard, hook| {
            let stays = wanted.contains(heard);
            if !stays {
                unhook(hook);
            }
            stays
        });
        for heard in wanted {
            ringing.entry(heard).or_insert_with(|| Some(hook(heard)));
        }
    });
}

fn unhook(hook: &mut Option<HWINEVENTHOOK>) {
    if let Some(hook) = hook.take() {
        // One of a program that has ended is gone already.
        // SAFETY: the hook was made on this thread.
        let _ = unsafe { UnhookWinEvent(hook) };
    }
}

fn hear_less() {
    RINGING.with(|ringing| ringing.borrow_mut().values_mut().for_each(unhook));
}

fn hear_again() {
    RINGING.with(|ringing| {
        for (heard, there) in ringing.borrow_mut().iter_mut() {
            there.get_or_insert_with(|| hook(*heard));
        }
    });
}

/// What one walk through the windows finds, from the first until nothing is left to ask.
#[derive(Default)]
struct Looked {
    /// The windows of ours whose answer the walk has to find, and what is not covered of each until here.
    left: Vec<(isize, Vec<RECT>)>,
    /// Whose windows were met that cover what is behind them.
    met: Vec<u32>,
    sights: Vec<(isize, Sight)>,
    /// The programs whose windows made an answer. What another one does changes none.
    in_front: Vec<u32>,
}

impl Looked {
    /// Says at once what a window of ours is, or leaves it to the walk.
    fn ask(&mut self, number: isize) {
        let window = HWND(number as *mut _);
        // SAFETY: the calls only read, and take any handle.
        let (is_there, is_in_front) = unsafe {
            let is_there = IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool();
            (is_there, GetForegroundWindow() == window)
        };
        let place = || place_of(window).map(|place| cut_to(place, all_screens()));
        match at_once(is_there, is_in_front, || is_cloaked(window), place) {
            Ok(sight) => self.sights.push((number, sight)),
            Err(place) => self.left.push((number, vec![place])),
        }
    }

    fn walk(&mut self) {
        if !self.left.is_empty() {
            // It ends with an error when `next` has seen enough.
            // SAFETY: `self` outlives the call, and `next` takes it for what it is.
            let _ = unsafe { EnumWindows(Some(next), LPARAM(&raw mut *self as isize)) };
        }
    }

    /// Takes a window that the walk has met. `cover` is its place when nothing shows through it, and whose it is.
    fn meet(&mut self, number: isize, cover: impl FnOnce() -> Option<(RECT, u32)>) {
        if let Some(at) = self.left.iter().position(|(left, _)| *left == number) {
            self.left.swap_remove(at);
            self.answer(number, Sight::Seen);
        }
        if self.left.is_empty() {
            return;
        }
        let Some((place, program)) = cover() else {
            return;
        };
        self.met.push(program);
        for (_, left) in &mut self.left {
            cut_out(left, place);
        }
        let covered = self.left.extract_if(.., |(_, left)| left.is_empty());
        for (number, _) in covered.collect::<Vec<_>>() {
            self.answer(number, Sight::Covered);
        }
    }

    fn answer(&mut self, number: isize, sight: Sight) {
        self.sights.push((number, sight));
        self.in_front.extend(&self.met);
    }
}

/// What a window is whatever lies over it, or the place on the screens that others would have to cover.
fn at_once(
    is_there: bool,
    is_in_front: bool,
    is_cloaked: impl FnOnce() -> bool,
    place: impl FnOnce() -> Option<RECT>,
) -> Result<Sight, RECT> {
    if !is_there {
        return Ok(Sight::Away);
    }
    // Somebody types into it.
    if is_in_front {
        return Ok(Sight::Seen);
    }
    // On another desktop.
    if is_cloaked() {
        return Ok(Sight::Covered);
    }
    match place() {
        Some(place) if !is_empty(place) => Err(place),
        _ => Ok(Sight::Seen),
    }
}

extern "system" fn next(window: HWND, looked: LPARAM) -> BOOL {
    // SAFETY: `walk` hands this in, and waits until the walk is over.
    let looked = unsafe { &mut *(looked.0 as *mut Looked) };
    looked.meet(window.0 as isize, || {
        let place = covers(window)?;
        let mut program = 0;
        // SAFETY: `program` outlives the call, which takes any handle.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut program)) };
        Some((place, program))
    });
    (!looked.left.is_empty()).into()
}

/// Takes a place out of what is left of an area.
fn cut_out(left: &mut Vec<RECT>, place: RECT) {
    *left = left.iter().flat_map(|part| without(*part, place)).collect();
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
    use tao::event_loop::EventLoop;
    use tauri_runtime::RuntimeInitArgs;
    use tauri_runtime::window::WindowBuilder as _;
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::{CreateEllipticRgn, CreateRectRgn, SetWindowRgn};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, HWND_BOTTOM, MSG, PM_REMOVE,
        PeekMessageW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
        SetWindowLongPtrW, SetWindowPos, WINDOW_EX_STYLE, WS_CAPTION, WS_VISIBLE,
    };
    use windows::core::w;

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

    fn is_nothing_left(area: RECT, places: &[RECT]) -> bool {
        let mut left = vec![area];
        for place in places {
            cut_out(&mut left, *place);
        }
        left.is_empty()
    }

    #[test]
    fn a_walk_ends_when_all_is_known_and_only_who_made_the_answer_is_listened_to() {
        let (first, second, all) = (place(0, 0, 100, 100), place(200, 0, 300, 100), 0..5);
        // The windows from the first to the last: two of others, ours, one of others, and our second.
        let walk = |others: [(RECT, u32); 3]| {
            let mut looked = Looked {
                left: vec![(3, vec![first]), (5, vec![second])],
                ..Looked::default()
            };
            let covers = [
                Some(others[0]),
                Some(others[1]),
                Some((first, 9)),
                Some(others[2]),
                None,
            ];
            let mut met = 0;
            for (at, cover) in all.clone().zip(covers) {
                if looked.left.is_empty() {
                    break;
                }
                met += 1;
                looked.meet(at + 1, || cover);
            }
            looked.sights.sort_by_key(|(number, _)| *number);
            (met, looked.sights, looked.in_front)
        };
        let beside = place(500, 500, 600, 600);
        // The first covers both, and nobody asks further.
        let over_both = (place(0, 0, 900, 900), 1);
        let (met, sights, in_front) = walk([over_both, (beside, 2), (beside, 3)]);
        assert_eq!(met, 1);
        assert_eq!(sights, [(3, Sight::Covered), (5, Sight::Covered)]);
        assert!(in_front.iter().all(|program| *program == 1));
        // Ours is seen, and the second is covered by one that lies behind ours.
        let (met, sights, in_front) = walk([(beside, 1), (beside, 2), (second, 3)]);
        assert_eq!(met, 4);
        assert_eq!(sights, [(3, Sight::Seen), (5, Sight::Covered)]);
        assert!(
            [1, 2, 3, 9]
                .iter()
                .all(|program| in_front.contains(program))
        );
        // Nothing covers either.
        let (met, sights, _) = walk([(beside, 1), (beside, 2), (beside, 3)]);
        assert_eq!(met, 5);
        assert_eq!(sights, [(3, Sight::Seen), (5, Sight::Seen)]);
    }

    #[test]
    fn a_window_is_covered_when_nothing_of_it_is_left() {
        let ours = place(100, 100, 500, 400);
        let covered = |places: &[RECT]| is_nothing_left(ours, places);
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
        assert!(is_nothing_left(half_out, &[place(800, 0, 1000, 800)]));
        let outside = cut_to(place(1100, 0, 1200, 800), screens);
        assert!(is_empty(outside) && !is_empty(half_out));
    }

    #[test]
    fn a_window_in_front_is_seen_and_one_on_another_desktop_is_not() {
        let there = place(0, 0, 100, 100);
        let of = |is_there, is_in_front, is_cloaked: bool, place| {
            at_once(is_there, is_in_front, || is_cloaked, || place)
        };
        assert_eq!(of(false, true, false, Some(there)), Ok(Sight::Away));
        assert_eq!(of(true, true, true, Some(there)), Ok(Sight::Seen));
        assert_eq!(of(true, false, true, Some(there)), Ok(Sight::Covered));
        // The others have to cover this place.
        assert_eq!(of(true, false, false, Some(there)), Err(there));
        // On no screen, and one that Windows says nothing of.
        assert_eq!(
            of(true, false, false, Some(place(5, 0, 5, 9))),
            Ok(Sight::Seen)
        );
        assert_eq!(of(true, false, false, None), Ok(Sight::Seen));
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

    /// A window that shows, outside of all screens and behind all others.
    pub(super) fn far_away(events: &EventLoop<()>) -> Window {
        let window = Builder::new()
            .visible(false)
            .skip_taskbar(true)
            .build(events)
            .unwrap();
        let flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW;
        // SAFETY: the window is of this thread.
        unsafe {
            SetWindowPos(
                HWND(window.hwnd() as *mut _),
                Some(HWND_BOTTOM),
                -30_000,
                -30_000,
                0,
                0,
                flags,
            )
        }
        .unwrap();
        window
    }

    // runs-here: its window lies outside of all screens, takes no keyboard and goes with the test
    #[test]
    fn a_window_hears_that_the_screen_is_locked_and_open_again() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = far_away(&events);
        let number = window.hwnd();
        let heard = Rc::new(RefCell::new(Vec::new()));
        let hears = Rc::clone(&heard);
        follow_cover(&window, |_| {});
        // The second one to hear takes the place of the first.
        follow_cover(&window, move |is_covered| {
            hears.borrow_mut().push(is_covered);
        });
        let told = || heard.borrow().clone();
        look(false);
        assert!(told().is_empty());
        // A window that has just come draws its board first, and somebody looks again.
        rings(HWND::default(), 0, TIMER.get(), 0);
        look(true);
        assert!(told().is_empty() && TIMER.get() != 0);
        // It is there for a while.
        let earlier = Instant::now().checked_sub(Duration::from_secs(20)).unwrap();
        WATCHED.with(|all| {
            let mut all = all.borrow_mut();
            let watched = all.get_mut(&number).unwrap();
            watched.now(Sight::Away, earlier);
            watched.now(Sight::Covered, earlier);
        });
        look(true);
        assert_eq!(told(), [true]);
        look(false);
        assert_eq!(told(), [true, false]);
    }

    /// Windows cloaks each window of another desktop. A program can cloak its own, which reads the same.
    // runs-here: its window lies outside of all screens, takes no keyboard and goes with the test
    #[test]
    fn a_window_that_windows_has_cloaked_is_covered_and_covers_nothing() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = far_away(&events);
        let number = window.hwnd();
        let ours = HWND(number as *mut _);
        let sight = || {
            let mut looked = Looked::default();
            looked.ask(number);
            looked.sights
        };
        assert_eq!(sight(), [(number, Sight::Seen)]);
        assert!(covers(ours).is_some());
        let cloak = |is_cloaked: bool| {
            let is_cloaked = BOOL::from(is_cloaked);
            // SAFETY: the window is of this thread, and the call reads one `BOOL` that outlives it.
            unsafe {
                DwmSetWindowAttribute(
                    ours,
                    DWMWA_CLOAK,
                    (&raw const is_cloaked).cast(),
                    size_of::<BOOL>() as u32,
                )
            }
            .unwrap();
        };
        cloak(true);
        assert_eq!(sight(), [(number, Sight::Covered)]);
        assert!(covers(ours).is_none());
        // Its own place is heard for as long as it is covered.
        follow_cover(&window, |_| {});
        let place = EVENT_OBJECT_LOCATIONCHANGE;
        let hears_ours =
            || RINGING.with_borrow(|all| all.contains_key(&(place, place, std::process::id())));
        look(false);
        assert!(hears_ours());
        cloak(false);
        assert_eq!(sight(), [(number, Sight::Seen)]);
        look(false);
        assert!(!hears_ours());
    }

    // runs-here: its window is never on the screen, and goes with the test
    #[test]
    fn a_window_that_lets_something_through_covers_nothing() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = Builder::new().visible(false).build(&events).unwrap();
        let ours = HWND(window.hwnd() as *mut _);
        // SAFETY: the window is of this thread.
        unsafe {
            let extended = GetWindowLongPtrW(ours, GWL_EXSTYLE);
            SetWindowLongPtrW(ours, GWL_EXSTYLE, extended | WS_EX_LAYERED.0 as isize);
        }
        assert!(
            !is_layer_solid(ours),
            "it has not said what it lets through"
        );
        for (alpha, flags, is_solid) in [
            (255, LWA_ALPHA, true),
            (254, LWA_ALPHA, false),
            (255, LWA_COLORKEY, false),
        ] {
            // SAFETY: as above.
            unsafe { SetLayeredWindowAttributes(ours, COLORREF(0), alpha, flags) }.unwrap();
            assert_eq!(is_layer_solid(ours), is_solid, "{alpha} {flags:?}");
        }
    }

    // runs-here: its window lies outside of all screens, takes no keyboard and goes with the test
    #[test]
    fn a_window_with_a_shape_covers_nothing() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = far_away(&events);
        let ours = HWND(window.hwnd() as *mut _);
        assert!(covers(ours).is_some());
        // SAFETY: the window is of this thread, and Windows owns each shape from then on.
        unsafe { SetWindowRgn(ours, Some(CreateEllipticRgn(0, 0, 90, 60)), false) };
        assert!(covers(ours).is_none());
        // SAFETY: as above.
        unsafe { SetWindowRgn(ours, Some(CreateRectRgn(0, 0, 90, 60)), false) };
        assert!(covers(ours).is_some());
    }

    // runs-here: its window is never on the screen, and goes with the test
    #[test]
    fn a_window_that_is_hidden_hears_nothing_and_one_that_is_gone_is_forgotten() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = Builder::new().visible(false).build(&events).unwrap();
        let heard = Rc::new(Cell::new(0));
        let hears = Rc::clone(&heard);
        follow_cover(&window, move |_| hears.set(hears.get() + 1));
        look(false);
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
        look(false);
        assert_eq!((heard.get(), count()), (0, 0));
    }

    // runs-here: its window is never on the screen, and goes with the test
    #[test]
    fn a_busy_program_is_not_heard_until_the_look_that_it_asked_for() {
        let events = super::super::events::<()>(RuntimeInitArgs::default(), true);
        let window = Builder::new().visible(false).build(&events).unwrap();
        follow_cover(&window, |_| {});
        let heard = || {
            RINGING.with(|all| {
                let all = all.borrow();
                (all.len(), all.values().flatten().count())
            })
        };
        let ours = HWND(window.hwnd() as *mut _);
        let tells_of = |event, handle| {
            told(
                HWINEVENTHOOK::default(),
                event,
                handle,
                OBJID_WINDOW.0,
                0,
                0,
                0,
            );
        };
        let tells = |event| tells_of(event, ours);
        look(false);
        let (all, hears) = heard();
        assert!(all >= BUSY.len());
        assert_eq!(hears, all);
        // The places of a program are heard for as long as it lies in front of ours.
        listen_to(&[std::process::id()]);
        assert_eq!(heard().0, BUSY.len() + 1);
        listen_to(&[]);
        assert_eq!(heard(), (BUSY.len(), BUSY.len()));
        let all = BUSY.len();
        // What a person does takes nothing off, and the look is on its way.
        tells(EVENT_SYSTEM_FOREGROUND);
        assert_eq!(heard(), (all, all));
        rings(HWND::default(), 0, TIMER.get(), 0);
        tells(EVENT_OBJECT_SHOW);
        assert_eq!(heard().1, 0);
        assert!(RINGS_AT.get().is_some() && TIMER.get() != 0);
        rings(HWND::default(), 0, TIMER.get(), 0);
        let (all, hears) = heard();
        assert_eq!(hears, all);
        assert!(all >= BUSY.len());
        // The parts of a window took another order, and that is nothing. Then the windows themselves did.
        tells(EVENT_OBJECT_REORDER);
        assert!(RINGS_AT.get().is_none());
        // SAFETY: the call only reads.
        tells_of(EVENT_OBJECT_REORDER, unsafe { GetDesktopWindow() });
        assert!(RINGS_AT.get().is_some());
        assert_eq!(heard().1, 0);
        rings(HWND::default(), 0, TIMER.get(), 0);
        // A cover that has closed can be gone before its word comes. One that is gone says nothing else that counts.
        // SAFETY: the class is one of Windows, and the window is of this thread and never shown.
        let gone = unsafe {
            let (look, class) = (WINDOW_EX_STYLE(0), w!("STATIC"));
            let made = CreateWindowExW(
                look, class, None, WS_POPUP, 0, 0, 9, 9, None, None, None, None,
            );
            let made = made.unwrap();
            DestroyWindow(made).unwrap();
            made
        };
        tells_of(EVENT_OBJECT_SHOW, gone);
        assert!(RINGS_AT.get().is_none());
        tells_of(EVENT_OBJECT_HIDE, gone);
        let later = RINGS_AT.get().unwrap();
        // What a person does comes before the look that a busy program asked for, and another desktop has no window.
        tells_of(EVENT_SYSTEM_DESKTOPSWITCH, gone);
        assert!(RINGS_AT.get().unwrap() < later);
    }

    /// What a look costs on this computer, with the windows that are open on it.
    // runs-here: it only asks Windows which windows there are
    #[test]
    fn a_look_takes_a_moment() {
        // A window that no other one is, so the walk goes past all windows that there are.
        let far = place(-90_000, 0, -89_000, 1000);
        let begins = Instant::now();
        for _ in 0..100 {
            let mut looked = Looked {
                left: vec![(0, vec![far])],
                ..Looked::default()
            };
            looked.walk();
            assert!(looked.sights.is_empty());
        }
        let one = begins.elapsed() / 100;
        println!("one look: {one:?}");
        assert!(one < Duration::from_millis(20), "{one:?}");
    }
}
