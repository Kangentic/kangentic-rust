//! The fence on macOS and Linux. There are no jobs, so a program that this one started is known by its number and by when it
//! started. It counts as long as both still fit.
//!
//! On Linux a process is held by a descriptor while it is looked at, and the signal goes through that. macOS has no such thing. A
//! signal to a group goes by the number of its leader, which no new process gets while one is in the group.

use std::collections::HashMap;
use std::io;
use std::sync::{LazyLock, Mutex, PoisonError};

use super::{Behind, Fence, NotEnded, refused};

/// What a process is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSignal {
    HangUp,
    Interrupt,
    Terminate,
    Kill,
}

impl ProcessSignal {
    const fn number(self) -> libc::c_int {
        match self {
            Self::HangUp => libc::SIGHUP,
            Self::Interrupt => libc::SIGINT,
            Self::Terminate => libc::SIGTERM,
            Self::Kill => libc::SIGKILL,
        }
    }
}

/// When each program that this one started did so, by its number.
static STARTED: LazyLock<Mutex<HashMap<u32, String>>> = LazyLock::new(Mutex::default);

/// The programs that this one started. Only those can be ended where there is no container around them.
#[derive(Debug, Clone, Copy)]
pub struct OwnChildren;

impl OwnChildren {
    /// Notes one that was just started, and that nobody has waited for.
    pub fn note(pid: u32) {
        if let Some(started) = start_of(pid) {
            let mut noted = STARTED.lock().unwrap_or_else(PoisonError::into_inner);
            noted
                .retain(|pid, started| start_of(*pid).as_ref() == Some(started) || has_group(*pid));
            noted.insert(pid, started);
        }
    }
}

/// Whether a group of this number has somebody in it.
fn has_group(leader: u32) -> bool {
    // SAFETY: it takes two numbers, and signal 0 only asks.
    as_pid(leader).is_some_and(|leader| unsafe { libc::kill(-leader, 0) } == 0)
}

/// 0, 1 and the negative numbers name processes that nobody means here.
fn as_pid(pid: u32) -> Option<libc::pid_t> {
    libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 1)
}

/// The start of a process in clock ticks since the computer started, field 22 of its `stat`. The name in it can hold anything,
/// so what counts begins after its last bracket.
#[cfg(target_os = "linux")]
fn start_of(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, after_name) = stat.rsplit_once(')')?;
    after_name.split_whitespace().nth(19).map(str::to_owned)
}

#[cfg(target_os = "macos")]
fn start_of(pid: u32) -> Option<String> {
    let pid = as_pid(pid)?;
    // SAFETY: the record is made of numbers, for which zero is a value.
    let mut about: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = libc::c_int::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: `about` lives through the call, and its size goes with it.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut about).cast(),
            size,
        )
    };
    (written == size).then(|| format!("{}.{}", about.pbi_start_tvsec, about.pbi_start_tvusec))
}

fn error_of(result: libc::c_long) -> Result<(), NotEnded> {
    if result == 0 {
        return Ok(());
    }
    Err(match io::Error::last_os_error().raw_os_error() {
        Some(libc::EPERM) => NotEnded::Refused,
        _ => NotEnded::Gone,
    })
}

/// The only place that sends one process a signal. `is_it` is asked while the process is held.
#[cfg(target_os = "linux")]
fn signal_held(
    pid: libc::pid_t,
    signal: ProcessSignal,
    is_it: impl FnOnce() -> Result<(), NotEnded>,
) -> Result<(), NotEnded> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    // SAFETY: it takes two numbers and gives a descriptor.
    let held = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if held < 0 {
        if io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
            return Err(NotEnded::Gone);
        }
        // A system from before 5.3, one whose rules forbid the call, or no descriptor left. The process may well be there.
        is_it()?;
        // SAFETY: it takes two numbers and touches no memory of this program.
        return error_of(unsafe { libc::kill(pid, signal.number()) }.into());
    }
    let held = libc::c_int::try_from(held).map_err(|_| NotEnded::Refused)?;
    // SAFETY: the descriptor is open, and nothing else owns it.
    let held = unsafe { OwnedFd::from_raw_fd(held) };
    is_it()?;
    let nothing = std::ptr::null::<libc::siginfo_t>();
    // SAFETY: the descriptor is open, and the record may be missing.
    error_of(unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            held.as_raw_fd(),
            signal.number(),
            nothing,
            0,
        )
    })
}

