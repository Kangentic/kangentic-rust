//! The program that holds Chromium on Linux. The app starts it at the first browser pane. On macOS the app holds Chromium
//! itself, and Chromium starts its other processes from this program.

#[cfg(not(windows))]
fn main() {
    #[cfg(target_os = "linux")]
    let arguments = words::given();
    #[cfg(not(target_os = "linux"))]
    let arguments = cef::args::Args::new();
    // SAFETY: null is what a program without Chromium's starter gives.
    let code = unsafe { kangentic_chromium_pane::helper::run(std::ptr::null_mut(), &arguments) };
    std::process::exit(code);
}

/// The words of this program, where the system put them. Chromium makes a page's process out of one that waits, and
/// writes over these words what the new one is. In a copy nobody would see it, and each page would be called a `zygote`.
#[cfg(target_os = "linux")]
mod words {
    use std::ffi::{c_char, c_int};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering};

    use cef::MainArgs;
    use cef::args::Args;

    static COUNT: AtomicI32 = AtomicI32::new(0);
    static WORDS: AtomicPtr<*mut c_char> = AtomicPtr::new(null_mut());

    extern "C" fn keep(count: c_int, words: *mut *mut c_char, _: *mut *mut c_char) {
        COUNT.store(count, Ordering::Relaxed);
        WORDS.store(words, Ordering::Relaxed);
    }

    // SAFETY: glibc calls what this section holds once, before `main`, and with the same three as `main` has in C.
    #[used]
    #[unsafe(link_section = ".init_array")]
    static KEEP: extern "C" fn(c_int, *mut *mut c_char, *mut *mut c_char) = keep;

    pub fn given() -> Args {
        Args::from(MainArgs {
            argc: COUNT.load(Ordering::Relaxed),
            argv: WORDS.load(Ordering::Relaxed),
        })
    }
}

#[cfg(windows)]
fn main() {
    println!("on Windows the helper is a DLL, started by Chromium's bootstrap.exe");
}
