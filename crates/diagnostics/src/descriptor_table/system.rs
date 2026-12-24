//! The table of this process.

use std::time::Instant;

use kangentic_agent_common::Platform;
use kangentic_shared_types::DescriptorKind;

use super::{Descriptors, TableReading};

/// This process. Make it when the app starts, because the time the app runs is counted from there.
pub struct SystemDescriptors {
    started: Instant,
}

impl Default for SystemDescriptors {
    fn default() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

impl Descriptors for SystemDescriptors {
    fn platform(&self) -> Platform {
        Platform::current()
    }

    fn uptime_seconds(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Windows numbers only what was opened through the C library, for Node as well.
    fn lowest_free(&self) -> TableReading {
        #[cfg(windows)]
        let (device, flags) = (c"\\\\.\\nul", libc::O_RDONLY);
        #[cfg(not(windows))]
        let (device, flags) = (c"/dev/null", libc::O_RDONLY | libc::O_CLOEXEC);
        // SAFETY: the path is a C string that lives as long as the program.
        let descriptor = unsafe { libc::open(device.as_ptr(), flags) };
        let Ok(number) = u32::try_from(descriptor) else {
            return match last_error() {
                Some(libc::EMFILE | libc::ENFILE) => TableReading::Full,
                _ => TableReading::Unknown,
            };
        };
        // SAFETY: the descriptor was opened above, and nothing else knows of it.
        unsafe { libc::close(descriptor) };
        TableReading::Free(number)
    }

    fn listed(&self) -> Option<Vec<String>> {
        let directory = if cfg!(target_os = "macos") {
            "/dev/fd"
        } else {
            "/proc/self/fd"
        };
        let entries = std::fs::read_dir(directory).ok()?;
        // A list that breaks off is no list.
        let names = entries.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
        names.collect::<std::io::Result<_>>().ok()
    }

    fn link_target(&self, name: &str) -> Option<String> {
        let target = std::fs::read_link(format!("/proc/self/fd/{name}")).ok()?;
        Some(target.to_string_lossy().into_owned())
    }

    fn stat_kind(&self, name: &str) -> Option<DescriptorKind> {
        stat_kind(name.parse().ok()?)
    }
}

/// The C library's error, which on Windows is not the one of the system.
#[cfg(windows)]
fn last_error() -> Option<i32> {
    unsafe extern "C" {
        fn _get_errno(value: *mut i32) -> i32;
    }
    let mut value = 0;
    // SAFETY: the function writes one number to the place it is given.
    let answer = unsafe { _get_errno(&raw mut value) };
    (answer == 0).then_some(value)
}

#[cfg(not(windows))]
fn last_error() -> Option<i32> {
    std::io::Error::last_os_error().raw_os_error()
}

#[cfg(windows)]
fn stat_kind(_: i32) -> Option<DescriptorKind> {
    None
}

#[cfg(not(windows))]
fn stat_kind(descriptor: i32) -> Option<DescriptorKind> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `fstat` only writes to the place it is given, which has room for the answer. A number that is not
    // open gives an error.
    if unsafe { libc::fstat(descriptor, stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: `fstat` answered 0, so it has filled in the whole answer.
    let stat = unsafe { stat.assume_init() };
    Some(match stat.st_mode & libc::S_IFMT {
        libc::S_IFSOCK => DescriptorKind::Socket,
        libc::S_IFIFO => DescriptorKind::Pipe,
        libc::S_IFCHR => DescriptorKind::CharDevice,
        libc::S_IFREG => DescriptorKind::File,
        _ => DescriptorKind::Other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_has_a_number_free() {
        let descriptors = SystemDescriptors::default();
        assert!(matches!(descriptors.lowest_free(), TableReading::Free(_)));
        // The number is given back, so the next look finds the same one or a lower.
        assert!(descriptors.lowest_free() < TableReading::Free(1000));
        assert!(descriptors.uptime_seconds() < 600.0);
        let kinds = crate::descriptor_table::read_descriptor_kinds(&descriptors);
        assert_eq!(kinds.is_none(), cfg!(windows));
    }
}
