//! The builders of a preview: `dx`, git, Cargo and what they start. They are the only programs that a preview ends, and it
//! ends them through a handle that it has had since it started them. A name or a number read from a file ends nothing.
//!
//! On Windows each is in a job of its own, which ends with the supervisor, also when that one crashes. Elsewhere each leads
//! a process group. The window and its core are not among them: those are asked, and end by themselves.

use std::fs::File;
use std::io;
use std::process::{Child, Command, ExitStatus};

use crate::tooling::live::say_to;

/// How much of the computer they may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Somebody waits for them.
    Fast,
    /// Somebody works beside them, so all else on the computer comes first.
    Quiet,
}

impl Pace {
    /// How many compilers run at once. `None` for as many as there are processors.
    fn jobs(self) -> Option<usize> {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        (self == Self::Quiet).then(|| (processors / 4).max(1))
    }
}

/// One of them, with all that it starts. Dropping it ends them.
pub struct Builder {
    child: Child,
    group: platform::Group,
}

impl Builder {
    pub fn start(mut command: Command, log: &File, pace: Pace) -> io::Result<Self> {
        say_to(&mut command, log)?;
        // The linker of Windows shares one helper among all builds of a user, unless it is told a name. One that a
        // builder started would end with it, in the middle of somebody else's build.
        command.env(
            "_MSPDBSRV_ENDPOINT_",
            format!("kangentic-preview-{}", std::process::id()),
        );
        if let Some(jobs) = pace.jobs() {
            command.env("CARGO_BUILD_JOBS", jobs.to_string());
        }
        platform::prepare(&mut command, pace);
        let mut child = command.spawn()?;
        match platform::Group::around(&child) {
            Ok(group) => Ok(Self { child, group }),
            // Nobody would end it later.
            Err(error) => {
                child.kill()?;
                child.wait()?;
                Err(error)
            }
        }
    }

    /// `None` while it runs. What it leaves behind ends with it.
    pub fn ended(&mut self) -> io::Result<Option<ExitStatus>> {
        let ended = self.child.try_wait()?;
        if ended.is_some() {
            self.group.end();
        }
        Ok(ended)
    }

    pub fn runs(&mut self) -> bool {
        matches!(self.ended(), Ok(None))
    }
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

    use super::Pace;

    /// Closing the handle ends everything in the job. Nothing else has it, and no child gets it.
    pub struct Group(Option<OwnedHandle>);

    impl Group {
        /// What the child starts from here on is in the job too. This comes right after its own start, when Windows is still
        /// loading it.
        pub fn around(child: &Child) -> io::Result<Self> {
            // SAFETY: Both arguments may be missing, and the handle that comes back is owned by nobody else.
            let job = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, None)?.0) };
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(size_of_val(&limits)).map_err(io::Error::other)?;
            // SAFETY: The job and the child are open during the calls, and the structure is the one of this class, with
            // its size.
            unsafe {
                SetInformationJobObject(
                    HANDLE(job.as_raw_handle()),
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast::<c_void>(),
                    size,
                )?;
                AssignProcessToJobObject(
                    HANDLE(job.as_raw_handle()),
                    HANDLE(child.as_raw_handle()),
                )?;
            }
            Ok(Self(Some(job)))
        }

        pub fn end(&mut self) {
            drop(self.0.take());
        }
    }

    /// All that it starts has the same priority.
    pub fn prepare(command: &mut Command, pace: Pace) {
        if pace == Pace::Quiet {
            // In place of the flags it had. There is no console here that a window could open for.
            command.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
        }
    }
}

#[cfg(unix)]
mod platform {
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    use kangentic_agent_common::process::{Processes, Signal, SignalTarget, SystemProcesses};

    use super::Pace;

    /// The group that a child leads. Its number is that of the child, and no new process gets it while one is in it.
    pub struct Group(Option<u32>);

    impl Group {
        #[expect(clippy::unnecessary_wraps, reason = "Windows can refuse a job")]
        pub fn around(child: &Child) -> io::Result<Self> {
            kangentic_run_guard::OwnChildren::note(child.id());
            Ok(Self(Some(child.id())))
        }

        /// Once, because later its number could be another program's.
        pub fn end(&mut self) {
            if let Some(leader) = self.0.take() {
                // A group with nobody in it is as good.
                let _ = SystemProcesses.signal(SignalTarget::Group(leader), Some(Signal::Kill));
            }
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            self.end();
        }
    }

    /// All that it starts has the same priority.
    pub fn prepare(command: &mut Command, pace: Pace) {
        command.process_group(0);
        if pace == Pace::Quiet {
            // SAFETY: Between the fork and the program this only asks the system for a lower priority, which takes no memory and no lock.
            // One that is refused is as good.
            unsafe {
                command.pre_exec(|| {
                    libc::nice(10);
                    Ok(())
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::tooling::preview::files::is_alive;

    /// A program that waits, and has started another one that waits. It says the number of that one.
    fn program_that_waits() -> Command {
        if cfg!(windows) {
            let mut command = Command::new("powershell");
            command.args([
                "-NoProfile",
                "-Command",
                "$p = Start-Process ping -ArgumentList '-n','60','127.0.0.1' -PassThru -NoNewWindow; $p.Id; Start-Sleep 60",
            ]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", "sleep 60 & echo $!; wait"]);
            command
        }
    }

    fn within(seconds: u64, mut holds: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            if holds() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        holds()
    }

    #[test]
    #[ignore = "needs the VM"]
    fn a_stop_ends_what_it_started_and_no_stranger() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log");
        let mut stranger = program_that_waits()
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();

        let mut builder = Builder::start(
            program_that_waits(),
            &File::create(&log).unwrap(),
            Pace::Fast,
        )
        .unwrap();
        let said = || {
            std::fs::read_to_string(&log)
                .unwrap()
                .trim()
                .parse::<u32>()
                .ok()
        };
        assert!(within(20, || said().is_some()), "it started its own child");
        let (one, other) = (builder.child.id(), said().unwrap());
        assert!(builder.runs() && is_alive(one) && is_alive(other));

        drop(builder);
        assert!(
            within(10, || !is_alive(other)),
            "the child's child has ended"
        );
        assert!(
            stranger.try_wait().unwrap().is_none(),
            "a stranger still runs"
        );
        // This test started it, and holds its handle.
        stranger.kill().unwrap();
        stranger.wait().unwrap();
    }

    #[test]
    #[ignore = "needs the VM"]
    fn what_a_builder_leaves_behind_ends_too() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log");
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 60 & echo $!"]);
        let mut builder =
            Builder::start(command, &File::create(&log).unwrap(), Pace::Fast).unwrap();
        assert!(within(10, || !builder.runs()));
        let left: u32 = std::fs::read_to_string(&log)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(within(10, || !is_alive(left)));
    }
}
