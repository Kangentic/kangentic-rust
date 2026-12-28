//! What the checks read from Windows itself, and all of the example's `unsafe`.

use std::sync::mpsc::channel;
use std::time::Duration;

use kangentic_browser_pane::{Rect, WindowHandle};
use serde_json::Value;
use tauri::WebviewWindow;
use webview2_com::ExecuteScriptCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GUITHREADINFO, GetClientRect, GetForegroundWindow,
    GetGUIThreadInfo, GetWindowThreadProcessId, IsChild, PostMessageW, SW_SHOWNOACTIVATE,
    ShowWindow, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WS_CLIPCHILDREN, WS_EX_NOACTIVATE,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, w};

use crate::rig::{LIMIT, Outcome};

/// Run something on the window's thread and wait for it. Only for the worker thread.
pub fn on_window_thread<T: Send + 'static>(
    window: &WebviewWindow,
    work: impl FnOnce() -> T + Send + 'static,
) -> Outcome<T> {
    let (sender, receiver) = channel();
    window.run_on_main_thread(move || drop(sender.send(work())))?;
    Ok(receiver.recv_timeout(LIMIT)?)
}

fn handle(window: isize) -> HWND {
    HWND(window as *mut _)
}

/// Whether a window of this process has the user's keyboard.
pub fn is_in_front() -> bool {
    let mut process = 0;
    // SAFETY: the calls only read, and `process` outlives them.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
        process == GetCurrentProcessId()
    }
}

/// The window that gets the keys once the app is in front.
pub fn keyboard_holder(top: WindowHandle) -> isize {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the calls only read, and `info` says its own size.
    let read =
        unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(handle(top.0), None), &mut info) };
    read.map_or(0, |()| info.hwndFocus.0 as isize)
}

/// Send a character to one window, as typing does.
pub fn type_into(window: isize, letter: char) {
    // SAFETY: the message carries no pointer. It goes to a window of this app's own tree.
    let _ = unsafe {
        PostMessageW(
            Some(handle(window)),
            WM_CHAR,
            WPARAM(letter as usize),
            LPARAM(1),
        )
    };
}

/// Press and release a key in one window.
pub fn press_in(window: isize, virtual_key: usize, scan_code: isize) {
    let (down, up) = (1 | scan_code << 16, 1 | scan_code << 16 | 0b11 << 30);
    // SAFETY: as in `type_into`.
    unsafe {
        let _ = PostMessageW(
            Some(handle(window)),
            WM_KEYDOWN,
            WPARAM(virtual_key),
            LPARAM(down),
        );
        let _ = PostMessageW(
            Some(handle(window)),
            WM_KEYUP,
            WPARAM(virtual_key),
            LPARAM(up),
        );
    }
}

/// Run a script in the app's own page.
pub fn app_eval(window: &WebviewWindow, code: &str) -> Outcome<Value> {
    let (sender, receiver) = channel();
    let code = HSTRING::from(code);
    window.with_webview(move |webview| {
        let done = ExecuteScriptCompletedHandler::create(Box::new(move |_, answer| {
            let _ = sender.send(answer);
            Ok(())
        }));
        // SAFETY: Tauri runs this on the window's thread, and the text outlives the call.
        let _ = unsafe {
            webview
                .controller()
                .CoreWebView2()
                .and_then(|view| view.ExecuteScript(&code, &done))
        };
    })?;
    Ok(serde_json::from_str(&receiver.recv_timeout(LIMIT)?)?)
}

/// Point the app's keys at its own page. This does not bring the app to the front.
pub fn focus_app(window: &WebviewWindow) -> Outcome {
    window.with_webview(|webview| {
        // SAFETY: Tauri runs this on the window's thread.
        let _ = unsafe {
            webview
                .controller()
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        };
    })?;
    Ok(())
}

/// A second window for a popped out pane, shown without the keyboard.
pub fn open_second_window(window: &WebviewWindow, at: Rect) -> Outcome<WindowHandle> {
    let made = on_window_thread(window, move || {
        // SAFETY: `STATIC` is one of Windows' own classes, and the texts are constants.
        unsafe {
            let made = CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Browser pane check, popped out"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                at.x,
                at.y,
                at.width,
                at.height,
                None,
                None,
                None,
                None,
            )?;
            let _ = ShowWindow(made, SW_SHOWNOACTIVATE);
            windows::core::Result::Ok(WindowHandle(made.0 as isize))
        }
    })??;
    Ok(made)
}

pub fn close_second_window(window: &WebviewWindow, second: WindowHandle) -> Outcome {
    // SAFETY: the window was made by `open_second_window` on this same thread.
    Ok(on_window_thread(window, move || unsafe {
        DestroyWindow(handle(second.0))
    })??)
}

pub struct Picture {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}

impl Picture {
    /// Red, green and blue.
    pub fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let start = usize::try_from((y * self.width + x) * 4).unwrap_or_default();
        match self.pixels.get(start..start + 4) {
            Some([blue, green, red, _])
                if (0..self.width).contains(&x) && (0..self.height).contains(&y) =>
            {
                [*red, *green, *blue]
            }
            _ => [0; 3],
        }
    }
}

/// What a window looks like to the user, its child windows included, wherever it is on the screen.
pub fn picture(window: &WebviewWindow, of: WindowHandle) -> Outcome<Picture> {
    on_window_thread(window, move || {
        let window = handle(of.0);
        let mut area = RECT::default();
        // SAFETY: every handle is made here and freed at the end, and the buffer has the size the header
        // gives. The flags ask for the inside of the window, with what its pages drew.
        unsafe {
            let _ = GetClientRect(window, &mut area);
            let (width, height) = (area.right, area.bottom);
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let before = SelectObject(memory, bitmap.into());
            let _ = PrintWindow(window, memory, PRINT_WINDOW_FLAGS(3));
            SelectObject(memory, before);
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0; usize::try_from(width * height * 4).unwrap_or_default()];
            let start = Some(pixels.as_mut_ptr().cast());
            GetDIBits(
                memory,
                bitmap,
                0,
                height.cast_unsigned(),
                start,
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            Picture {
                width,
                height,
                pixels,
            }
        }
    })
}

/// Whether one window is inside another.
pub fn is_inside(outer: WindowHandle, window: isize) -> bool {
    // SAFETY: the call only reads.
    unsafe { IsChild(handle(outer.0), handle(window)) }.as_bool()
}

#[derive(Default, Clone, Copy)]
pub struct Usage {
    /// Memory only this process has, in bytes. Shared pages are left out, so processes add up.
    pub private: usize,
    pub working_set: usize,
    /// Processor time since the process started.
    pub processor: Duration,
}

/// Read what one process uses. It only looks.
pub fn usage(process: u32) -> Option<Usage> {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let (mut created, mut ended) = (FILETIME::default(), FILETIME::default());
    let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
    // SAFETY: the handle can only read, and is closed here. `memory` gives its own size, and Windows fills
    // the longer form of the structure when the size says so.
    unsafe {
        let opened = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let counters: *mut PROCESS_MEMORY_COUNTERS = (&raw mut memory).cast();
        let read = GetProcessMemoryInfo(opened, counters, memory.cb).and_then(|()| {
            GetProcessTimes(opened, &mut created, &mut ended, &mut kernel, &mut user)
        });
        let _ = CloseHandle(opened);
        read.ok()?;
    }
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Some(Usage {
        private: memory.PrivateUsage,
        working_set: memory.WorkingSetSize,
        processor: Duration::from_nanos((ticks(kernel) + ticks(user)) * 100),
    })
}