#[cfg(not(target_os = "linux"))]
fn signal_held(
    pid: libc::pid_t,
    signal: ProcessSignal,
    is_it: impl FnOnce() -> Result<(), NotEnded>,
) -> Result<(), NotEnded> {
    is_it()?;
    // SAFETY: it takes two numbers and touches no memory of this program.
    error_of(unsafe { libc::kill(pid, signal.number()) }.into())
}

/// The only place that sends a group a signal.
fn signal_group_of(leader: libc::pid_t, signal: ProcessSignal) -> Result<(), NotEnded> {
    // SAFETY: it takes two numbers and touches no memory of this program.
    error_of(unsafe { libc::kill(-leader, signal.number()) }.into())
}

impl Fence {
    /// Whether this program started the process of that number.
    fn check(&self, pid: u32) -> Result<(), NotEnded> {
        if matches!(self.0, Behind::Everything) || pid == std::process::id() {
            return Ok(());
        }
        let noted = STARTED.lock().unwrap_or_else(PoisonError::into_inner);
        match noted.get(&pid) {
            Some(started) if start_of(pid).as_ref() == Some(started) => Ok(()),
            Some(_) => Err(NotEnded::Gone),
            None => Err(NotEnded::Outside),
        }
    }

    /// Sends one process a signal. `is_it` says whether it is the one the caller means, and is asked while the process is held.
    ///
    /// # Errors
    /// When nothing was sent. The log has the refusal.
    pub fn signal(
        &self,
        pid: u32,
        signal: ProcessSignal,
        is_it: impl FnOnce() -> bool,
    ) -> Result<(), NotEnded> {
        let number = as_pid(pid).ok_or(NotEnded::Gone)?;
        let sent = signal_held(number, signal, || {
            self.check(pid)?;
            if is_it() { Ok(()) } else { Err(NotEnded::Gone) }
        });
        sent.map_err(|why| refused(pid, why))
    }

    /// Sends a signal to every process of the group with this leader. The leader may be over.
    ///
    /// # Errors
    /// When nothing was sent. The log has the refusal.
    pub fn signal_group(&self, leader: u32, signal: ProcessSignal) -> Result<(), NotEnded> {
        let number = as_pid(leader).ok_or(NotEnded::Gone)?;
        let is_known = matches!(self.0, Behind::Everything)
            || leader == std::process::id()
            || STARTED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&leader)
                .is_some_and(|started| start_of(leader).is_none_or(|now| now == *started));
        if !is_known {
            return Err(refused(leader, NotEnded::Outside));
        }
        signal_group_of(number, signal).map_err(|why| refused(leader, why))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_is_told_from_another() {
        let own = std::process::id();
        assert!(start_of(own).is_some());
        assert_eq!(start_of(own), start_of(own));
        assert_eq!(start_of(0x7FFF_FFF0), None);
    }

    /// The numbers of POSIX, which every system has.
    #[test]
    fn each_signal_has_its_number() {
        use ProcessSignal::{HangUp, Interrupt, Kill, Terminate};
        let numbers = [HangUp, Interrupt, Terminate, Kill].map(ProcessSignal::number);
        assert_eq!(numbers, [1, 2, 15, 9]);
    }

    /// Whoever is noted can be ended, and nobody is who was gone before the note.
    #[test]
    fn a_program_that_is_already_gone_is_not_noted() {
        const NOBODY: u32 = 0x7FFF_FFF1;
        OwnChildren::note(NOBODY);
        let noted = STARTED.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(!noted.contains_key(&NOBODY));
    }

