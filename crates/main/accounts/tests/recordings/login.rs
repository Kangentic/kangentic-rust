//! The cases of `tests/unit/account-login.test.ts` and `tests/unit/account-login-start.test.ts` on a terminal that is
//! made up, because the original opens its terminals itself and no recording reaches them. And the login watch, which
//! has no test there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_accounts::login::login_watch::{AccountLoginWatch, WatchedLoginFile};
use kangentic_accounts::login::{
    AccountLoginCommand, AccountLoginListener, AccountLoginRunner, LOGIN_TIMEOUT, LoginMachine,
};
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_pty::{
    OffMainPty, OffMainPtyOptions, PtyArguments, PtyError, PtyEvent, PtyHandle,
};
use kangentic_shared_types::Number;
use tokio::runtime::Handle;
use tokio::sync::mpsc;

use crate::lock;
use crate::script::{replay, settle};

type Told = Arc<Mutex<Vec<String>>>;

struct Listener(Told);

impl AccountLoginListener for Listener {
    fn on_output(&self, _: &str, data: &str) {
        lock(&self.0).push(format!("output {data}"));
    }

    fn on_backlog_read(&self, _: &str) {
        lock(&self.0).push("backlog read".to_owned());
    }

    fn on_ended(&self, _: &str, account_id: &str, cancelled: bool) {
        lock(&self.0).push(format!("ended {account_id} cancelled={cancelled}"));
    }
}

/// A terminal that exits when it is killed.
struct Terminal {
    told: Told,
    events: mpsc::UnboundedSender<PtyEvent>,
}

const EXIT: PtyEvent = PtyEvent::Exit {
    exit_code: 0,
    signal: None,
};

impl PtyHandle for Terminal {
    fn pid(&self) -> u32 {
        1
    }

    fn write(&self, data: &str) {
        lock(&self.told).push(format!("write {data}"));
    }

    fn resize(&self, cols: u16, rows: u16) {
        lock(&self.told).push(format!("resize {cols}x{rows}"));
    }

    fn kill(&self) {
        lock(&self.told).push("kill".to_owned());
        self.events
            .send(PtyEvent::Data("after the kill".to_owned()))
            .unwrap();
        self.events.send(EXIT).unwrap();
    }
}

type Opened = (String, PtyArguments, OffMainPtyOptions);

#[derive(Default)]
struct Rig {
    told: Told,
    opened: Arc<Mutex<Vec<Opened>>>,
    terminals: Arc<Mutex<Vec<mpsc::UnboundedSender<PtyEvent>>>>,
    refuses: Arc<AtomicBool>,
}

impl Rig {
    fn runner(&self, platform: Platform) -> AccountLoginRunner {
        let (told, opened) = (Arc::clone(&self.told), Arc::clone(&self.opened));
        let (terminals, refuses) = (Arc::clone(&self.terminals), Arc::clone(&self.refuses));
        let machine = LoginMachine {
            platform,
            home_folder: "/home/dev".to_owned(),
            environment: Arc::new(|| {
                let entry = |name: &str, value: &str| (name.to_owned(), value.to_owned());
                Environment::from_iter([
                    entry("PATH", "/usr/bin"),
                    entry("AGENT_HOME", "/home/dev/.agent"),
                ])
            }),
            open_terminal: Arc::new(move |file, arguments, options| {
                lock(&opened).push((file.to_owned(), arguments.clone(), options.clone()));
                let (events, received) = mpsc::unbounded_channel();
                lock(&terminals).push(events.clone());
                let handle = Terminal {
                    told: Arc::clone(&told),
                    events,
                };
                let refuses = refuses.load(Ordering::Relaxed);
                Box::pin(async move {
                    tokio::task::yield_now().await;
                    if refuses {
                        return Err(PtyError::Failed("no terminal".to_owned()));
                    }
                    Ok(OffMainPty {
                        handle: Arc::new(handle),
                        events: received,
                    })
                })
            }),
        };
        AccountLoginRunner::new(
            Arc::new(Listener(Arc::clone(&self.told))),
            machine,
            Handle::current(),
        )
    }

    fn prints(&self, terminal: usize, data: &str) {
        let event = PtyEvent::Data(data.to_owned());
        lock(&self.terminals)[terminal].send(event).unwrap();
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.told))
    }
}

fn command(cli_path: &str, args: &[&str]) -> AccountLoginCommand {
    AccountLoginCommand {
        cli_path: cli_path.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        env: Environment::from_iter([("AGENT_HOME".to_owned(), "/accounts/1".to_owned())]),
        cwd: None,
    }
}

