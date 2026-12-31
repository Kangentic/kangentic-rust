//! Hears what Windows tells every program: the session ends, because the computer shuts down or the person signs out, the
//! computer sleeps or wakes, and the screen is unlocked. `session-end` of a window and `powerMonitor` of Electron.
//!
//! In the original the main window hears the first. Here the core outlives its window and writes the end of the run, so it
//! hears Windows itself, through a window of its own that nobody sees. A window for messages alone would not be told.

use crate::window_messages::SystemEvent;

/// Hears them until this is dropped.
pub struct SystemEvents {
    window: on_windows::Listening,
}

impl SystemEvents {
    /// `told` runs on a thread of its own. Windows goes on once it returns, and may then end or stop this process.
    pub fn hear(told: impl Fn(SystemEvent) + Send + 'static) -> std::io::Result<Self> {
        let window = on_windows::Listening::start(Box::new(told))?;
        Ok(Self { window })
    }
}

impl Drop for SystemEvents {
    fn drop(&mut self) {
        self.window.close();
    }
}

mod on_windows {
    use std::cell::{Cell, RefCell};
    use std::io;
    use std::sync::mpsc;
    use std::thread;

    use windows::Win32::Foundation::{
        ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::System::Power::{
        HPOWERNOTIFY, RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
    };
    use windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow,
        DispatchMessageW, GetMessageW, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PostMessageW,
        PostQuitMessage, RegisterClassW, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY,
        WM_ENDSESSION, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_OVERLAPPED,
        WTS_SESSION_UNLOCK,
    };
    use windows::core::{PCWSTR, w};

    use super::SystemEvent;

    /// `crates/app/drive/compare-session-end.mjs` looks for it.
    const CLASS: PCWSTR = w!("KangenticPortSystemEvents");

    /// Ends the window. `WM_CLOSE` can come from any program that closes the app, and the core stays then.
    const ENDS: u32 = WM_APP;

    type Told = Box<dyn Fn(SystemEvent) + Send>;

    thread_local! {
        /// What the one window of this thread calls.
        static TOLD: RefCell<Option<Told>> = const { RefCell::new(None) };
        /// Chromium tells a sleep once, and a wake only after a sleep. Windows can say each more than once.
        static SLEEPS: Cell<bool> = const { Cell::new(false) };
        static ASKED: Cell<Asked> = const { Cell::new(Asked { unlocks: false, sleep: None }) };
    }

    /// What Windows tells only a window that asks for it.
    #[derive(Clone, Copy, Default)]
    struct Asked {
        unlocks: bool,
        sleep: Option<HPOWERNOTIFY>,
    }

    /// The address of the window, which any thread may post to.
    pub struct Listening(isize);

    impl Listening {
        pub fn start(told: Told) -> io::Result<Self> {
            let (made, is_made) = mpsc::channel();
            thread::Builder::new()
                .name("system-events".to_owned())
                .spawn(move || {
                    TOLD.set(Some(told));
                    let window = make();
                    if let Ok(window) = window {
                        ASKED.set(ask_for_the_rest(window));
                    }
                    let is_there = window.is_ok();
                    // It fails only when nobody waits any more.
                    let _ = made.send(window);
                    if is_there {
                        run();
                    }
                })?;
            is_made
                .recv()
                .map_err(|_| io::Error::other("the thread that hears the system ended"))?
                .map(Self)
        }

        pub fn close(&self) {
            // It fails when the window is gone.
            // SAFETY: Windows checks the address, and nothing is passed along.
            let _ = unsafe { PostMessageW(Some(HWND(self.0 as _)), ENDS, WPARAM(0), LPARAM(0)) };
        }
    }

    fn make() -> io::Result<isize> {
        let class = WNDCLASSW {
            lpfnWndProc: Some(answer),
            lpszClassName: CLASS,
            ..WNDCLASSW::default()
        };
        // SAFETY: the class and its name live until the call returns, and `answer` as long as the program.
        let is_new = unsafe { RegisterClassW(&raw const class) } != 0;
        // SAFETY: it reads a number of this thread.
        if !is_new && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the class is there, and every other argument is a plain value. It is never shown.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                PCWSTR::null(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        };
        window
            .map(|window| window.0 as isize)
            .map_err(io::Error::other)
    }

