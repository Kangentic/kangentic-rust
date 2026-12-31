//! Passes a close message of Windows on to the window of the app.
//!
//! The window library has one more window, which nobody sees and through which it gets its own messages. Windows counts it as
//! shown, so a program that closes the app by its first window, or by all of them as `taskkill` does, sends `WM_CLOSE` there
//! too. The library lets that window go then. After that it hears nothing any more, not even that the app wants to close.

use std::io;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, WM_CLOSE};
use windows::core::{PCWSTR, w};

/// The name that `tao` gives its window. `crates/app/drive/drive-starts.mjs` shows that it is still this one.
const OF_THE_LIBRARY: PCWSTR = w!("Tao Thread Event Target");

/// Any number, since nobody else listens in this way there.
const LISTENER: usize = 1;

type Close = Box<dyn Fn()>;

/// From now on `close` runs in place of what the window did. Call it on the thread of the windows.
///
/// # Errors
/// When the library has no such window, or Windows refuses.
pub fn pass_on(close: impl Fn() + 'static) -> io::Result<()> {
    listen(OF_THE_LIBRARY, Box::new(close))
}

fn listen(class: PCWSTR, close: Close) -> io::Result<()> {
    let window = own_window(class).ok_or(io::ErrorKind::NotFound)?;
    // The window stays as long as the thread, so this is never given back.
    let close = Box::into_raw(Box::new(close));
    // SAFETY: the window belongs to this thread, and `close` stays for good.
    if unsafe { SetWindowSubclass(window, Some(answer), LISTENER, close as usize) }.as_bool() {
        Ok(())
    } else {
        Err(io::Error::other("Windows lets nobody listen there"))
    }
}

/// The window of this class that this thread made.
fn own_window(class: PCWSTR) -> Option<HWND> {
    // SAFETY: it reads a number of this thread.
    let own_thread = unsafe { GetCurrentThreadId() };
    let mut last = None;
    loop {
        // SAFETY: `class` is a text of the program, and Windows checks the window. It fails after the last one.
        let window = unsafe { FindWindowExW(None, last, class, None) }.ok()?;
        // SAFETY: Windows checks the window, and no number of a process is asked for.
        if unsafe { GetWindowThreadProcessId(window, None) } == own_thread {
            return Some(window);
        }
        last = Some(window);
    }
}

extern "system" fn answer(
    window: HWND,
    message: u32,
    given: WPARAM,
    more: LPARAM,
    _listener: usize,
    close: usize,
) -> LRESULT {
    if message == WM_CLOSE {
        // SAFETY: `listen` gave this address, and what is there stays for good.
        let close = unsafe { &*(close as *const Close) };
        close();
        return LRESULT(0);
    }
    // SAFETY: these are the arguments that Windows gave.
    unsafe { DefSubclassProc(window, message, given, more) }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, IsWindow, RegisterClassW, SendMessageW,
        WINDOW_EX_STYLE, WM_GETTEXTLENGTH, WNDCLASSW, WS_OVERLAPPED,
    };

    use super::*;

    const CLASS: PCWSTR = w!("KangenticPortTestOfCloses");

    extern "system" fn usual(window: HWND, message: u32, given: WPARAM, more: LPARAM) -> LRESULT {
        // SAFETY: these are the arguments that Windows gave.
        unsafe { DefWindowProcW(window, message, given, more) }
    }

    fn make() -> HWND {
        let class = WNDCLASSW {
            lpfnWndProc: Some(usual),
            lpszClassName: CLASS,
            ..WNDCLASSW::default()
        };
        // SAFETY: the class lives until the call returns. The second time it is there already.
        unsafe { RegisterClassW(&raw const class) };
        // SAFETY: the class is there, and every other argument is a plain value. It is never shown.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                w!("four"),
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
        }
        .unwrap()
    }

    fn send(window: HWND, message: u32) -> isize {
        // SAFETY: it goes to a window of this test.
        unsafe { SendMessageW(window, message, None, None) }.0
    }

    fn is_there(window: HWND) -> bool {
        // SAFETY: Windows checks the window.
        unsafe { IsWindow(Some(window)) }.as_bool()
    }

    // runs-here: only windows of this test close
    #[test]
    fn a_close_message_is_passed_on_and_the_hidden_window_stays() {
        // One of another thread has the same class, and is left alone.
        let (made, is_made) = std::sync::mpsc::channel();
        let (ends, is_over) = std::sync::mpsc::channel::<()>();
        let other = std::thread::spawn(move || {
            let window = make();
            made.send(()).unwrap();
            let _ = is_over.recv();
            assert!(is_there(window));
        });
        is_made.recv().unwrap();

        assert_eq!(
            listen(CLASS, Box::new(|| {})).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let window = make();
        let closes = Rc::new(Cell::new(0));
        let counted = Rc::clone(&closes);
        listen(CLASS, Box::new(move || counted.set(counted.get() + 1))).unwrap();
        send(window, WM_CLOSE);
        send(window, WM_CLOSE);
        assert_eq!(closes.get(), 2);
        assert!(is_there(window), "it goes on hearing the library");
        assert_eq!(send(window, WM_GETTEXTLENGTH), 4, "all else is as before");
        // SAFETY: the window belongs to this thread.
        unsafe { DestroyWindow(window) }.unwrap();
        ends.send(()).unwrap();
        other.join().unwrap();
    }
}
