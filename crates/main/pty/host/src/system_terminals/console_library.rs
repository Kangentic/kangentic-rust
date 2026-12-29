//! Whose pseudo console a terminal gets: the one built into Windows, or Microsoft's newer one that ships with the app.
//!
//! The newer one is `conpty.dll` with `OpenConsole.exe` beside it. The two are a pair of one version.

use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::{FreeLibrary, HANDLE, HMODULE};
use windows::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows::core::{Error, HRESULT, HSTRING, PCSTR, s};

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type LetGo = unsafe extern "system" fn(HPCON);

/// The newer console's functions. They have the types of the built-in ones.
struct Newer {
    create: Create,
    resize: Resize,
    close: LetGo,
    release: LetGo,
}

static NEWER: OnceLock<Newer> = OnceLock::new();

/// Gives every terminal from now on the console in this folder, an absolute path.
///
/// # Errors
/// When it is not there, or is not one. Then the terminals keep the one built into Windows.
pub fn use_newer_console(folder: &Path) -> windows::core::Result<()> {
    keep_newer(&NEWER, folder)
}

fn keep_newer(place: &OnceLock<Newer>, folder: &Path) -> windows::core::Result<()> {
    if place.get().is_none() {
        // When it is set by now, another thread was first with the same one.
        let _ = place.set(open(folder)?);
    }
    Ok(())
}

/// It is never closed again, because a console uses its code until the program ends.
fn open(folder: &Path) -> windows::core::Result<Newer> {
    // Without its other half it would fail at each start.
    for file in ["conpty.dll", "OpenConsole.exe"] {
        std::fs::metadata(folder.join(file))?;
    }
    let file = HSTRING::from(folder.join("conpty.dll").as_path());
    // SAFETY: the path ends with a zero and lives through the call. The library only sets up its own state.
    let library = unsafe { LoadLibraryExW(&file, None, LOAD_WITH_ALTERED_SEARCH_PATH) }?;
    functions(library).inspect_err(|_| {
        // SAFETY: nothing was taken out of it.
        unsafe { FreeLibrary(library) }.ok();
    })
}

fn functions(library: HMODULE) -> windows::core::Result<Newer> {
    type Any = unsafe extern "system" fn() -> isize;
    let find = |name: PCSTR| -> windows::core::Result<Any> {
        // SAFETY: the library is open, and the name ends with a zero.
        unsafe { GetProcAddress(library, name) }.ok_or_else(Error::from_thread)
    };
    let create = find(s!("ConptyCreatePseudoConsole"))?;
    let resize = find(s!("ConptyResizePseudoConsole"))?;
    let close = find(s!("ConptyClosePseudoConsole"))?;
    let release = find(s!("ConptyReleasePseudoConsole"))?;
    // SAFETY: these are the types that `conpty-static.h` of microsoft/terminal gives the four, and node-pty uses.
    // What the last one says of its work is left out, as there.
    unsafe {
        Ok(Newer {
            create: std::mem::transmute::<Any, Create>(create),
            resize: std::mem::transmute::<Any, Resize>(resize),
            close: std::mem::transmute::<Any, LetGo>(close),
            release: std::mem::transmute::<Any, LetGo>(release),
        })
    }
}

/// A pseudo console. Closing it tells every program in it, and the ones that do not listen are ended.
pub struct Console {
    pub handle: HPCON,
    newer: Option<&'static Newer>,
}

impl Console {
    /// Of the newer kind where there is one that works.
    pub fn new(size: COORD, input: HANDLE, output: HANDLE) -> windows::core::Result<Self> {
        if let Some(newer) = NEWER.get() {
            let mut handle = HPCON::default();
            // SAFETY: the caller's pipe ends are open through the call, which makes copies of its own, and `handle`
            // lives through it.
            let made = unsafe { (newer.create)(size, input, output, 0, &raw mut handle) };
            match made.ok() {
                Ok(()) => {
                    let newer = Some(newer);
                    return Ok(Self { handle, newer });
                }
                Err(error) => tracing::warn!("[pty-host] the newer console did not start: {error}"),
            }
        }
        // SAFETY: as above.
        let handle = unsafe { CreatePseudoConsole(size, input, output, 0) }?;
        Ok(Self {
            handle,
            newer: None,
        })
    }

    /// Whether it waits for an answer before it lets its program run.
    pub const fn asks_first(&self) -> bool {
        self.newer.is_some()
    }

    /// Once its program runs. The newer one then ends by itself when the last program in it has gone, as node-pty
    /// has it do.
    pub fn let_end_with_its_programs(&self) {
        if let Some(newer) = self.newer {
            // SAFETY: the console is open for as long as this value lives.
            unsafe { (newer.release)(self.handle) };
        }
    }

    pub fn resize(&self, size: COORD) {
        // node-pty does not look at the answer either.
        // SAFETY: the console is open for as long as this value lives.
        unsafe {
            match self.newer {
                // The console keeps its size then.
                Some(newer) => (newer.resize)(self.handle, size).ok(),
                None => ResizePseudoConsole(self.handle, size),
            }
        }
        .ok();
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: this value alone has the console, and is gone after this.
        unsafe {
            match self.newer {
                Some(newer) => (newer.close)(self.handle),
                None => ClosePseudoConsole(self.handle),
            }
        }
    }
}

/// None of these makes a real console, because Windows starts a program for each.
#[cfg(test)]
pub(super) mod tests {
    use std::collections::HashSet;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use windows::Win32::Foundation::E_FAIL;

    use super::*;