    /// Windows tells of the end to every window, and of these two to one that asks. A computer that only rests with its screen
    /// off says so to nobody else.
    fn ask_for_the_rest(window: isize) -> Asked {
        let window = HWND(window as _);
        // SAFETY: the window is there, and belongs to this thread.
        let unlocks = unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) };
        if let Err(error) = &unlocks {
            tracing::warn!("[power] nobody says that the screen is unlocked: {error}");
        }
        // SAFETY: as above, and the flag says that it is a window.
        let sleep = unsafe {
            RegisterSuspendResumeNotification(HANDLE(window.0), DEVICE_NOTIFY_WINDOW_HANDLE)
        };
        if let Err(error) = &sleep {
            tracing::warn!("[power] nobody says that the computer sleeps: {error}");
        }
        Asked {
            unlocks: unlocks.is_ok(),
            sleep: sleep.ok(),
        }
    }

    fn ask_no_longer(window: HWND, asked: Asked) {
        if asked.unlocks {
            // SAFETY: the window is still there and asked for it. A failure changes nothing, because it goes now.
            let _ = unsafe { WTSUnRegisterSessionNotification(window) };
        }
        if let Some(sleep) = asked.sleep {
            // SAFETY: Windows gave it, and it is given back once.
            let _ = unsafe { UnregisterSuspendResumeNotification(sleep) };
        }
    }

    fn run() {
        let mut message = MSG::default();
        // SAFETY: `message` is a local, and the window belongs to this thread. 0 is the end, and -1 a failure.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
            // SAFETY: it is the message that came just now.
            unsafe { DispatchMessageW(&raw const message) };
        }
    }

    fn tell(event: SystemEvent) {
        TOLD.with_borrow(|told| {
            if let Some(told) = told {
                told(event);
            }
        });
    }

    /// The question before the end, `WM_QUERYENDSESSION`, gets the usual yes. The end can still be called off after that.
    extern "system" fn answer(window: HWND, message: u32, given: WPARAM, more: LPARAM) -> LRESULT {
        match message {
            WM_ENDSESSION => {
                if given.0 != 0 {
                    tell(SystemEvent::SessionEnds);
                }
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                // One that a person woke gets another message after this one.
                match given.0 as u32 {
                    PBT_APMSUSPEND if !SLEEPS.replace(true) => tell(SystemEvent::Sleeps),
                    PBT_APMRESUMEAUTOMATIC if SLEEPS.replace(false) => tell(SystemEvent::Wakes),
                    _ => {}
                }
                LRESULT(1)
            }
            WM_WTSSESSION_CHANGE => {
                if given.0 as u32 == WTS_SESSION_UNLOCK {
                    tell(SystemEvent::Unlocked);
                }
                LRESULT(0)
            }
            WM_CLOSE => LRESULT(0),
            ENDS => {
                // SAFETY: the window is there, and belongs to this thread. A failure leaves it until the program ends.
                let _ = unsafe { DestroyWindow(window) };
                LRESULT(0)
            }
            WM_DESTROY => {
                ask_no_longer(window, ASKED.take());
                // SAFETY: it only ends the loop of this thread.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: these are the arguments that Windows gave.
            _ => unsafe { DefWindowProcW(window, message, given, more) },
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::{Duration, Instant};

        use windows::Win32::UI::WindowsAndMessaging::{
            IsWindow, PBT_APMRESUMESUSPEND, SendMessageW, WM_QUERYENDSESSION, WTS_SESSION_LOCK,
        };

        use super::*;

        fn send(to: &Listening, message: u32, given: usize) -> isize {
            // SAFETY: it goes to the window of this test alone.
            unsafe {
                SendMessageW(
                    HWND(to.0 as _),
                    message,
                    Some(WPARAM(given)),
                    Some(LPARAM(0)),
                )
            }
            .0
        }

        // runs-here: the messages go to a window of this test, and nothing ends or sleeps.
        #[test]
        fn hears_what_windows_tells_before_windows_goes_on() {
            let (say, said) = mpsc::channel();
            let window = Listening::start(Box::new(move |event| say.send(event).unwrap())).unwrap();
            assert_eq!(
                send(&window, WM_QUERYENDSESSION, 0),
                1,
                "nothing holds Windows up"
            );
            send(&window, WM_ENDSESSION, 0);
            assert!(said.try_recv().is_err(), "another program called it off");
            send(&window, WM_ENDSESSION, 1);
            assert_eq!(said.try_recv(), Ok(SystemEvent::SessionEnds));

            send(&window, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize);
            assert!(said.try_recv().is_err(), "no wake without a sleep");
            send(&window, WM_POWERBROADCAST, PBT_APMSUSPEND as usize);
            send(&window, WM_POWERBROADCAST, PBT_APMSUSPEND as usize);
            assert_eq!(said.try_recv(), Ok(SystemEvent::Sleeps));
            assert!(said.try_recv().is_err(), "one sleep is told once");
            send(&window, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize);
            send(&window, WM_POWERBROADCAST, PBT_APMRESUMESUSPEND as usize);
            assert_eq!(said.try_recv(), Ok(SystemEvent::Wakes));
            assert!(said.try_recv().is_err(), "one wake is told once");

            send(&window, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize);
            assert!(said.try_recv().is_err());
            send(&window, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize);
            assert_eq!(said.try_recv(), Ok(SystemEvent::Unlocked));
        }

        // runs-here: the window is of this test, and nothing is locked or put to sleep.
        #[test]
        fn windows_takes_both_requests() {
            let window = make().unwrap();
            let asked = ask_for_the_rest(window);
            assert!(asked.unlocks);
            assert!(asked.sleep.is_some());
            ask_no_longer(HWND(window as _), asked);
            // SAFETY: the window belongs to this thread.
            unsafe { DestroyWindow(HWND(window as _)) }.unwrap();
        }

        // runs-here: only windows of this test close.
        #[test]
        fn its_window_goes_with_it_and_another_can_be_made() {
            let first = Listening::start(Box::new(|_| {})).unwrap();
            let second = Listening::start(Box::new(|_| {})).unwrap();
            send(&second, WM_CLOSE, 0);
            first.close();
            // SAFETY: Windows checks the address.
            let is_there =
                |window: &Listening| unsafe { IsWindow(Some(HWND(window.0 as _))) }.as_bool();
            let began = Instant::now();
            while is_there(&first) && began.elapsed() < Duration::from_secs(5) {
                thread::sleep(Duration::from_millis(5));
            }
            assert!(!is_there(&first));
            assert!(is_there(&second), "a program that closes the app leaves it");
            second.close();
        }
    }
}
