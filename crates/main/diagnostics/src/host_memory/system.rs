//! The memory of this computer, counted the way Chromium does for Electron.

use std::io;

use kangentic_agent_common::Platform;

use super::{HostMemorySource, MemoryCounters};

/// This computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemHostMemory;

impl HostMemorySource for SystemHostMemory {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn counters(&self) -> io::Result<MemoryCounters> {
        counters()
    }

    #[cfg(target_os = "macos")]
    fn pressure_level(&self) -> Option<i32> {
        mac::number(c"kern.memorystatus_vm_pressure_level")
    }

    #[cfg(not(target_os = "macos"))]
    fn pressure_level(&self) -> Option<i32> {
        None
    }

    #[cfg(target_os = "macos")]
    fn free_percent(&self) -> Option<i32> {
        mac::number(c"kern.memorystatus_level")
    }

    #[cfg(not(target_os = "macos"))]
    fn free_percent(&self) -> Option<i32> {
        None
    }
}

/// Windows calls the commit limit the page file, whatever the size of the file.
#[cfg(windows)]
fn counters() -> io::Result<MemoryCounters> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).unwrap_or(u32::MAX),
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: `status` lives through the call, and says its own size.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }?;
    let kilobytes = |bytes: u64| (bytes / 1024).into();
    Ok(MemoryCounters {
        total: kilobytes(status.ullTotalPhys),
        free: kilobytes(status.ullAvailPhys),
        available: None,
        swap_total: Some(kilobytes(status.ullTotalPageFile)),
        swap_free: Some(kilobytes(status.ullAvailPageFile)),
    })
}

#[cfg(target_os = "linux")]
fn counters() -> io::Result<MemoryCounters> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo")?)
        .ok_or_else(|| io::Error::other("/proc/meminfo has no MemTotal or no MemFree"))
}

/// Reads the lines `MemTotal:       16384 kB`.
#[cfg(any(target_os = "linux", test))]
fn parse_meminfo(text: &str) -> Option<MemoryCounters> {
    let kilobytes = |name: &str| {
        let mut lines = text.lines();
        let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
        let value: u64 = value.split_whitespace().next()?.parse().ok()?;
        Some(value.into())
    };
    Some(MemoryCounters {
        total: kilobytes("MemTotal")?,
        free: kilobytes("MemFree")?,
        available: kilobytes("MemAvailable"),
        swap_total: kilobytes("SwapTotal"),
        swap_free: kilobytes("SwapFree"),
    })
}

#[cfg(target_os = "macos")]
fn counters() -> io::Result<MemoryCounters> {
    let total: u64 = mac::number(c"hw.memsize").ok_or_else(io::Error::last_os_error)?;
    let free = mac::free_bytes().ok_or_else(|| io::Error::other("host_statistics64 failed"))?;
    Ok(MemoryCounters {
        total: (total / 1024).into(),
        free: (free / 1024).into(),
        ..MemoryCounters::default()
    })
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::CStr;
    use std::mem::MaybeUninit;

    /// `sysctl -n <name>`, for a name whose value is a number of the type `T`.
    pub(super) fn number<T: Copy + Default>(name: &CStr) -> Option<T> {
        let mut value = T::default();
        let mut size = size_of::<T>();
        // SAFETY: the name ends in a zero, `value` has the size that is passed, and nothing is set.
        let answer = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                (&raw mut value).cast(),
                &raw mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (answer == 0 && size == size_of::<T>()).then_some(value)
    }

    /// The free pages less the ones read ahead, which Chromium leaves out.
    #[expect(
        deprecated,
        reason = "the crate it moved to would be one more library for one call"
    )]
    pub(super) fn free_bytes() -> Option<u64> {
        let mut statistics = MaybeUninit::<libc::vm_statistics64>::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        // SAFETY: `statistics` has the size `count` says, and the call writes no more than that.
        let answer = unsafe {
            libc::host_statistics64(
                libc::mach_host_self(),
                libc::HOST_VM_INFO64,
                statistics.as_mut_ptr().cast(),
                &raw mut count,
            )
        };
        if answer != libc::KERN_SUCCESS {
            return None;
        }
        // SAFETY: the record holds only numbers, so the zeros it started with are a value too.
        let statistics = unsafe { statistics.assume_init() };
        // SAFETY: it takes one number and gives one.
        let page_bytes = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).ok()?;
        let pages = u64::from(
            statistics
                .free_count
                .saturating_sub(statistics.speculative_count),
        );
        Some(pages * page_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_has_memory() {
        let counters = SystemHostMemory.counters().unwrap();
        assert!(counters.free > 0.0 && counters.free < counters.total);
        if cfg!(windows) {
            assert!(counters.swap_free < counters.swap_total);
            assert!(counters.swap_total >= Some(counters.total));
        }
    }

    #[test]
    fn reads_the_kernels_table() {
        let text = "MemTotal:       16384256 kB\nMemFree:          812004 kB\nMemAvailable:    9100000 kB\n\
                    SwapCached:            4 kB\nSwapTotal:       2097148 kB\nSwapFree:        2097000 kB\n";
        let expected = MemoryCounters {
            total: 16_384_256.0.into(),
            free: 812_004.0.into(),
            available: Some(9_100_000.0.into()),
            swap_total: Some(2_097_148.0.into()),
            swap_free: Some(2_097_000.0.into()),
        };
        assert_eq!(parse_meminfo(text), Some(expected));
        assert_eq!(parse_meminfo("MemTotal: 5 kB\n"), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn only_macos_says_how_tight_its_memory_is() {
        assert_eq!(SystemHostMemory.pressure_level(), None);
        assert_eq!(SystemHostMemory.free_percent(), None);
    }
}