    /// What the made-up console was asked: `create 80x24`, `release`, `close`.
    static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    /// Runs when one is closed.
    type OnClose = Box<dyn FnOnce() + Send>;
    static ON_CLOSE: Mutex<Option<OnClose>> = Mutex::new(None);
    /// What the handle of a made-up console points to. Windows looks there for the handles of a real one.
    static NO_HANDLES: [usize; 16] = [0; 16];

    fn made_up() -> HPCON {
        HPCON(NO_HANDLES.as_ptr().expose_provenance().cast_signed())
    }

    fn note(what: String) {
        ASKED.lock().unwrap().push(what);
    }

    fn note_for(console: HPCON, what: &str) {
        assert_eq!(console, made_up());
        note(what.to_owned());
    }

    unsafe extern "system" fn create(
        size: COORD,
        _: HANDLE,
        _: HANDLE,
        _: u32,
        handle: *mut HPCON,
    ) -> HRESULT {
        note(format!("create {}x{}", size.X, size.Y));
        if size.X == 0 {
            return E_FAIL;
        }
        // SAFETY: `Console::new` hands in a value that lives through this call.
        unsafe { *handle = made_up() };
        HRESULT(0)
    }

    unsafe extern "system" fn resize(console: HPCON, size: COORD) -> HRESULT {
        note_for(console, &format!("resize to {}x{}", size.X, size.Y));
        E_FAIL
    }

    unsafe extern "system" fn close(console: HPCON) {
        note_for(console, "close");
        if let Some(then) = ON_CLOSE.lock().unwrap().take() {
            then();
        }
    }

    unsafe extern "system" fn release(console: HPCON) {
        note_for(console, "release");
    }

    /// Consoles that start nothing, for one test at a time.
    pub struct MadeUp(MutexGuard<'static, ()>);

    impl MadeUp {
        pub fn consoles() -> Self {
            static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
            let turn = ONE_AT_A_TIME.lock();
            let turn = turn.unwrap_or_else(PoisonError::into_inner);
            NEWER.get_or_init(|| Newer {
                create,
                resize,
                close,
                release,
            });
            ASKED.lock().unwrap().clear();
            Self(turn)
        }

        pub fn console(&self) -> Console {
            let _turn = &self.0;
            let size = COORD { X: 80, Y: 24 };
            Console::new(size, HANDLE::default(), HANDLE::default()).unwrap()
        }

        pub fn when_closed(&self, then: impl FnOnce() + Send + 'static) {
            *ON_CLOSE.lock().unwrap() = Some(Box::new(then));
        }

        pub fn asked(&self) -> Vec<String> {
            std::mem::take(&mut *ASKED.lock().unwrap())
        }
    }

    #[test]
    fn a_newer_console_is_asked_for_everything_and_closed_once() {
        let made_up = MadeUp::consoles();
        // There is one already, so no other is looked for.
        assert!(use_newer_console(Path::new("no such folder")).is_ok());
        let console = made_up.console();
        assert!(console.asks_first());
        console.let_end_with_its_programs();
        // Nobody hears that it did not take the size.
        console.resize(COORD { X: 132, Y: 50 });
        drop(console);
        assert_eq!(
            made_up.asked(),
            ["create 80x24", "release", "resize to 132x50", "close"]
        );
    }

    #[test]
    fn the_one_of_windows_is_tried_when_the_newer_one_does_not_start() {
        let made_up = MadeUp::consoles();
        // Windows refuses a size with nothing in it before it starts anything.
        let none = COORD { X: 0, Y: 0 };
        let refusal = Console::new(none, HANDLE::default(), HANDLE::default()).err();
        // The newer one says `E_FAIL`, so this is the word of Windows.
        assert!(refusal.is_some_and(|refusal| refusal.code() != E_FAIL));
        // Windows does nothing with no console.
        let console = Console {
            handle: HPCON::default(),
            newer: None,
        };
        assert!(!console.asks_first());
        console.let_end_with_its_programs();
        console.resize(COORD { X: 80, Y: 24 });
        drop(console);
        assert_eq!(made_up.asked(), ["create 0x0"]);
    }

    #[test]
    fn a_folder_without_the_pair_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        assert!(open(folder.path()).is_err());
        // A file of that name that is no library.
        for file in ["conpty.dll", "OpenConsole.exe"] {
            std::fs::write(folder.path().join(file), "none").unwrap();
        }
        assert!(open(folder.path()).is_err());
        // A library of Windows that has none of the four functions.
        let windows = std::env::var("SystemRoot").unwrap();
        let other = Path::new(&windows).join(r"System32\version.dll");
        std::fs::copy(other, folder.path().join("conpty.dll")).unwrap();
        assert!(open(folder.path()).is_err());
        // It was let go of, or Windows would hold the file.
        std::fs::remove_file(folder.path().join("conpty.dll")).unwrap();
    }

    /// The pair that ships with the app comes from node-pty's package, which not every checkout has.
    #[test]
    fn the_pair_that_ships_has_the_four_functions() {
        let packages = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../node_modules");
        let pair = "node-pty/prebuilds/win32-x64/conpty";
        let folder = Path::new(packages).join(pair).canonicalize();
        let Ok(folder) = folder else {
            return;
        };
        let place = OnceLock::new();
        assert!(keep_newer(&place, Path::new("no such folder")).is_err());
        assert!(place.get().is_none());
        keep_newer(&place, &folder).unwrap();
        let newer = place.get().unwrap();
        let calls = [
            newer.create as usize,
            newer.resize as usize,
            newer.close as usize,
            newer.release as usize,
        ];
        assert_eq!(calls.iter().collect::<HashSet<_>>().len(), 4);
        // The first one stays.
        keep_newer(&place, Path::new("no such folder")).unwrap();
    }
}
