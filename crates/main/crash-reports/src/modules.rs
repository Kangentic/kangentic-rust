//! The stack of this thread, as addresses in the programs and libraries that are loaded. The names are put to them on the
//! server, which has the files for it.

use std::fs::File;
use std::path::{Path, PathBuf};

use object::read::ReadCache;
use object::{Object as _, ObjectSegment as _};
use uuid::Uuid;

use crate::record::{Frame, Module};

const MOST_FRAMES: usize = 100;

/// A file that is loaded into this process, and where it starts.
struct Loaded {
    path: PathBuf,
    base: u64,
}

/// The stack of the caller and what its addresses are in. It reads a few kilobytes of each file, for its number.
pub fn stack_here() -> (Vec<Frame>, Vec<Module>) {
    let mut addresses = Vec::new();
    backtrace::trace(|frame| {
        addresses.push(frame.ip() as u64);
        addresses.len() < MOST_FRAMES
    });
    let mut modules: Vec<Module> = Vec::new();
    let frames = addresses.into_iter().filter(|address| *address != 0);
    let frames = frames.map(|address| {
        let known = modules
            .iter()
            .position(|module| (module.base..module.base + module.size.max(1)).contains(&address));
        let module = known.or_else(|| {
            let loaded = system::module_at(address)?;
            if let Some(same) = modules.iter().position(|module| module.base == loaded.base) {
                return Some(same);
            }
            modules.push(describe(&loaded));
            Some(modules.len() - 1)
        });
        Frame { address, module }
    });
    let frames = frames.collect();
    (frames, modules)
}

fn describe(loaded: &Loaded) -> Module {
    let name = loaded
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let numbers = numbers_of(&loaded.path).unwrap_or_default();
    Module {
        name,
        base: loaded.base,
        size: numbers.size,
        debug_id: numbers.debug_id,
        code_id: numbers.code_id,
    }
}

#[derive(Debug, Default)]
struct Numbers {
    size: u64,
    debug_id: Option<String>,
    code_id: Option<String>,
}

/// The size and the numbers of a program, as the server spells them.
fn numbers_of(path: &Path) -> Option<Numbers> {
    let cache = ReadCache::new(File::open(path).ok()?);
    let file = object::File::parse(&cache).ok()?;
    let start = file.relative_address_base();
    let end = file
        .segments()
        .map(|part| part.address() + part.size())
        .max();
    let mut numbers = Numbers {
        size: end.unwrap_or(start).saturating_sub(start),
        ..Numbers::default()
    };
    if let Ok(Some(debug)) = file.pdb_info() {
        let id = Uuid::from_bytes_le(debug.guid());
        numbers.debug_id = Some(format!("{id}-{:x}", debug.age()));
    } else if let Ok(Some(id)) = file.mach_uuid() {
        numbers.debug_id = Some(Uuid::from_bytes(id).to_string());
    } else if let Ok(Some(id)) = file.build_id() {
        let mut first = [0; 16];
        for (to, from) in first.iter_mut().zip(id) {
            *to = *from;
        }
        numbers.debug_id = Some(Uuid::from_bytes_le(first).to_string());
        numbers.code_id = Some(id.iter().map(|byte| format!("{byte:02x}")).collect());
    }
    Some(numbers)
}

#[cfg(windows)]
mod system {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt as _;
    use std::path::PathBuf;

    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows::core::PCWSTR;

    use super::Loaded;

    /// Longer than a path mostly is. A longer one is cut, and its name is then wrong and does no harm.
    const LONGEST_PATH: usize = 1024;

    pub fn module_at(address: u64) -> Option<Loaded> {
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        let mut module = HMODULE::default();
        let mut path = [0; LONGEST_PATH];
        // SAFETY: with this flag the text is an address, and Windows only looks which module it is in. Both calls write into
        // what is lent to them, no more than its length.
        let length = unsafe {
            GetModuleHandleExW(flags, PCWSTR(address as *const u16), &raw mut module).ok()?;
            GetModuleFileNameW(Some(module), &mut path)
        };
        let path = path.get(..usize::try_from(length).ok()?)?;
        Some(Loaded {
            path: PathBuf::from(OsString::from_wide(path)),
            base: module.0 as u64,
        })
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::fs;
    use std::path::PathBuf;

    use super::Loaded;

    pub fn module_at(address: u64) -> Option<Loaded> {
        find(&fs::read_to_string("/proc/self/maps").ok()?, address)
    }

    /// A file is there in several parts. The lowest one is where it starts.
    fn find(maps: &str, address: u64) -> Option<Loaded> {
        let parts = || maps.lines().filter_map(part);
        let (_, _, path) = parts().find(|(start, end, _)| (*start..*end).contains(&address))?;
        let (base, _, _) = parts().find(|(_, _, other)| *other == path)?;
        Some(Loaded {
            path: PathBuf::from(path),
            base,
        })
    }

    /// `55d0-55d8 r-xp 00001000 08:01 1234   /usr/bin/program`
    fn part(line: &str) -> Option<(u64, u64, &str)> {
        let (range, rest) = line.split_once(' ')?;
        let (start, end) = range.split_once('-')?;
        let path = &rest[rest.find('/')?..];
        let number = |text| u64::from_str_radix(text, 16).ok();
        Some((number(start)?, number(end)?, path))
    }

    #[test]
    fn a_library_starts_where_its_first_part_does() {
        let maps = "1000-2000 r--p 00000000 08:01 1    /opt/a b/app\n\
                    2000-3000 r-xp 00001000 08:01 1    /opt/a b/app\n\
                    5000-6000 rw-p 00000000 00:00 0    [heap]\n";
        let found = find(maps, 0x2fff).unwrap();
        assert_eq!(
            (found.base, found.path),
            (0x1000, PathBuf::from("/opt/a b/app"))
        );
        assert!(find(maps, 0x3000).is_none() && find(maps, 0x5000).is_none());
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::PathBuf;

    use super::Loaded;

    pub fn module_at(address: u64) -> Option<Loaded> {
        let mut found = std::mem::MaybeUninit::<libc::Dl_info>::zeroed();
        // SAFETY: the system fills the structure for an address that is in a file, and says so. The name lives as long as the
        // file is loaded, and it is copied here.
        unsafe {
            if libc::dladdr(address as *const libc::c_void, found.as_mut_ptr()) == 0 {
                return None;
            }
            let found = found.assume_init();
            if found.dli_fname.is_null() {
                return None;
            }
            let path = OsStr::from_bytes(CStr::from_ptr(found.dli_fname).to_bytes());
            Some(Loaded {
                path: PathBuf::from(path),
                base: found.dli_fbase as u64,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_program_is_in_its_own_stack_with_its_number() {
        let (frames, modules) = stack_here();
        let own = std::env::current_exe().unwrap();
        let name = own.file_name().unwrap().to_string_lossy();
        let at = modules
            .iter()
            .position(|module| module.name == name)
            .unwrap();
        assert!(
            frames
                .iter()
                .filter(|frame| frame.module == Some(at))
                .count()
                > 2
        );
        let module = &modules[at];
        assert!(module.debug_id.is_some(), "{module:?}");
        for frame in frames.iter().filter(|frame| frame.module == Some(at)) {
            assert!((module.base..module.base + module.size).contains(&frame.address));
        }
        assert!(
            modules
                .iter()
                .all(|module| !module.name.contains(['/', '\\']))
        );
    }
}
