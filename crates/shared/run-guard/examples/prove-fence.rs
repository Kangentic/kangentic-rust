//! Shows on a real Windows that the fence ends what is inside, and nothing else.
//!
//!   cargo run -p kangentic-run-guard --example prove-fence
//!
//! It starts copies of itself and no other program, some inside the job of a made-up preview and some outside. Each way of ending
//! goes for both, and the one outside has to run on every time. A copy that nobody ends goes away after a minute.
#![cfg_attr(
    windows,
    expect(
        clippy::unwrap_used,
        clippy::panic,
        clippy::zombie_processes,
        reason = "a proof stops at the first thing that is not so"
    )
)]

#[cfg(not(windows))]
fn main() {
    println!("only Windows has jobs. The tests of the fence show Linux in the container");
}

#[cfg(windows)]
fn main() {
    proof::main();
}

#[cfg(windows)]
mod proof {
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::io::{AsHandle, AsRawHandle};
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use kangentic_run_guard::{Fence, NotEnded, PreviewJob, PreviewJobHolder, RunGuard};
    use windows::Win32::Foundation::{FILETIME, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, GetCurrentProcess, GetProcessTimes,
    };

    const LIFE: Duration = Duration::from_secs(60);
    /// So long it starts programs to get a number a second time. The one outside lives longer than the whole proof.
    const TRY_FOR_A_NUMBER: Duration = Duration::from_secs(25);

