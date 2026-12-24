//! Who this process runs as.

/// The user this process runs as.
pub(super) fn user() -> u32 {
    // SAFETY: The call takes nothing and cannot fail.
    unsafe { libc::getuid() }
}

/// `new Set([process.getgid(), ...process.getgroups()])`
pub(super) fn groups() -> Vec<u32> {
    // SAFETY: The call takes nothing and cannot fail.
    let own = unsafe { libc::getgid() };
    // SAFETY: With a length of 0 the call only counts, and writes nothing.
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    let mut groups = vec![0; usize::try_from(count).unwrap_or(0)];
    // SAFETY: The buffer has room for as many as the call is told.
    let read = unsafe { libc::getgroups(count, groups.as_mut_ptr()) };
    groups.truncate(usize::try_from(read).unwrap_or(0));
    groups.push(own);
    groups
}
