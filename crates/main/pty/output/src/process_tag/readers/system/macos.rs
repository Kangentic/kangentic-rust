//! `libproc` of this Mac.

use std::ptr;

use crate::process_tag::readers::libproc::LibProc;

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemLibProc;

fn length_of(buffer: &[u8]) -> i32 {
    i32::try_from(buffer.len()).unwrap_or(i32::MAX)
}

impl LibProc for SystemLibProc {
    fn list_all_pids(&self, buffer: &mut [u8]) -> i32 {
        // SAFETY: the kernel writes at most `length_of(buffer)` bytes into `buffer`.
        unsafe { libc::proc_listallpids(buffer.as_mut_ptr().cast(), length_of(buffer)) }
    }

    fn pid_info(&self, pid: u32, flavor: i32, buffer: &mut [u8]) -> i32 {
        let length = length_of(buffer);
        // SAFETY: the kernel writes at most `length` bytes into `buffer`.
        unsafe {
            libc::proc_pidinfo(
                pid.cast_signed(),
                flavor,
                0,
                buffer.as_mut_ptr().cast(),
                length,
            )
        }
    }

    fn file_info(&self, pid: u32, file: i32, flavor: i32, buffer: &mut [u8]) -> i32 {
        let length = length_of(buffer);
        // SAFETY: the kernel writes at most `length` bytes into `buffer`.
        unsafe {
            libc::proc_pidfdinfo(
                pid.cast_signed(),
                file,
                flavor,
                buffer.as_mut_ptr().cast(),
                length,
            )
        }
    }

    fn arguments(&self, pid: u32, buffer: &mut [u8]) -> Option<usize> {
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid.cast_signed()];
        let mut length = buffer.len();
        // SAFETY: `name` holds the 3 numbers it says, `length` holds the size of `buffer`, and nothing is
        // set, so the last two are empty. The kernel writes at most `length` bytes.
        let status = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                3,
                buffer.as_mut_ptr().cast(),
                &raw mut length,
                ptr::null_mut(),
                0,
            )
        };
        (status == 0).then_some(length)
    }
}