#[test]
fn runs_the_command_with_the_account_env_and_tells_its_output_and_end() {
    let rig = Rig::default();
    replay(async {
        let runner = rig.runner(Platform::Linux);
        let login_id = runner
            .start("account-1", command("/usr/bin/agent", &["login"]))
            .await
            .unwrap();
        rig.prints(0, "open this page");
        settle().await;
        assert_eq!(runner.backlog(&login_id), "open this page");
        lock(&rig.terminals)[0].send(EXIT).unwrap();
        settle().await;
        assert_eq!(
            rig.take(),
            [
                "output open this page",
                "backlog read",
                "ended account-1 cancelled=false"
            ]
        );
        assert_eq!(runner.backlog(&login_id), "");
        assert_eq!(runner.login_id_for("account-1"), None);
    });
    let opened = lock(&rig.opened);
    let (file, arguments, options) = &opened[0];
    assert_eq!(file, "/usr/bin/agent");
    assert!(matches!(arguments, PtyArguments::List(args) if args == &["login"]));
    assert_eq!(
        (options.cols, options.rows, options.cwd.as_str()),
        (100, 28, "/home/dev")
    );
    assert_eq!(options.env["AGENT_HOME"], "/accounts/1");
    assert_eq!(options.env["PATH"], "/usr/bin");
    assert_eq!(options.env["TERM"], "xterm-256color");
}

#[test]
fn says_between_which_outputs_the_backlog_was_read() {
    let rig = Rig::default();
    replay(async {
        let runner = rig.runner(Platform::Linux);
        let login_id = runner
            .start("account-1", command("/usr/bin/agent", &[]))
            .await
            .unwrap();
        assert_eq!(runner.backlog(&login_id), "");
        rig.prints(0, "first");
        // It says nothing, and an empty text means something else to whoever hears it.
        rig.prints(0, "");
        settle().await;
        assert_eq!(runner.backlog(&login_id), "first");
        rig.prints(0, "second");
        settle().await;
        assert_eq!(
            rig.take(),
            [
                "backlog read",
                "output first",
                "backlog read",
                "output second"
            ]
        );
    });
}