    pub fn main() {
        let words: Vec<String> = std::env::args().skip(1).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            [] => prove(),
            ["wait"] => wait(),
            // Starts one more, and stays.
            ["parent"] => {
                told();
                let _child = tell_of(another_of_this(&["wait"]));
                wait();
            }
            // Starts one more, and is gone.
            ["gone-parent"] => {
                told();
                std::mem::forget(tell_of(another_of_this(&["wait"])));
            }
            ["break-away"] => {
                told();
                break_away();
                wait();
            }
            // As the supervisor of a preview.
            ["holder", folder] => {
                let guard = RunGuard::new(Path::new(folder)).unwrap();
                let holder = PreviewJobHolder::new(&guard).unwrap();
                let mut parent = another_of_this(&["parent"]);
                holder.take_in(parent.as_handle()).unwrap();
                tell(&mut parent);
                println!("{}\n{}", parent.id(), number_from(&mut parent));
                wait();
            }
            // As the failsafe of the quit.
            ["own-tree", folder] => {
                told();
                let guard = RunGuard::new(Path::new(folder)).unwrap();
                assert!(
                    PreviewJob::here(&guard).is_ok(),
                    "it is inside, and does not see it"
                );
                Fence::enter(&guard);
                let _child = tell_of(another_of_this(&["wait"]));
                let _ = Fence::here().hold_tree(std::process::id()).unwrap().end();
                println!("still here");
            }
            other => panic!("unknown words {other:?}"),
        }
    }

    /// Ends when its input closes, and else after a minute.
    fn wait() {
        thread::spawn(|| {
            thread::sleep(LIFE);
            std::process::exit(3);
        });
        for _ in std::io::stdin().lock().lines() {}
        thread::sleep(LIFE);
    }

    fn another_of_this(words: &[&str]) -> Child {
        another_of_this_with(words, CREATE_NO_WINDOW.0).unwrap()
    }

    fn another_of_this_with(words: &[&str], flags: u32) -> std::io::Result<Child> {
        Command::new(std::env::current_exe().unwrap())
            .args(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(flags)
            .spawn()
    }

    fn tell(child: &mut Child) {
        writeln!(child.stdin.as_mut().unwrap(), "inside").unwrap();
    }

    fn told() {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "inside");
    }

    /// Says which number a child has.
    fn tell_of(child: Child) -> Child {
        println!("{}", child.id());
        child
    }

    fn number_from(child: &mut Child) -> u32 {
        let mut line = String::new();
        let output = child.stdout.as_mut().unwrap();
        BufReader::with_capacity(1, output)
            .read_line(&mut line)
            .unwrap();
        line.trim().parse().unwrap()
    }

    /// Asks Windows to let a child out, by the flag of its start and by a job around this program that allows it.
    fn break_away() {
        let by_flag =
            another_of_this_with(&["wait"], CREATE_NO_WINDOW.0 | CREATE_BREAKAWAY_FROM_JOB.0);
        let by_flag = by_flag.unwrap_or_else(|_| another_of_this(&["wait"]));
        // SAFETY: the job stays open, because nothing closes it, and the structure is the one of this class, with its size.
        unsafe {
            let job = CreateJobObjectW(None, None).unwrap();
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
            let size = u32::try_from(size_of_val(&limits)).unwrap();
            let limits = (&raw const limits).cast();
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, limits, size).unwrap();
            AssignProcessToJobObject(job, GetCurrentProcess()).unwrap();
        }
        let by_job = another_of_this(&["wait"]);
        println!("{}\n{}", by_flag.id(), by_job.id());
        std::mem::forget((by_flag, by_job));
    }

    fn start_of(child: &Child) -> u64 {
        let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        let process = HANDLE(child.as_raw_handle());
        let (start_at, exit_at) = (&raw mut start, &raw mut exit);
        // SAFETY: the child holds the handle, and the call writes one time into each of the four.
        unsafe { GetProcessTimes(process, start_at, exit_at, &raw mut kernel, &raw mut user) }
            .unwrap();
        (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime)
    }

    fn is_gone(child: &mut Child) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Asked of a process this program has no handle of.
    fn has_ended(fence: &Fence, pid: u32) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            // A start that no process has, so nothing is ended here.
            if fence.end(pid, Some(0)) == Err(NotEnded::Gone) && !is_listed(pid) {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn is_listed(pid: u32) -> bool {
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        // SAFETY: the handle is asked while it is open, and closed once.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
                return false;
            };
            let runs = WaitForSingleObject(process, 0).0 != 0;
            windows::Win32::Foundation::CloseHandle(process).unwrap();
            runs
        }
    }

    struct Bench {
        fence: &'static Fence,
        holder: PreviewJobHolder,
        stranger: Child,
        shown: usize,
    }

    impl Bench {
        fn inside(&self, words: &[&str]) -> Child {
            let mut child = another_of_this(words);
            self.holder.take_in(child.as_handle()).unwrap();
            tell(&mut child);
            child
        }

        /// The one outside has to be there after each.
        fn show(&mut self, what: &str) {
            assert!(
                self.stranger.try_wait().unwrap().is_none(),
                "the stranger ended: {what}"
            );
            self.shown += 1;
            println!("ok  {what}");
        }
    }

    fn prove() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let holder = PreviewJobHolder::new(&guard).unwrap();
        let mut bench = Bench {
            fence: Box::leak(Box::new(Fence::around(&guard))),
            holder,
            stranger: another_of_this(&["wait"]),
            shown: 0,
        };
        let fence = bench.fence;
        let stranger = bench.stranger.id();

        assert_eq!(Fence::here().end(stranger, None), Err(NotEnded::NoFence));
        assert!(Fence::here().hold_tree(stranger).is_err());
        assert!(PreviewJob::here(&guard).is_err());
        bench.show("a program that is in no preview ends nothing, even with the job beside it");

        let mut child = bench.inside(&["wait"]);
        assert_eq!(fence.end(stranger, None), Err(NotEnded::Outside));
        assert_eq!(fence.end(child.id(), None), Ok(()));
        assert!(is_gone(&mut child));
        bench.show("by number");

        let mut child = bench.inside(&["wait"]);
        let held = bench.stranger.as_handle();
        assert_eq!(fence.end_held(stranger, held), Err(NotEnded::Outside));
        assert_eq!(fence.end_held(child.id(), child.as_handle()), Ok(()));
        assert!(is_gone(&mut child));
        bench.show("by a handle that is held");

        let mut child = bench.inside(&["parent"]);
        let grandchild = number_from(&mut child);
        assert_eq!(fence.hold_tree(stranger).unwrap_err(), NotEnded::Outside);
        let done = fence.hold_tree(child.id()).unwrap().end();
        // Windows gives each of the two a console host. That is inside too, and may leave before it is ended.
        assert!(
            (2..=4).contains(&done.ended) && done.refused == 0,
            "{done:?}"
        );
        assert!(done.is_root_gone);
        assert!(is_gone(&mut child) && has_ended(fence, grandchild));
        bench.show("with all it started");

        let mut child = bench.inside(&["wait"]);
        let started = start_of(&child);
        assert_eq!(
            fence.end(child.id(), Some(started + 1)),
            Err(NotEnded::Gone)
        );
        assert!(child.try_wait().unwrap().is_none());
        assert_eq!(fence.end(child.id(), Some(started)), Ok(()));
        assert!(is_gone(&mut child));
        bench.show("by number and start: another start ends nothing");

        reused_number(&mut bench);

        let mut parent = bench.inside(&["gone-parent"]);
        let orphan = number_from(&mut parent);
        assert!(is_gone(&mut parent));
        assert!(
            is_listed(orphan),
            "the child of a parent that is gone has to run"
        );
        assert_eq!(fence.end(orphan, None), Ok(()));
        assert!(has_ended(fence, orphan));
        let mut parent = another_of_this(&["gone-parent"]);
        tell(&mut parent);
        let orphan = number_from(&mut parent);
        assert!(is_gone(&mut parent));
        assert_eq!(fence.end(orphan, None), Err(NotEnded::Outside));
        assert_eq!(fence.hold_tree(orphan).unwrap_err(), NotEnded::Outside);
        assert!(is_listed(orphan));
        bench.show("a child whose parent is gone, one inside and one outside");

        // The terminals of the daily app are in jobs too.
        let other_folder = tempfile::tempdir().unwrap();
        let other = PreviewJobHolder::new(&RunGuard::new(other_folder.path()).unwrap()).unwrap();
        let mut shell = another_of_this(&["parent"]);
        other.take_in(shell.as_handle()).unwrap();
        tell(&mut shell);
        let below = number_from(&mut shell);
        for pid in [shell.id(), below] {
            assert_eq!(fence.end(pid, None), Err(NotEnded::Outside));
            assert_eq!(fence.hold_tree(pid).unwrap_err(), NotEnded::Outside);
        }
        assert!(shell.try_wait().unwrap().is_none() && is_listed(below));
        bench.show("a shell in a job of somebody else, and what runs in it");
        drop(other);
        assert!(is_gone(&mut shell));

        let mut child = bench.inside(&["break-away"]);
        let (by_flag, by_job) = (number_from(&mut child), number_from(&mut child));
        for pid in [by_flag, by_job] {
            assert_eq!(fence.end(pid, None), Ok(()), "it left the job");
            assert!(has_ended(fence, pid));
        }
        assert_eq!(fence.end(child.id(), None), Ok(()));
        assert!(is_gone(&mut child));
        bench.show(
            "a child that asks to leave the job stays in it, by the flag and by a job of its own",
        );

        let mut child = bench.inside(&["own-tree", &folder.path().to_string_lossy()]);
        let below = number_from(&mut child);
        assert!(is_gone(&mut child) && has_ended(fence, below));
        let mut rest = String::new();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        output.read_line(&mut rest).unwrap();
        assert_eq!(rest, "", "it went on after its own end");
        bench.show("a program inside ends all it started, and itself last");

        let crash_folder = tempfile::tempdir().unwrap();
        let mut supervisor = another_of_this(&["holder", &crash_folder.path().to_string_lossy()]);
        let (first, second) = (number_from(&mut supervisor), number_from(&mut supervisor));
        assert!(is_listed(first) && is_listed(second));
        // This program's own child, by the handle it has had since the start.
        supervisor.kill().unwrap();
        supervisor.wait().unwrap();
        assert!(has_ended(fence, first) && has_ended(fence, second));
        bench.show("the crash of whoever holds the job ends all in it");

        let (mut one, mut two) = (bench.inside(&["wait"]), bench.inside(&["wait"]));
        let Bench {
            holder,
            mut stranger,
            shown,
            ..
        } = bench;
        drop(holder);
        assert!(is_gone(&mut one) && is_gone(&mut two));
        assert!(stranger.try_wait().unwrap().is_none());
        println!("ok  letting go of the job ends all in it");
        // This program's own child too.
        stranger.kill().unwrap();
        stranger.wait().unwrap();
        println!(
            "{} of {} shown, and the one outside ran until the end",
            shown + 1,
            shown + 1
        );
    }

    /// Starts programs until one gets the number of one that is gone.
    fn reused_number(bench: &mut Bench) {
        let fence = bench.fence;
        let mut first = bench.inside(&["wait"]);
        let (number, started) = (first.id(), start_of(&first));
        assert_eq!(fence.end(number, Some(started)), Ok(()));
        assert!(is_gone(&mut first));
        drop(first);
        // One at a time. The one that gets the number stays.
        let mut second = None;
        let end = Instant::now() + TRY_FOR_A_NUMBER;
        while Instant::now() < end {
            let mut next = another_of_this(&["wait"]);
            if next.id() == number {
                second = Some(next);
                break;
            }
            next.kill().unwrap();
            next.wait().unwrap();
        }
        let Some(mut second) = second else {
            println!(
                "--  Windows did not give a number out again. The wrong start above stands for it"
            );
            return;
        };
        assert_eq!(fence.end(number, Some(started)), Err(NotEnded::Gone));
        assert_eq!(fence.end(number, None), Err(NotEnded::Outside));
        assert!(second.try_wait().unwrap().is_none());
        second.kill().unwrap();
        second.wait().unwrap();
        bench.show("a number that was given out again, with the old start and with none");
    }
}
