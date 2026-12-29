//! Opening a library that has the files it needs beside it.

use std::path::Path;

use libloading::{Error, Library};

/// Opens the library at `file`, an absolute path. What it needs is looked for beside it first.
///
/// Without that, Windows looks in the folder of the program and in System32. The second has an older
/// onnxruntime of its own, and Microsoft's C++ runtime only on a computer where somebody installed it.
#[cfg(windows)]
pub fn open_with_neighbors(file: &Path) -> Result<Library, Error> {
    use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WindowsLibrary};
    // SAFETY: sherpa-onnx and onnxruntime only set up their own state when they are loaded.
    unsafe { WindowsLibrary::load_with_flags(file, LOAD_WITH_ALTERED_SEARCH_PATH) }
        .map(Library::from)
}

/// Opens the library at `file`. It names the folder of its neighbors itself.
#[cfg(not(windows))]
pub fn open_with_neighbors(file: &Path) -> Result<Library, Error> {
    // SAFETY: sherpa-onnx and onnxruntime only set up their own state when they are loaded.
    unsafe { Library::new(file) }
}