#[test]
fn starts_a_windows_shim_through_the_shell() {
    let rig = Rig::default();
    replay(async {
        let runner = rig.runner(Platform::Windows);
        let shim = r"C:\Users\dev\a & (b)\agent.cmd";
        let mut command = command(shim, &["login", "a b"]);
        command.cwd = Some(r"C:\accounts\1".to_owned());
        runner.start("account-4", command).await.unwrap();
    });
    let opened = lock(&rig.opened);
    let (file, arguments, options) = &opened[0];
    assert_eq!(file, "cmd.exe");
    let PtyArguments::Line(line) = arguments else {
        unreachable!("a shim gets one line");
    };
    assert!(
        line.starts_with(r#"/d /s /c ""C:\Users\dev\a & (b)\agent.cmd" "#),
        "{line}"
    );
    assert!(line.ends_with('"'), "{line}");
    assert_eq!(options.cwd, r"C:\accounts\1");
}

#[test]
fn joins_a_sign_in_that_starts_or_runs_already() {
    let rig = Rig::default();
    replay(async {
        let runner = rig.runner(Platform::Linux);
        let agent = || command("/usr/bin/agent", &[]);
        let (first, second) = (
            runner.start("account-3", agent()),
            runner.start("account-3", agent()),
        );
        // The first two are one start, with nobody waiting for it yet.
        settle().await;
        let running = runner.login_id_for("account-3").unwrap();
        assert_eq!(first.await.unwrap(), running);
        assert_eq!(second.await.unwrap(), running);
        assert_eq!(runner.start("account-3", agent()).await.unwrap(), running);
        assert_eq!(lock(&rig.opened).len(), 1);
        let other = runner.start("account-5", agent()).await.unwrap();
        assert_ne!(other, running);
    });
}

#[test]
fn tries_again_after_a_terminal_that_did_not_open() {
    let rig = Rig::default();
    replay(async {
        let runner = rig.runner(Platform::Linux);
        rig.refuses.store(true, Ordering::Relaxed);
        let refused = runner
            .start("account-1", command("/usr/bin/agent", &[]))
            .await;
        assert_eq!(refused.unwrap_err().to_string(), "no terminal");
        rig.refuses.store(false, Ordering::Relaxed);
        runner
            .start("account-1", command("/usr/bin/agent", &[]))
            .await
            .unwrap();
        assert_eq!(rig.take(), Vec::<String>::new());
    });
}

#[test]
fn ends_a_cancelled_sign_in_once_and_passes_on_what_it_still_prints() {
    let rig = Rig::default();
    let cancelled = [
        "kill",
        "ended account-2 cancelled=true",
        "output after the kill",
    ];
    replay(async {
        let runner = rig.runner(Platform::Linux);
        let start = || runner.start("account-2", command("/usr/bin/agent", &[]));
        let login_id = start().await.unwrap();
        runner.cancel(&login_id);
        assert_eq!(runner.login_id_for("account-2"), None);
        runner.cancel(&login_id);
        settle().await;
        assert_eq!(rig.take(), cancelled);

        // One that nobody finishes is cancelled as well, and so is every one at the end.
        start().await.unwrap();
        tokio::time::advance(LOGIN_TIMEOUT - Duration::from_secs(1)).await;
        settle().await;
        assert_eq!(rig.take(), Vec::<String>::new());
        tokio::time::advance(Duration::from_secs(1)).await;
        settle().await;
        assert_eq!(rig.take(), cancelled);
        start().await.unwrap();
        runner.dispose();
        settle().await;
        assert_eq!(rig.take(), cancelled);
    });
}

#[test]
fn passes_on_keys_and_a_size_a_screen_can_have() {
    let rig = Rig::default();
    replay(async {
        let runner = rig.runner(Platform::Linux);
        let login_id = runner
            .start("account-1", command("/usr/bin/agent", &[]))
            .await
            .unwrap();
        runner.write(&login_id, "code\r");
        runner.write("another", "x");
        for (cols, rows) in [
            (20.0, 5.0),
            (500.0, 200.0),
            (19.0, 5.0),
            (501.0, 5.0),
            (20.0, 4.0),
            (20.0, 201.0),
            (80.5, 24.0),
            (f64::NAN, 24.0),
        ] {
            runner.resize(&login_id, Number::new(cols), Number::new(rows));
        }
        assert_eq!(
            rig.take(),
            ["write code\r", "resize 20x5", "resize 500x200"]
        );
    });
}

#[test]
fn keeps_the_last_64_kib_of_the_output() {
    let rig = Rig::default();
    replay(async {
        let runner = rig.runner(Platform::Linux);
        let login_id = runner
            .start("account-1", command("/usr/bin/agent", &[]))
            .await
            .unwrap();
        rig.prints(0, &"a".repeat(64 * 1024));
        rig.prints(0, "\u{1f600}b");
        settle().await;
        // Counted in UTF-16 units, where the picture has two.
        let kept = format!("{}\u{1f600}b", "a".repeat(64 * 1024 - 3));
        assert_eq!(runner.backlog(&login_id), kept);
    });
}

type Watches = Arc<Mutex<Vec<(String, Arc<dyn Fn() + Send + Sync>)>>>;

struct Closes(String, Told);

impl Drop for Closes {
    fn drop(&mut self) {
        lock(&self.1).push(format!("close {}", self.0));
    }
}

#[test]
fn watches_the_files_it_is_given_and_no_others() {
    let (told, watches): (Told, Watches) = Default::default();
    let refuses = Arc::new(AtomicBool::new(false));
    let watch = {
        let changed = Arc::clone(&told);
        let (told, watches, refuses) = (
            Arc::clone(&told),
            Arc::clone(&watches),
            Arc::clone(&refuses),
        );
        AccountLoginWatch::new(
            Arc::new(move |account_id| lock(&changed).push(format!("changed {account_id}"))),
            Box::new(move |file_path, on_change| {
                if refuses.load(Ordering::Relaxed) {
                    return Err("too many files".into());
                }
                lock(&told).push(format!("watch {file_path}"));
                lock(&watches).push((file_path.to_owned(), Arc::from(on_change)));
                Ok(Box::new(Closes(file_path.to_owned(), Arc::clone(&told))))
            }),
        )
    };
    let file = |account_id: &str, file_path: &str| WatchedLoginFile {
        account_id: account_id.to_owned(),
        file_path: file_path.to_owned(),
    };
    let take = || std::mem::take(&mut *lock(&told));

    watch.sync(&[file("one", "/1/auth"), file("two", "/2/auth")]);
    assert_eq!(take(), ["watch /1/auth", "watch /2/auth"]);
    let first = Arc::clone(&lock(&watches)[0].1);
    first();
    assert_eq!(take(), ["changed one"]);
    // The same again changes nothing, and a file that another account has now is watched again.
    watch.sync(&[file("one", "/1/auth"), file("two", "/2/auth")]);
    assert_eq!(take(), Vec::<String>::new());
    watch.sync(&[file("three", "/2/auth")]);
    assert_eq!(take(), ["close /1/auth", "close /2/auth", "watch /2/auth"]);

    refuses.store(true, Ordering::Relaxed);
    watch.sync(&[file("three", "/2/auth"), file("one", "/1/auth")]);
    assert_eq!(watch.watched_files(), ["/2/auth"]);
    refuses.store(false, Ordering::Relaxed);
    watch.sync(&[file("three", "/2/auth"), file("one", "/1/auth")]);
    assert_eq!(take(), ["watch /1/auth"]);
    watch.dispose();
    assert_eq!(take(), ["close /2/auth", "close /1/auth"]);
}