    /// The number of one that is gone may be another's by now. All tests here share the notes, so this one notes nobody but itself:
    /// whoever is noted can be ended.
    #[test]
    fn a_new_note_forgets_who_is_gone() {
        const NOBODY: u32 = 0x7FFF_FFF0;
        let own = std::process::id();
        OwnChildren::note(own);
        STARTED
            .lock()
            .unwrap()
            .insert(NOBODY, "a while ago".to_owned());
        OwnChildren::note(own);
        let noted = STARTED.lock().unwrap();
        assert!(noted.contains_key(&own) && !noted.contains_key(&NOBODY));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_signal_that_the_system_forbids_is_refused() {
        // SAFETY: the number belongs to this thread and is always there.
        unsafe { *libc::__errno_location() = libc::EPERM };
        assert_eq!(error_of(-1), Err(NotEnded::Refused));
        assert_eq!(error_of(0), Ok(()));
    }

    // runs-here: every signal is refused, because nobody started these. A guard that let one pass would still end nobody: the last
    // question says no, and no group has that number.
    #[test]
    fn a_stranger_is_let_be() {
        let fence = Fence(Behind::Nothing);
        let parent = std::os::unix::process::parent_id();
        // A container has nobody above its first program.
        if parent > 1 {
            assert_eq!(
                fence.signal(parent, ProcessSignal::Kill, || false),
                Err(NotEnded::Outside)
            );
        }
        // Another number than the one that is noted above, because the tests run side by side.
        assert_eq!(
            fence.signal_group(0x7FFF_FFEF, ProcessSignal::Kill),
            Err(NotEnded::Outside)
        );
        for nobody in [0, 1] {
            assert_eq!(
                fence.signal(nobody, ProcessSignal::Kill, || true),
                Err(NotEnded::Gone)
            );
            assert_eq!(
                fence.signal_group(nobody, ProcessSignal::Kill),
                Err(NotEnded::Gone)
            );
        }
    }

    #[test]
    #[ignore = "needs the VM"]
    fn ends_what_it_started_and_no_later_process_of_that_number() {
        let sleeper = || {
            std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .unwrap()
        };
        let (mut own, mut stranger, mut later) = (sleeper(), sleeper(), sleeper());
        OwnChildren::note(own.id());
        // A second note keeps the first, because that one still runs.
        OwnChildren::note(later.id());
        let fence = Fence(Behind::Nothing);
        let kill = |pid| fence.signal(pid, ProcessSignal::Kill, || true);
        assert_eq!(kill(stranger.id()), Err(NotEnded::Outside));
        assert_eq!(
            fence.signal(own.id(), ProcessSignal::Kill, || false),
            Err(NotEnded::Gone)
        );
        assert!(own.try_wait().unwrap().is_none() && stranger.try_wait().unwrap().is_none());
        // As if the number had been given out again.
        STARTED
            .lock()
            .unwrap()
            .insert(stranger.id(), "another time".to_owned());
        assert_eq!(kill(stranger.id()), Err(NotEnded::Gone));
        assert_eq!(
            fence.signal_group(stranger.id(), ProcessSignal::Kill),
            Err(NotEnded::Outside)
        );
        assert_eq!(kill(own.id()), Ok(()));
        own.wait().unwrap();
        assert_eq!(kill(later.id()), Ok(()));
        later.wait().unwrap();
        assert!(
            stranger.try_wait().unwrap().is_none(),
            "the stranger still runs"
        );
        stranger.kill().unwrap();
        stranger.wait().unwrap();
    }

    #[test]
    #[ignore = "needs the VM"]
    fn a_group_is_ended_after_its_leader_is_over() {
        use std::os::unix::process::CommandExt as _;

        let mut leader = std::process::Command::new("sh")
            .args(["-c", "sleep 60 &"])
            .process_group(0)
            .spawn()
            .unwrap();
        let group = leader.id();
        OwnChildren::note(group);
        leader.wait().unwrap();
        // A later note keeps the group, because somebody is still in it.
        OwnChildren::note(std::process::id());
        let fence = Fence(Behind::Nothing);
        assert_eq!(fence.signal_group(group, ProcessSignal::Kill), Ok(()));
    }
}
