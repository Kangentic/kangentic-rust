//! The stack of this thread, as addresses in the programs and libraries that are loaded. The names are put to them on the
//! server, which has the files for it.

use std::fs::File;
use std::path::{Path, PathBuf};

use object::read::ReadCache;
use object::{Object as _, ObjectSegment as _};
use uuid::Uuid;

use crate::dump::UNNAMED;
use crate::record::{Frame, Module};

const MOST_FRAMES: usize = 100;

/// A file that is loaded into this process, and where it starts.
struct Loaded {
    path: PathBuf,
    base: u64,
    /// What to read its numbers from. Another file can have taken its place on the disk.
    readable: PathBuf,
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

/// A file with no number is named only when it is this program, as in a dump.
fn describe(loaded: &Loaded) -> Module {
    let numbers = numbers_of(&loaded.readable).unwrap_or_default();
    let is_known =
        numbers.debug_id.is_some() || std::env::current_exe().is_ok_and(|own| own == loaded.path);
    let name = loaded.path.file_name().filter(|_| is_known);
    let name = name.map_or(UNNAMED.into(), |name| name.to_string_lossy());
    let name = name.into_owned();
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

/// From where the file starts in memory to its end. A program of macOS begins with 4 GB that hold nothing, and starts after them.
fn size_of(parts: impl Iterator<Item = (Option<String>, u64, u64)>, base: u64) -> u64 {
    let (mut start, mut end) = (base, base);
    for (name, address, size) in parts {
        match name.as_deref() {
            Some("__PAGEZERO") => continue,
            Some("__TEXT") => start = address,
            _ => {}
        }
        end = end.max(address.saturating_add(size));
    }
    end.saturating_sub(start)
}

/// The size and the numbers of a program, as the server spells them.
fn numbers_of(path: &Path) -> Option<Numbers> {
    let cache = ReadCache::new(File::open(path).ok()?);
    let file = object::File::parse(&cache).ok()?;
    let parts = file.segments().map(|part| {
        let name = part.name().ok().flatten().map(str::to_owned);
        (name, part.address(), part.size())
    });
    let mut numbers = Numbers {
        size: size_of(parts, file.relative_address_base()),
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
        let path = PathBuf::from(OsString::from_wide(path));
        Some(Loaded {
            readable: path.clone(),
            path,
            base: module.0 as u64,
        })
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::Loaded;

    /// It leads to this program also after an update has put another one in its place.
    const THIS_PROGRAM: &str = "/proc/self/exe";
    /// What the system writes after the path of such a file.
    const REPLACED: &str = " (deleted)";

    pub fn module_at(address: u64) -> Option<Loaded> {
        let own = fs::read_link(THIS_PROGRAM).ok();
        let maps = fs::read_to_string("/proc/self/maps").ok()?;
        find(&maps, address, own.as_deref().and_then(Path::to_str))
    }

    /// A file is there in several parts. The lowest one is where it starts.
    fn find(maps: &str, address: u64, own: Option<&str>) -> Option<Loaded> {
        let parts = || maps.lines().filter_map(part);
        let (_, _, path) = parts().find(|(start, end, _)| (*start..*end).contains(&address))?;
        let (base, _, _) = parts().find(|(_, _, other)| *other == path)?;
        let still_there = path.strip_suffix(REPLACED);
        Some(Loaded {
            path: PathBuf::from(still_there.unwrap_or(path)),
            base,
            readable: PathBuf::from(if own == Some(path) {
                THIS_PROGRAM
            } else if still_there.is_some() {
                // The file there now is another one.
                ""
            } else {
                path
            }),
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
        let found = find(maps, 0x2fff, None).unwrap();
        assert_eq!(
            (found.base, found.path.clone()),
            (0x1000, PathBuf::from("/opt/a b/app"))
        );
        assert_eq!(found.readable, found.path);
        assert!(find(maps, 0x3000, None).is_none() && find(maps, 0x5000, None).is_none());
    }

    #[test]
    fn a_program_that_was_replaced_is_read_where_it_still_is() {
        let maps = "1000-2000 r-xp 0 08:01 1 /opt/app (deleted)\n\
                    5000-6000 r-xp 0 08:01 1 /opt/lib.so (deleted)\n";
        for (address, path, readable) in [
            (0x1000, "/opt/app", THIS_PROGRAM),
            (0x5000, "/opt/lib.so", ""),
        ] {
            let found = find(maps, address, Some("/opt/app (deleted)")).unwrap();
            assert_eq!(found.path, PathBuf::from(path));
            assert_eq!(found.readable, PathBuf::from(readable));
        }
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
            let path = PathBuf::from(path);
            Some(Loaded {
                readable: path.clone(),
                path,
                base: found.dli_fbase as u64,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_of_macos_is_as_large_as_what_it_holds() {
        const START: u64 = 0x1_0000_0000;
        let part = |name: &str, address, size| (Some(name.to_owned()), address, size);
        let program = [
            part("__PAGEZERO", 0, START),
            part("__TEXT", START, 0x4000),
            part("__LINKEDIT", START + 0x4000, 0x1000),
        ];
        assert_eq!(size_of(program.into_iter(), 0), 0x5000);
        let other = [(None, 0x1000, 0x10), (None, 0x3000, 0x10)];
        assert_eq!(size_of(other.into_iter(), 0x1000), 0x2010);
        assert_eq!(size_of([(None, 1, u64::MAX)].into_iter(), 0), u64::MAX);
    }

    #[test]
    fn a_file_without_a_number_has_no_name() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("title of the user.dll");
        std::fs::write(&path, "no program").unwrap();
        let named = |path: PathBuf| {
            let readable = path.clone();
            let loaded = Loaded {
                path,
                base: 1,
                readable,
            };
            describe(&loaded).name
        };
        assert_eq!(named(path), UNNAMED);
        let own = std::env::current_exe().unwrap();
        let name = own.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(named(own), name);
    }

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
