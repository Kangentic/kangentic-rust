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
    if NEWER.get().is_none() {
        let newer = open(folder)?;
        // Another thread was first with the same one.
        let _ = NEWER.set(newer);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_the_pair_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        assert!(open(folder.path()).is_err());
        // A file of that name that is no library.
        for file in ["conpty.dll", "OpenConsole.exe"] {
            std::fs::write(folder.path().join(file), "none").unwrap();
        }
        assert!(open(folder.path()).is_err());
    }
}
