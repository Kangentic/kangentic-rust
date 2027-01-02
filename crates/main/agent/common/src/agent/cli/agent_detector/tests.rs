//! The cases of the `tests/unit/agent-detector-*.test.ts` files, on files in memory and with no program
//! started. The ones about one agent's own paths belong to its adapter.

use super::*;
use std::collections::VecDeque;
use std::fmt::Write;

use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tracing::field::{Field, Visit};
use tracing::subscriber::DefaultGuard;

use crate::agent::fake_wsl::TestTags;
use crate::agent::wsl_distro::WslExec;
use crate::clock::SystemClock;
use crate::files::MemoryFiles;
use crate::process::fake::FakeProcesses;
use crate::shared::child_env::Environment;
use crate::utility_process::off_main_exec::{
    ExecCommand, ExecError, ExecFailure, ExecOutput, HostExecRequest,
};

type Reply = Result<ExecOutput, ExecError>;

/// Keeps every log line of its thread.
struct LogLines(Arc<Mutex<Vec<String>>>);

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl tracing::Subscriber for LogLines {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        lock(&self.0).push(message.0);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[derive(Default)]
struct Script {
    on_path: HashMap<String, Vec<String>>,
    names_asked: Vec<String>,
    /// Holds back the next lookup.
    held_lookup: Option<oneshot::Receiver<()>>,
    asked: Vec<HostExecRequest>,
    /// The answers in order, and then the answer for a path.
    next: VecDeque<Reply>,
    by_path: HashMap<String, Reply>,
    held: VecDeque<oneshot::Receiver<String>>,
    distro_reads: Vec<Vec<String>>,
    distro_errors: VecDeque<ExecError>,
}

struct Bench {
    files: Arc<MemoryFiles>,
    script: Arc<Mutex<Script>>,
    lines: Arc<Mutex<Vec<String>>>,
    services: Arc<DetectionServices>,
    _logging: DefaultGuard,
}

fn printed(stdout: &str, stderr: &str) -> Reply {
    Ok(ExecOutput {
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
    })
}

fn failure(message: &str) -> ExecFailure {
    ExecFailure {
        message: message.to_owned(),
        code: None,
        exit_code: None,
        killed: false,
        signal: None,
        stdout: String::new(),
        stderr: String::new(),
        cmd: None,
    }
}

fn failed(failure: ExecFailure) -> Reply {
    Err(ExecError::Failed(Box::new(failure)))
}

fn exit_code(code: i64, stderr: &str) -> Reply {
    failed(ExecFailure {
        exit_code: Some(code),
        stderr: stderr.to_owned(),
        ..failure("Command failed")
    })
}

fn timed_out() -> Reply {
    failed(ExecFailure {
        killed: true,
        signal: Some("SIGTERM".to_owned()),
        ..failure("Command timed out")
    })
}

fn host_errors() -> [ExecError; 2] {
    let method = "exec".to_owned();
    let exited = "The pty host exited and did not answer exec in time".to_owned();
    [
        ExecError::HostTimeout { method },
        ExecError::HostExited(exited),
    ]
}

/// The CLI a request asks for its version.
fn asked_path(request: &HostExecRequest) -> String {
    match &request.command {
        ExecCommand::File { file, .. } => file.clone(),
        ExecCommand::Line(line) => {
            let head = line.strip_suffix(" --version").unwrap_or(line);
            head.trim_matches('"').to_owned()
        }
    }
}

impl Bench {
    fn new(platform: Platform) -> Self {
        Self::with(platform, |_| {})
    }

    fn with(platform: Platform, change: impl FnOnce(&mut DetectionServices)) -> Self {
        let lines = Arc::new(Mutex::new(Vec::new()));
        kangentic_port_fixtures::keep_every_line();
        let logging = tracing::subscriber::set_default(LogLines(Arc::clone(&lines)));
        let files = Arc::new(MemoryFiles::default());
        let script = Arc::new(Mutex::new(Script::default()));

        let off_main = Arc::new(OffMain::new(
            Arc::new(FakeProcesses::default()),
            platform,
            None,
        ));
        let seen = Arc::clone(&script);
        off_main.set_executor(Some(Arc::new(move |request, _budget| {
            let mut script = lock(&seen);
            let path = asked_path(&request);
            script.asked.push(request);
            if let Some(held) = script.held.pop_front() {
                return async move { printed(&held.await.unwrap(), "") }.boxed();
            }
            let by_path = script.by_path.get(&path).cloned();
            let reply = script.next.pop_front().or(by_path);
            std::future::ready(reply.unwrap_or_else(|| printed("", ""))).boxed()
        })));

        let seen = Arc::clone(&script);
        let read_distro: WslExec = Arc::new(move |args, _timeout| {
            let mut script = lock(&seen);
            let reply = match script.distro_errors.pop_front() {
                Some(error) => Err(error),
                None if args.len() == 6 => printed(
                    "__KANGENTIC_ENV_BEGIN__\nHOME=/home/dev\nPATH=/node/bin:/usr/bin\n__KANGENTIC_ENV_END__\n",
                    "",
                ),
                None => {
                    let root = r"\\wsl.localhost\Ubuntu";
                    printed(&format!("{root}\\home\\dev\n{root}\nnat\n"), "")
                }
            };
            script.distro_reads.push(args);
            std::future::ready(reply).boxed()
        });
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let distros = Arc::new(WslDistros::new(read_distro, Arc::clone(&clock)));
        let targets = CliTargets::new(
            Arc::clone(&off_main),
            Arc::clone(&distros),
            Arc::new(TestTags),
            platform,
        );
        let disk: Arc<dyn Files> = files.clone();
        let mut services =
            DetectionServices::new(disk, off_main, distros, Arc::new(targets), clock, platform);
        services.environment = Arc::new(|| {
            let path = r"C:\Users\dev\bin;C:\Windows\System32";
            Environment::from([("PATH".to_owned(), path.to_owned())])
        });
        let seen = Arc::clone(&script);
        services.look_up = Arc::new(move |name| {
            let mut script = lock(&seen);
            let found = script.on_path.get(&name).cloned().unwrap_or_default();
            script.names_asked.push(name);
            let held = script.held_lookup.take();
            async move {
                if let Some(held) = held {
                    held.await.unwrap();
                }
                found
            }
            .boxed()
        });
        services.program_poll = Duration::from_millis(5);
        change(&mut services);
        Self {
            files,
            script,
            lines,
            services: Arc::new(services),
            _logging: logging,
        }
    }

    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        lock(&self.script)
    }

    fn write(&self, path: &str, contents: &str) {
        let is_windows_path = path.contains('\\');
        let of_path = if is_windows_path {
            Platform::Windows
        } else {
            Platform::Linux
        };
        let parent = of_path.dirname(path);
        self.files.create_directories(&parent).unwrap();
        self.files.write(path, contents.as_bytes()).unwrap();
    }

    fn put_on_path(&self, name: &str, paths: &[&str]) {
        let paths = paths.iter().map(|path| (*path).to_owned()).collect();
        self.script().on_path.insert(name.to_owned(), paths);
    }

    /// What the CLI at a path answers from now on.
    fn answers(&self, path: &str, reply: Reply) {
        self.script().by_path.insert(path.to_owned(), reply);
    }

    fn prints(&self, path: &str, version: &str) {
        self.answers(path, printed(version, ""));
    }

    /// Holds back the answer of the next probe until it is sent.
    fn hold(&self) -> oneshot::Sender<String> {
        let (send, receive) = oneshot::channel();
        self.script().held.push_back(receive);
        send
    }

    fn asked(&self) -> Vec<String> {
        self.script().asked.iter().map(asked_path).collect()
    }

    fn times_asked(&self) -> usize {
        self.script().asked.len()
    }

    async fn until_asked(&self, times: usize) {
        while self.times_asked() < times {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    /// The first log line that contains the text.
    fn line(&self, text: &str) -> String {
        let lines = lock(&self.lines);
        let line = lines.iter().find(|line| line.contains(text));
        line.unwrap_or_else(|| panic!("no line with {text} in {lines:#?}"))
            .clone()
    }

    fn detector(&self, config: AgentDetectorConfig) -> AgentDetector {
        AgentDetector::new(config, Arc::clone(&self.services))
    }

    fn testcli(&self) -> AgentDetector {
        self.detector(config("testcli"))
    }
}

/// Takes any output as the version.
fn config(name: &str) -> AgentDetectorConfig {
    AgentDetectorConfig::new(name, Arc::new(|raw: &str| Some(raw.trim().to_owned())))
}

/// Takes only output that starts with a digit.
fn strict(name: &str) -> AgentDetectorConfig {
    let version = |raw: &str| {
        raw.starts_with(|first: char| first.is_ascii_digit())
            .then(|| raw.to_owned())
    };
    AgentDetectorConfig::new(name, Arc::new(version))
}

const LIVE: DetectOptions = DetectOptions {
    allow_remembered: false,
    ahead: false,
};
const LIST: DetectOptions = DetectOptions {
    allow_remembered: true,
    ahead: false,
};
const AHEAD: DetectOptions = DetectOptions {
    allow_remembered: false,
    ahead: true,
};

fn found(path: &str, version: &str) -> AgentInfo {
    AgentInfo {
        found: true,
        path: Some(path.to_owned()),
        version: Some(version.to_owned()),
        ..AgentInfo::default()
    }
}

fn not_found(path: &str, detail: &str) -> AgentInfo {
    AgentInfo {
        path: Some(path.to_owned()),
        detection_error: Some(detail.to_owned()),
        ..AgentInfo::default()
    }
}

/// A detection that runs beside the test.
fn start(detector: &AgentDetector, path: Option<&'static str>) -> JoinHandle<Arc<AgentInfo>> {
    let detector = detector.clone();
    tokio::spawn(async move { detector.detect(path, LIVE).await })
}

async fn still_waits(detection: &JoinHandle<Arc<AgentInfo>>) -> bool {
    tokio::time::sleep(Duration::from_millis(60)).await;
    !detection.is_finished()
}

const CLI: &str = "/bin/testcli";

/// A CLI that answers 1.2.3.
fn a_cli() -> Bench {
    let bench = Bench::new(Platform::Linux);
    bench.write(CLI, "echo 1.2.3");
    bench.prints(CLI, "1.2.3");
    bench
}

mod identity {
    use super::*;
    use CliIdentitySinceDetection::{Changed, Same, Unknown};

    fn update(bench: &Bench) {
        bench.write(CLI, "echo 1.2.4 from the update");
        bench.prints(CLI, "1.2.4");
    }

    #[tokio::test]
    async fn records_the_file_of_a_cli_it_found_and_of_no_other() {
        let known_place = AgentDetectorConfig {
            fallback_paths: vec![CLI.to_owned()],
            ..config("testcli")
        };
        let ways = [
            (config("testcli"), Some(CLI), false),
            (config("testcli"), None, true),
            (known_place, None, false),
        ];
        for (config, path, is_on_path) in ways {
            for (version, identity) in [("1.2.3", Same), ("", Unknown)] {
                let bench = a_cli();
                bench.prints(CLI, version);
                if is_on_path {
                    bench.put_on_path("testcli", &[CLI]);
                }
                let result = bench.detector(config.clone()).detect(path, LIVE).await;
                assert_eq!(result.found, identity == Same);
                assert_eq!(bench.services.identities.since_detection(CLI), identity);
            }
        }
    }

    #[tokio::test]
    async fn answers_from_the_cache_until_the_file_changes() {
        let bench = a_cli();
        let detector = bench.testcli();
        let replaced = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&replaced);
        detector.on_cli_replaced(Some(Arc::new(move |path| {
            lock(&heard).push(path.to_owned())
        })));
        let first = detector.detect(Some(CLI), LIVE).await;
        assert_eq!(*first, found(CLI, "1.2.3"));
        assert!(Arc::ptr_eq(&first, &detector.detect(Some(CLI), LIVE).await));
        assert_eq!(bench.times_asked(), 1);
        assert!(lock(&replaced).is_empty());

        update(&bench);
        assert_eq!(bench.services.identities.since_detection(CLI), Changed);
        assert_eq!(*detector.detect(Some(CLI), LIVE).await, found(CLI, "1.2.4"));
        assert_eq!(detector.cached_version(None).as_deref(), Some("1.2.4"));
        assert_eq!(bench.services.identities.since_detection(CLI), Same);
        detector.detect(Some(CLI), LIVE).await;
        assert_eq!(bench.times_asked(), 2);
        assert_eq!(*lock(&replaced), [CLI]);
        let line = "[agent-detect] testcli: /bin/testcli (1.2.3) changed on disk since detection found it; detecting again.";
        assert_eq!(bench.line("changed on disk"), line);
    }

    #[tokio::test]
    async fn finds_a_cli_where_path_puts_it_now() {
        let bench = a_cli();
        bench.put_on_path("testcli", &[CLI]);
        let detector = bench.testcli();
        detector.detect(None, LIVE).await;
        bench.files.remove_file(CLI).unwrap();
        bench.write("/moved/testcli", "echo 1.2.4");
        bench.prints("/moved/testcli", "1.2.4");
        bench.put_on_path("testcli", &["/moved/testcli"]);
        assert_eq!(
            *detector.detect(None, LIVE).await,
            found("/moved/testcli", "1.2.4")
        );
    }

    #[tokio::test]
    async fn does_not_keep_a_not_found_from_the_middle_of_a_replacement() {
        let bench = a_cli();
        bench.put_on_path("testcli", &[CLI]);
        let detector = bench.testcli();
        detector.detect(None, LIVE).await;
        bench.files.remove_file(CLI).unwrap();
        bench.put_on_path("testcli", &[]);
        for _ in 0..2 {
            assert_eq!(*detector.detect(None, LIVE).await, AgentInfo::default());
        }
        assert!(bench.line("NOT FOUND").ends_with(
            "The CLI found earlier changed on disk, and an update may still be replacing it, so this result is not kept and the next detection probes again."
        ));
        update(&bench);
        bench.put_on_path("testcli", &[CLI]);
        assert_eq!(*detector.detect(None, LIVE).await, found(CLI, "1.2.4"));
    }

    #[tokio::test]
    async fn keeps_no_not_found_when_the_listener_invalidates_the_cache() {
        let bench = a_cli();
        bench.put_on_path("testcli", &[CLI]);
        let detector = bench.testcli();
        detector.detect(None, LIVE).await;
        let told = detector.clone();
        detector.on_cli_replaced(Some(Arc::new(move |_| told.invalidate_cache())));
        bench.files.remove_file(CLI).unwrap();
        bench.put_on_path("testcli", &[]);
        assert_eq!(*detector.detect(None, LIVE).await, AgentInfo::default());
        update(&bench);
        bench.put_on_path("testcli", &[CLI]);
        assert_eq!(*detector.detect(None, LIVE).await, found(CLI, "1.2.4"));
    }

    #[tokio::test]
    async fn forgets_the_version_of_a_replaced_override_that_fails() {
        for options in [LIVE, LIST] {
            let bench = a_cli();
            bench.services.store.enable("/config/probe-cache.json");
            let detector = bench.testcli();
            detector.detect(Some(CLI), LIVE).await;
            update(&bench);
            bench.answers(CLI, exit_code(1, ""));
            let during = detector.detect(Some(CLI), options).await;
            assert_eq!(*during, not_found(CLI, "exit code 1"));
            assert_eq!(detector.cached_version(None), None);
            bench.prints(CLI, "1.2.4");
            assert_eq!(*detector.detect(Some(CLI), LIVE).await, found(CLI, "1.2.4"));
        }
    }

    #[tokio::test]
    async fn drops_every_answer_with_the_replaced_path() {
        let bench = a_cli();
        bench.put_on_path("testcli", &[CLI]);
        let (detector, other) = (bench.testcli(), bench.testcli());
        detector.detect(None, LIVE).await;
        detector.detect(Some(CLI), LIVE).await;
        other.detect(Some(CLI), LIVE).await;
        update(&bench);
        let new = found(CLI, "1.2.4");
        assert_eq!(*detector.detect(Some(CLI), LIVE).await, new);
        assert_eq!(*detector.detect(None, LIVE).await, new);
        assert_eq!(*other.detect(Some(CLI), LIVE).await, new);
        assert_eq!(bench.times_asked(), 6);
    }

    #[tokio::test]
    async fn shares_one_detection_of_a_replaced_cli() {
        let bench = a_cli();
        let detector = bench.testcli();
        let replaced = Arc::new(Mutex::new(0));
        let heard = Arc::clone(&replaced);
        detector.on_cli_replaced(Some(Arc::new(move |_| *lock(&heard) += 1)));
        detector.detect(Some(CLI), LIVE).await;
        update(&bench);
        let release = bench.hold();
        let first = start(&detector, Some(CLI));
        bench.until_asked(2).await;
        let second = start(&detector, Some(CLI));
        assert!(still_waits(&second).await);
        release.send("1.2.4".to_owned()).unwrap();
        assert_eq!(*first.await.unwrap(), found(CLI, "1.2.4"));
        assert_eq!(*second.await.unwrap(), found(CLI, "1.2.4"));
        assert_eq!((bench.times_asked(), *lock(&replaced)), (2, 1));
    }

    #[tokio::test]
    async fn keeps_nothing_of_a_detection_an_invalidation_overtook() {
        let bench = a_cli();
        let detector = bench.testcli();
        detector.detect(Some(CLI), LIVE).await;
        update(&bench);
        let release_old = bench.hold();
        let old = start(&detector, Some(CLI));
        bench.until_asked(2).await;
        detector.invalidate_cache();
        let release_new = bench.hold();
        let new = start(&detector, Some(CLI));
        bench.until_asked(3).await;
        release_old.send("1.2.4".to_owned()).unwrap();
        assert_eq!(*old.await.unwrap(), found(CLI, "1.2.4"));
        assert_eq!(detector.cached_version(None), None);
        // The old one did not clear the new one either.
        let joiner = start(&detector, Some(CLI));
        assert!(still_waits(&joiner).await);
        assert_eq!(bench.times_asked(), 3);
        release_new.send("1.2.5".to_owned()).unwrap();
        assert_eq!(*new.await.unwrap(), found(CLI, "1.2.5"));
        assert_eq!(*joiner.await.unwrap(), found(CLI, "1.2.5"));
        assert_eq!(detector.cached_version(None).as_deref(), Some("1.2.5"));
    }
}

mod update {
    use super::*;

    const SHIM: &str = "C:/npm/testcli.cmd";
    const PACKAGE: &str = "C:/npm/node_modules/testcli";
    const PROGRAM: &str = "C:/npm/node_modules/testcli/bin/testcli.exe";
    const PLACEHOLDER: &str = "echo \"Error: claude native binary not installed.\" >&2\nexit 126\n";

    fn whole_program() -> String {
        format!("MZ{}", "\u{1}".repeat(8000))
    }

    fn install(bench: &Bench) {
        let shim = "@ECHO off\r\n\"%dp0%\\node_modules\\testcli\\bin\\testcli.exe\"   %*\r\n";
        bench.write(SHIM, shim);
        bench.write(PROGRAM, &whole_program());
        bench.put_on_path("testcli", &[SHIM]);
    }

    fn uninstall(bench: &Bench) {
        bench.files.remove_tree(PACKAGE).unwrap();
        bench.files.remove_file(SHIM).unwrap();
    }

    /// An installed CLI, found once.
    async fn an_install(platform: Platform, wait: Duration) -> (Bench, AgentDetector) {
        let bench = Bench::with(platform, |services| services.program_wait = wait);
        install(&bench);
        bench.prints(SHIM, "1.2.3");
        let detector = bench.testcli();
        assert_eq!(*detector.detect(None, LIVE).await, found(SHIM, "1.2.3"));
        (bench, detector)
    }

    const LONG: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(40);

    #[tokio::test(start_paused = true)]
    async fn waits_until_the_program_is_whole_again() {
        let ways: [fn(&Bench); 4] = [
            |bench| bench.files.remove_file(PROGRAM).unwrap(),
            uninstall,
            |bench| bench.write(PROGRAM, PLACEHOLDER),
            |bench| bench.write(PROGRAM, ""),
        ];
        for break_install in ways {
            let (bench, detector) = an_install(Platform::Windows, LONG).await;
            break_install(&bench);
            let first = start(&detector, None);
            assert!(still_waits(&first).await);
            let second = start(&detector, None);
            assert!(still_waits(&second).await);
            install(&bench);
            assert_eq!(*first.await.unwrap(), found(SHIM, "1.2.3"));
            assert_eq!(*second.await.unwrap(), found(SHIM, "1.2.3"));
            bench.line("testcli.cmd is being replaced on disk; waiting for it.");
            bench.line("testcli.cmd is whole again after ");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_a_program_with_no_shim() {
        const NATIVE: &str = r"C:\native\testcli.exe";
        let bench = Bench::new(Platform::Windows);
        bench.write(NATIVE, &whole_program());
        bench.prints(NATIVE, "1.2.3");
        let detector = bench.testcli();
        detector.detect(Some(NATIVE), LIVE).await;
        bench.files.remove_file(NATIVE).unwrap();
        let detection = start(&detector, Some(NATIVE));
        assert!(still_waits(&detection).await);
        bench.write(NATIVE, &whole_program());
        assert_eq!(*detection.await.unwrap(), found(NATIVE, "1.2.3"));
    }

    #[tokio::test(start_paused = true)]
    async fn finds_nothing_for_an_update_cut_short_until_the_program_is_back() {
        let (bench, detector) = an_install(Platform::Windows, SHORT).await;
        bench.files.remove_file(PROGRAM).unwrap();
        for _ in 0..2 {
            assert!(!detector.detect(None, LIVE).await.found);
        }
        bench.line("testcli.cmd was still not a whole program after 40 ms");
        install(&bench);
        assert_eq!(*detector.detect(None, LIVE).await, found(SHIM, "1.2.3"));
    }

    /// The time of the original. A start sits through it, so a longer one holds a card back.
    #[tokio::test(start_paused = true)]
    async fn an_update_has_fifteen_seconds() {
        let bench = Bench::new(Platform::Windows);
        install(&bench);
        bench.prints(SHIM, "1.2.3");
        let detector = bench.testcli();
        assert!(detector.detect(None, LIVE).await.found);
        bench.files.remove_file(PROGRAM).unwrap();
        let started_at = Instant::now();
        assert!(!detector.detect(None, LIVE).await.found);
        assert_eq!(started_at.elapsed().as_secs(), 15);
        bench.line("testcli.cmd was still not a whole program after 15000 ms");
    }

    #[tokio::test(start_paused = true)]
    async fn uses_another_install_at_once_or_when_the_wait_runs_out() {
        const OTHER: &str = r"C:\other\testcli.exe";
        for is_gone in [true, false] {
            let wait = if is_gone { LONG } else { SHORT };
            let (bench, detector) = an_install(Platform::Windows, wait).await;
            bench.write(OTHER, &whole_program());
            bench.prints(OTHER, "3.0.0");
            bench.put_on_path("testcli", &[OTHER]);
            if is_gone {
                bench.files.remove_file(SHIM).unwrap();
            } else {
                bench.write(PROGRAM, PLACEHOLDER);
            }
            let started_at = Instant::now();
            assert_eq!(*detector.detect(None, LIVE).await, found(OTHER, "3.0.0"));
            assert_eq!(started_at.elapsed() < Duration::from_millis(5), is_gone);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn shows_a_list_the_answer_from_before_the_update() {
        for uninstalls in [true, false] {
            let (bench, detector) = an_install(Platform::Windows, LONG).await;
            let before = detector.detect(None, LIVE).await;
            if uninstalls {
                uninstall(&bench);
                bench.put_on_path("testcli", &[]);
            } else {
                bench.write(PROGRAM, PLACEHOLDER);
                assert!(Arc::ptr_eq(&before, &detector.detect(None, LIST).await));
            }
            let detection = start(&detector, None);
            assert!(still_waits(&detection).await);
            assert!(Arc::ptr_eq(&before, &detector.detect(None, LIST).await));
            assert!(still_waits(&detection).await);
            install(&bench);
            assert_eq!(*detection.await.unwrap(), found(SHIM, "1.2.3"));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn shows_a_list_that_answer_also_right_after_the_start() {
        let (bench, detector) = an_install(Platform::Windows, LONG).await;
        let before = detector.detect(None, LIVE).await;
        uninstall(&bench);
        bench.put_on_path("testcli", &[]);
        let mut live = Box::pin(detector.detect(None, LIVE));
        // The look at the disk has only begun.
        assert!((&mut live).now_or_never().is_none());
        assert!(Arc::ptr_eq(&before, &detector.detect(None, LIST).await));
        install(&bench);
        assert_eq!(*live.await, found(SHIM, "1.2.3"));
    }

    #[tokio::test(start_paused = true)]
    async fn ends_a_wait_whose_cache_was_invalidated() {
        let (bench, detector) = an_install(Platform::Windows, LONG).await;
        uninstall(&bench);
        let detection = start(&detector, None);
        assert!(still_waits(&detection).await);
        detector.invalidate_cache();
        bench.put_on_path("testcli", &[]);
        assert!(!detector.detect(None, LIVE).await.found);
        install(&bench);
        // The wait drops the NOT FOUND that was kept in the gap.
        assert_eq!(*detection.await.unwrap(), found(SHIM, "1.2.3"));
        assert_eq!(*detector.detect(None, LIVE).await, found(SHIM, "1.2.3"));
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_nothing_off_windows() {
        let (bench, detector) = an_install(Platform::Linux, LONG).await;
        bench.write(PROGRAM, PLACEHOLDER);
        assert_eq!(*detector.detect(None, LIVE).await, found(SHIM, "1.2.3"));
        assert_eq!(bench.times_asked(), 1);
    }

    /// Whoever hears of a replaced CLI drops what it knew of it, once for one update.
    #[tokio::test]
    async fn tells_once_of_a_replacement_that_two_callers_see_together() {
        let bench = a_cli();
        let detector = bench.testcli();
        let told = Arc::new(Mutex::new(0));
        let heard = Arc::clone(&told);
        detector.on_cli_replaced(Some(Arc::new(move |_| *lock(&heard) += 1)));
        detector.detect(Some(CLI), LIVE).await;
        bench.write(CLI, "echo 1.2.4 from the update");
        bench.prints(CLI, "1.2.4");
        let (first, second) = tokio::join!(
            detector.detect(Some(CLI), LIVE),
            detector.detect(Some(CLI), LIVE),
        );
        assert_eq!(*first, found(CLI, "1.2.4"));
        assert_eq!(*second, found(CLI, "1.2.4"));
        assert_eq!((*lock(&told), bench.times_asked()), (1, 2));
    }

    /// Keeps the only thread for work that blocks busy, so that a look at the disk waits. Comes back once it is.
    async fn hold_the_disk() -> std::sync::mpsc::Sender<()> {
        let (release, released) = std::sync::mpsc::channel();
        let (begin, begun) = oneshot::channel();
        tokio::task::spawn_blocking(move || {
            begin.send(()).unwrap();
            released.recv().unwrap();
        });
        begun.await.unwrap();
        release
    }

    /// The CLI is looked at twice: whether it is being replaced, and whether it is still the same file.
    fn is_asked_again_after_an_invalidation(in_the_second_look: bool) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let (bench, detector) = an_install(Platform::Windows, LONG).await;
            bench.prints(SHIM, "2.0.0");
            let mut held = hold_the_disk().await;
            let mut live = Box::pin(detector.detect(None, LIVE));
            assert!((&mut live).now_or_never().is_none());
            if in_the_second_look {
                let next = hold_the_disk();
                let (next, ()) = tokio::join!(next, async { held.send(()).unwrap() });
                held = next;
                for _ in 0..50 {
                    assert!((&mut live).now_or_never().is_none());
                    tokio::task::yield_now().await;
                }
                assert!(lock(&detector.detector.state).looks.is_empty());
            }
            detector.invalidate_cache();
            held.send(()).unwrap();
            assert_eq!(*live.await, found(SHIM, "2.0.0"));
        });
    }

    #[test]
    fn asks_again_when_the_cache_is_invalidated_while_the_file_is_looked_at() {
        is_asked_again_after_an_invalidation(false);
    }

    #[test]
    fn asks_again_when_the_cache_is_invalidated_during_the_second_look() {
        is_asked_again_after_an_invalidation(true);
    }
}

mod matches_on_path {
    use super::*;

    const TARGET: &str = r"node_modules\@google\gemini-cli\bundle\gemini.js";
    const LIVE_SHIM: &str = r"C:\npm\gemini.cmd";
    const PLAIN: &str = r"C:\project\tool.cmd";

    fn cmd_shim() -> String {
        format!("@echo off\r\nnode \"%~dp0\\{TARGET}\" %*\r\n")
    }

    fn a_live_shim() -> Bench {
        let bench = Bench::new(Platform::Windows);
        bench.write(LIVE_SHIM, &cmd_shim());
        bench.write(&format!(r"C:\npm\{TARGET}"), "");
        bench.prints(LIVE_SHIM, "0.37.0\n");
        bench.write(PLAIN, "@echo off\r\necho 1.2.3\r\n");
        bench
    }

    fn dead_shim(bench: &Bench, name: &str) -> String {
        let path = format!(r"C:\project\{name}");
        let is_powershell = name.ends_with(".ps1");
        let target = TARGET.replace('\\', "/");
        let powershell = format!("& \"node$exe\"  \"$basedir/{target}\" $args\n");
        bench.write(
            &path,
            &if is_powershell {
                powershell
            } else {
                cmd_shim()
            },
        );
        path
    }

    fn failing(bench: &Bench, name: &str) -> String {
        let path = format!(r"C:\failing\{name}.cmd");
        bench.write(&path, "@echo off\r\nexit /b 1\r\n");
        bench.answers(&path, exit_code(1, ""));
        path
    }

    fn put(bench: &Bench, name: &str, paths: &[String]) {
        bench.put_on_path(name, &paths.iter().map(String::as_str).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn skips_a_dead_shim_without_starting_it() {
        for name in ["gemini.cmd", "gemini.ps1"] {
            let bench = a_live_shim();
            let dead = dead_shim(&bench, name);
            bench.put_on_path("gemini", &[&dead, LIVE_SHIM]);
            let result = bench.detector(config("gemini")).detect(None, LIVE).await;
            assert_eq!(*result, found(LIVE_SHIM, "0.37.0"));
            assert_eq!(bench.asked(), [LIVE_SHIM]);
            let line = format!(
                "[agent-detect] gemini: \"gemini\" matched {dead}, an npm shim whose target C:\\project\\{TARGET} does not exist; skipping it without a version probe."
            );
            assert_eq!(bench.line("npm shim whose target"), line);
        }
    }

    #[tokio::test]
    async fn sums_up_a_search_that_found_nothing() {
        let bench = a_live_shim();
        let dead = dead_shim(&bench, "gemini.cmd");
        bench.put_on_path("gemini", &[&dead]);
        let config = AgentDetectorConfig {
            fallback_paths: vec![PLAIN.to_owned(), r"C:\none.exe".to_owned()],
            ..config("gemini")
        };
        bench.answers(PLAIN, exit_code(1, ""));
        let result = bench.detector(config).detect(None, LIVE).await;
        assert_eq!(*result, AgentInfo::default());
        let line = "[agent-detect] gemini: NOT FOUND. PATH had 2 segments; PATH matches tried: gemini: 1 found, 0 probed, 1 skipped as dead npm shims; 1/2 fallback paths existed but failed version probe; 1 did not exist on disk. Configure cliPath in Settings if installed elsewhere.";
        assert_eq!(bench.line("NOT FOUND"), line);
    }

    #[tokio::test]
    async fn says_why_a_match_was_passed_over() {
        let long = format!("Error: {}", "a".repeat(250));
        let cut = format!("exit code 1: Error: {}...", "a".repeat(193));
        let spawn_error = ExecFailure {
            code: Some("ENOENT".to_owned()),
            ..failure("spawn ENOENT")
        };
        let missing_module = "node:internal/modules/cjs/loader:1228\n  throw err;\n  ^\n\nError: Cannot find module 'x'";
        let cases = [
            (
                exit_code(1, missing_module),
                "exit code 1: Error: Cannot find module 'x'",
            ),
            (
                exit_code(1, "Loading configuration...\nError: cannot resolve module"),
                "exit code 1: Error: cannot resolve module",
            ),
            (exit_code(1, &long), &cut),
            (failed(spawn_error), "ENOENT"),
            (failed(failure("some message")), "some message"),
        ];
        for (reply, detail) in cases {
            let bench = a_live_shim();
            bench.answers(PLAIN, reply);
            bench.put_on_path("gemini", &[PLAIN, LIVE_SHIM]);
            let result = bench.detector(config("gemini")).detect(None, LIVE).await;
            assert_eq!(result.path.as_deref(), Some(LIVE_SHIM));
            let line = format!(
                "[agent-detect] gemini: \"gemini\" resolved to {PLAIN} but its --version probe failed ({detail}); trying the next match."
            );
            assert_eq!(bench.line(PLAIN), line);
            assert_eq!(bench.asked(), [PLAIN, LIVE_SHIM]);
        }
    }

    #[tokio::test]
    async fn passes_over_another_tool_and_a_file_that_is_gone() {
        let bench = a_live_shim();
        bench.prints(PLAIN, "UNRELATED_TOOL 4.0.0\n");
        bench.put_on_path("gemini", &[r"C:\project\ghost.cmd", PLAIN, LIVE_SHIM]);
        let result = bench.detector(strict("gemini")).detect(None, LIVE).await;
        assert_eq!(*result, found(LIVE_SHIM, "0.37.0"));
        assert_eq!(bench.asked(), [PLAIN, LIVE_SHIM]);
        bench.line("ghost.cmd but the file does not exist on disk; trying the next match.");
        bench.line("its --version output did not match this agent (likely a different tool publishing the same name): \"UNRELATED_TOOL 4.0.0\"; trying the next match.");
    }

    #[tokio::test]
    async fn asks_a_path_listed_twice_only_once() {
        let bench = a_live_shim();
        bench.answers(PLAIN, exit_code(1, ""));
        bench.put_on_path("gemini", &[PLAIN, PLAIN, r"C:\PROJECT\tool.CMD", LIVE_SHIM]);
        bench.detector(config("gemini")).detect(None, LIVE).await;
        assert_eq!(bench.asked(), [PLAIN, LIVE_SHIM]);
    }

    #[tokio::test]
    async fn asks_four_matches_of_a_name_and_counts_no_dead_shim() {
        let bench = a_live_shim();
        let dead: Vec<String> = (0..3)
            .map(|index| dead_shim(&bench, &format!("dead-{index}.cmd")))
            .collect();
        let bad: Vec<String> = (0..6)
            .map(|index| failing(&bench, &index.to_string()))
            .collect();
        let mut paths = Vec::new();
        for index in 0..3 {
            paths.extend([dead[index].clone(), bad[index].clone()]);
        }
        paths.extend_from_slice(&bad[3..]);
        paths.push(LIVE_SHIM.to_owned());
        put(&bench, "gemini", &paths);
        let detector = bench.detector(config("gemini"));
        assert!(!detector.detect(None, LIVE).await.found);
        assert_eq!(bench.asked(), bad[..4]);
        bench
            .line("gemini: 10 found, 4 probed, 3 skipped as dead npm shims, 3 beyond the cap of 4 not tried");
    }

    #[tokio::test]
    async fn gives_each_name_its_own_four() {
        let bench = a_live_shim();
        let bad: Vec<String> = (0..5)
            .map(|index| failing(&bench, &index.to_string()))
            .collect();
        put(&bench, "gemini", &bad[..4]);
        let dead = dead_shim(&bench, "dead.cmd");
        let of_alias = [dead, bad[4].clone(), LIVE_SHIM.to_owned()];
        put(&bench, "gemini-cli", &of_alias);
        let config = AgentDetectorConfig {
            binary_aliases: vec!["gemini-cli".to_owned(), "never-asked".to_owned()],
            ..config("gemini")
        };
        let result = bench.detector(config).detect(None, LIVE).await;
        assert_eq!(*result, found(LIVE_SHIM, "0.37.0"));
        let mut asked = bad;
        asked.push(LIVE_SHIM.to_owned());
        assert_eq!(bench.asked(), asked);
        assert_eq!(bench.script().names_asked, ["gemini", "gemini-cli"]);
        assert!(bench.line("dead.cmd").contains("\"gemini-cli\" matched"));
    }

    #[tokio::test]
    async fn asks_a_large_file_that_looks_like_a_dead_shim() {
        let bench = a_live_shim();
        let large = r"C:\large\gemini.cmd";
        bench.write(
            large,
            &format!("{}REM {}\r\n", cmd_shim(), "x".repeat(70_000)),
        );
        bench.answers(large, exit_code(1, ""));
        bench.put_on_path("gemini", &[large, LIVE_SHIM]);
        bench.detector(config("gemini")).detect(None, LIVE).await;
        assert_eq!(bench.asked(), [large, LIVE_SHIM]);
        assert!(bench.line(large).contains("its --version probe failed"));
    }

    #[tokio::test]
    async fn asks_a_slow_cli_once_more_with_more_time() {
        let launch = VersionLaunch {
            file: r"C:\Tools\cli.exe".to_owned(),
            env: Environment::from([("SOME_MODE".to_owned(), "1".to_owned())]),
        };
        let find: FindVersionLaunch = Arc::new(move |_| Some(launch.clone()));
        let with_launch = AgentDetectorConfig {
            version_args: Some(vec!["dump-debug-info".to_owned()]),
            version_launch: Some(find),
            ..config("gemini")
        };
        for config in [config("gemini"), with_launch] {
            let has_launch = config.version_launch.is_some();
            let bench = a_live_shim();
            bench
                .script()
                .next
                .extend([timed_out(), printed("1.18.31\n", "")]);
            bench.put_on_path("gemini", &[PLAIN]);
            let result = bench.detector(config).detect(None, LIVE).await;
            assert_eq!(*result, found(PLAIN, "1.18.31"));
            let asked = bench.script().asked.clone();
            let [first, second] = asked.as_slice() else {
                panic!("{asked:?}");
            };
            assert_eq!(first.options.timeout, Some(Duration::from_secs(5)));
            assert_eq!(second.options.timeout, Some(Duration::from_secs(15)));
            assert_eq!(first.command, second.command);
            if has_launch {
                let command = ExecCommand::File {
                    file: r"C:\Tools\cli.exe".to_owned(),
                    args: vec!["dump-debug-info".to_owned()],
                };
                assert_eq!(first.command, command);
                let mode = |request: &HostExecRequest| {
                    request.options.env.as_ref()?.get("SOME_MODE").cloned()
                };
                assert_eq!(
                    (mode(first), mode(second)),
                    (Some("1".to_owned()), Some("1".to_owned()))
                );
            }
        }
    }

    #[tokio::test]
    async fn says_that_a_cli_took_too_long_twice() {
        let bench = a_live_shim();
        bench.answers(PLAIN, timed_out());
        bench.put_on_path("gemini", &[PLAIN]);
        bench.detector(config("gemini")).detect(None, LIVE).await;
        assert_eq!(bench.asked(), [PLAIN, PLAIN]);
        bench.line("its --version probe failed (timed out (SIGTERM))");
    }

    #[tokio::test]
    async fn asks_the_cli_itself_when_it_has_no_other_program() {
        let bench = a_live_shim();
        bench.prints(PLAIN, "3.1.4");
        bench.put_on_path("gemini", &[PLAIN]);
        let config = AgentDetectorConfig {
            version_args: Some(vec!["-V".to_owned()]),
            version_launch: Some(Arc::new(|_| None)),
            ..config("gemini")
        };
        bench.detector(config).detect(None, LIVE).await;
        let line = format!("\"{PLAIN}\" -V");
        assert_eq!(bench.script().asked[0].command, ExecCommand::Line(line));
    }
}

mod places {
    use super::*;

    const FIRST: &str = "/opt/homebrew/bin/testcli";
    const SECOND: &str = "/usr/local/bin/testcli";

    fn with_known_places() -> AgentDetectorConfig {
        AgentDetectorConfig {
            fallback_paths: vec![FIRST.to_owned(), SECOND.to_owned()],
            ..strict("testcli")
        }
    }

    #[tokio::test]
    async fn looks_in_the_known_places_in_order() {
        let cases = [
            (Some("2.0.1"), None, Some((FIRST, "2.0.1"))),
            (None, Some("1.5.0"), Some((SECOND, "1.5.0"))),
            (Some(""), Some("3.0.0"), Some((SECOND, "3.0.0"))),
            (Some("INVALID"), Some("2.0.0"), Some((SECOND, "2.0.0"))),
            (Some(""), Some(""), None),
            (None, None, None),
        ];
        for (first, second, expected) in cases {
            let bench = Bench::new(Platform::Linux);
            for (path, version) in [(FIRST, first), (SECOND, second)] {
                if let Some(version) = version {
                    bench.write(path, "a CLI");
                    bench.prints(path, version);
                }
            }
            let result = bench.detector(with_known_places()).detect(None, LIVE).await;
            let expected = expected.map(|(path, version)| found(path, version));
            assert_eq!(*result, expected.unwrap_or_default());
        }
    }

    #[tokio::test]
    async fn looks_nowhere_else_for_a_configured_path() {
        let cases = [
            (Some(printed("9.9.9", "")), Ok("9.9.9")),
            (Some(printed("", "9.9.9")), Ok("9.9.9")),
            (None, Err("the file does not exist on disk")),
            (
                Some(printed("UNRELATED_TOOL 4.0.0\nmore", "")),
                Err("UNRELATED_TOOL 4.0.0"),
            ),
        ];
        for (reply, expected) in cases {
            let bench = Bench::new(Platform::Linux);
            bench.write(FIRST, "a CLI");
            if let Some(reply) = reply {
                bench.write(CLI, "a CLI");
                bench.answers(CLI, reply);
            }
            let result = bench
                .detector(with_known_places())
                .detect(Some(CLI), LIVE)
                .await;
            match expected {
                Ok(version) => assert_eq!(*result, found(CLI, version)),
                Err(detail) => {
                    assert_eq!(*result, not_found(CLI, detail));
                    let line = format!(
                        "[agent-detect] testcli: override {CLI} did not produce a version ({detail})"
                    );
                    assert_eq!(bench.line(CLI), line);
                }
            }
            assert!(!bench.asked().contains(&FIRST.to_owned()));
        }
    }
}

mod kept_answers {
    use super::*;

    /// The CLI on `PATH`, in a known place and in Settings.
    fn ways() -> [(AgentDetectorConfig, Option<&'static str>, bool); 3] {
        let known_place = AgentDetectorConfig {
            fallback_paths: vec![CLI.to_owned()],
            ..strict("testcli")
        };
        [
            (strict("testcli"), None, true),
            (known_place, None, false),
            (strict("testcli"), Some(CLI), false),
        ]
    }

    #[tokio::test]
    async fn asks_again_after_a_failure_that_says_nothing_about_the_install() {
        let mut unanswered = vec![vec![printed("", "")]];
        for error in host_errors() {
            unanswered.push(vec![Err(error.clone())]);
            unanswered.push(vec![timed_out(), Err(error)]);
        }
        for replies in unanswered {
            for (config, path, is_on_path) in ways() {
                let bench = a_cli();
                if is_on_path {
                    bench.put_on_path("testcli", &[CLI]);
                }
                let times = replies.len();
                bench.script().next.extend(replies.clone());
                let detector = bench.detector(config);
                let first = detector.detect(path, LIVE).await;
                assert!(!first.found);
                assert_eq!(first.detection_error.is_some(), path.is_some());
                bench.line("A probe failed for a reason that says nothing about the install, so this result is not kept and the next detection probes again.");
                assert_eq!(*detector.detect(path, LIVE).await, found(CLI, "1.2.3"));
                assert_eq!(bench.times_asked(), times + 1);
            }
        }
    }

    #[tokio::test]
    async fn keeps_a_not_found_the_cli_caused() {
        let another_tool = vec![printed("UNRELATED_TOOL 4.0.0", "")];
        let broken = vec![exit_code(1, "Error: Cannot find module")];
        let slow_and_broken = vec![timed_out(), exit_code(1, "Error: Cannot find module")];
        for replies in [another_tool, broken, slow_and_broken] {
            for (config, path, is_on_path) in ways() {
                let bench = a_cli();
                if is_on_path {
                    bench.put_on_path("testcli", &[CLI]);
                }
                let times = replies.len();
                bench.script().next.extend(replies.clone());
                let detector = bench.detector(config);
                let first = detector.detect(path, LIVE).await;
                assert!(!first.found);
                assert!(Arc::ptr_eq(&first, &detector.detect(path, LIVE).await));
                assert_eq!(bench.times_asked(), times);
            }
        }
    }

    const PROJECT_A: &str = "/opt/project-a/testcli";
    const PROJECT_B: &str = "/opt/project-b/testcli";

    fn three_clis() -> Bench {
        let bench = a_cli();
        bench.put_on_path("testcli", &[CLI]);
        for (path, version) in [(PROJECT_A, "2.0"), (PROJECT_B, "3.0")] {
            bench.write(path, "a CLI");
            bench.prints(path, version);
        }
        bench
    }

    #[tokio::test]
    async fn keeps_an_answer_for_each_configured_path() {
        let bench = three_clis();
        let detector = bench.testcli();
        assert_eq!(detector.cached_path(), None);
        for _ in 0..2 {
            assert_eq!(
                *detector.detect(Some(PROJECT_A), LIVE).await,
                found(PROJECT_A, "2.0")
            );
            assert_eq!(
                *detector.detect(Some(PROJECT_B), LIVE).await,
                found(PROJECT_B, "3.0")
            );
        }
        assert_eq!(bench.asked(), [PROJECT_A, PROJECT_B]);
        let version = |path| detector.cached_version(path);
        assert_eq!(version(Some(PROJECT_A)).as_deref(), Some("2.0"));
        assert_eq!(
            version(Some("/opt/project-a/testcli.ps1")).as_deref(),
            Some("3.0")
        );
        assert_eq!(version(None).as_deref(), Some("3.0"));
        assert_eq!(detector.cached_path().as_deref(), Some(PROJECT_B));
        assert_eq!(detector.live_found_paths(), [PROJECT_A, PROJECT_B]);
        assert_eq!(*detector.detect(Some(""), LIVE).await, found(CLI, "1.2.3"));

        detector.invalidate_cache();
        assert_eq!((version(None), detector.cached_path()), (None, None));
        detector.detect(Some(PROJECT_A), LIVE).await;
        assert_eq!(bench.times_asked(), 4);
    }

    #[tokio::test]
    async fn shares_a_detection_only_between_callers_of_one_path() {
        let bench = three_clis();
        let detector = bench.testcli();
        let (first, second, other) = tokio::join!(
            detector.detect(Some(PROJECT_A), LIVE),
            detector.detect(Some(PROJECT_A), LIVE),
            detector.detect(Some(PROJECT_B), LIVE),
        );
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(other.path.as_deref(), Some(PROJECT_B));
        assert_eq!(bench.times_asked(), 2);
    }

    #[tokio::test]
    async fn keeps_only_what_was_found_after_an_invalidation() {
        let bench = three_clis();
        let detector = bench.testcli();
        let release = bench.hold();
        let at_startup = start(&detector, None);
        bench.until_asked(1).await;
        detector.invalidate_cache();
        detector.detect(Some(PROJECT_A), LIVE).await;
        release.send("9.9".to_owned()).unwrap();
        assert_eq!(*at_startup.await.unwrap(), found(CLI, "9.9"));
        assert_eq!(detector.cached_version(None).as_deref(), Some("2.0"));
    }
}

mod remembered {
    use super::*;

    const STORE: &str = "/config/agent-probe-cache.json";

    /// The app of the next launch, on the same disk.
    async fn relaunch(before: Bench) -> Bench {
        before.services.store.flush().await;
        let files = before.files.left();
        let script = std::mem::take(&mut *before.script());
        // Its log lines end here, before the next one's start.
        drop(before);
        let next = Bench::new(Platform::Linux);
        for (path, contents) in files {
            next.write(&path, &contents);
        }
        next.services.store.enable(STORE);
        next.script().by_path = script.by_path;
        next.script().on_path = script.on_path;
        next
    }

    async fn after_a_launch() -> Bench {
        let bench = a_cli();
        bench.put_on_path("testcli", &[CLI]);
        bench.services.store.enable(STORE);
        bench.detector(strict("testcli")).detect(None, LIVE).await;
        bench
            .detector(strict("testcli"))
            .detect(Some(CLI), LIVE)
            .await;
        relaunch(bench).await
    }

    fn remembered(path: &str, version: &str) -> AgentInfo {
        AgentInfo {
            remembered: true,
            ..found(path, version)
        }
    }

    #[tokio::test]
    async fn answers_a_list_from_the_last_launch_and_a_start_for_real() {
        let bench = after_a_launch().await;
        let started = Arc::new(Mutex::new(0));
        let heard = Arc::clone(&started);
        let listener: FirstLiveDetectionListener = Arc::new(move || *lock(&heard) += 1);
        bench
            .services
            .set_first_live_detection_listener(Some(listener));
        let detector = bench.detector(strict("testcli"));
        assert_eq!(*detector.detect(None, LIST).await, remembered(CLI, "1.2.3"));
        assert_eq!(
            *detector.detect(Some(CLI), LIST).await,
            remembered(CLI, "1.2.3")
        );
        bench.line("found via PATH at /bin/testcli (1.2.3, remembered from an earlier launch)");
        assert_eq!((bench.times_asked(), *lock(&started)), (0, 0));
        assert_eq!(detector.cached_version(Some(CLI)), None);
        assert!(detector.live_found_paths().is_empty());

        bench.prints(CLI, "2.0.0");
        let live = detector.detect(None, LIVE).await;
        assert_eq!(*live, found(CLI, "2.0.0"));
        for options in [LIVE, LIST] {
            assert!(Arc::ptr_eq(&live, &detector.detect(None, options).await));
        }
        assert_eq!((bench.times_asked(), *lock(&started)), (1, 1));
        assert_eq!(detector.live_found_paths(), [CLI]);
        // Nothing had shown this one from memory.
        bench.detector(strict("testcli")).detect(None, LIVE).await;
        assert_eq!(*lock(&started), 1);
    }

    #[tokio::test]
    async fn a_first_start_takes_the_look_ahead_and_nobody_heard_of_it() {
        let bench = after_a_launch().await;
        let started = Arc::new(Mutex::new(0));
        let heard = Arc::clone(&started);
        let listener: FirstLiveDetectionListener = Arc::new(move || *lock(&heard) += 1);
        bench
            .services
            .set_first_live_detection_listener(Some(listener));
        bench.prints(CLI, "2.0.0");
        let detector = bench.detector(strict("testcli"));
        assert_eq!(*detector.detect(None, LIST).await, remembered(CLI, "1.2.3"));

        for _ in 0..2 {
            assert_eq!(*detector.detect(None, AHEAD).await, AgentInfo::default());
        }
        assert_eq!((bench.times_asked(), *lock(&started)), (1, 0));
        assert!(detector.live_found_paths().is_empty());
        assert_eq!(*detector.detect(None, LIST).await, remembered(CLI, "1.2.3"));

        assert_eq!(*detector.detect(None, LIVE).await, found(CLI, "2.0.0"));
        assert_eq!((bench.times_asked(), *lock(&started)), (1, 1));
        assert_eq!(detector.live_found_paths(), [CLI]);
        detector.detect(None, AHEAD).await;
        assert_eq!(bench.times_asked(), 1);
    }

    #[tokio::test]
    async fn a_first_start_waits_for_a_look_ahead_that_still_runs() {
        let bench = after_a_launch().await;
        let detector = bench.detector(strict("testcli"));
        let release = bench.hold();
        let own = detector.clone();
        let ahead = tokio::spawn(async move { own.detect(None, AHEAD).await });
        bench.until_asked(1).await;
        let first = start(&detector, None);
        assert!(still_waits(&first).await);
        release.send("2.0.0".to_owned()).unwrap();
        assert_eq!(*first.await.unwrap(), found(CLI, "2.0.0"));
        ahead.await.unwrap();
        assert_eq!(bench.times_asked(), 1);
    }

    #[tokio::test]
    async fn a_first_start_asks_again_what_a_look_ahead_cannot_say() {
        // The CLI is another one by now.
        let bench = after_a_launch().await;
        let detector = bench.detector(strict("testcli"));
        detector.detect(None, AHEAD).await;
        bench.write(CLI, "a new build of the CLI");
        bench.prints(CLI, "1.3.0");
        assert_eq!(*detector.detect(None, LIVE).await, found(CLI, "1.3.0"));
        assert_eq!(bench.times_asked(), 2);

        // It did not answer as it should.
        let bench = after_a_launch().await;
        let detector = bench.detector(strict("testcli"));
        bench.prints(CLI, "still installing");
        detector.detect(None, AHEAD).await;
        bench.prints(CLI, "1.3.0");
        assert_eq!(*detector.detect(None, LIVE).await, found(CLI, "1.3.0"));

        // Somebody asked for everything anew.
        let bench = after_a_launch().await;
        let detector = bench.detector(strict("testcli"));
        detector.detect(None, AHEAD).await;
        detector.invalidate_cache();
        detector.detect(None, LIVE).await;
        assert_eq!(bench.times_asked(), 2);
    }

    #[tokio::test]
    async fn a_first_start_takes_no_cli_the_look_ahead_did_not_find() {
        const FIRST: &str = "/first/testcli";
        let bench = a_cli();
        bench.write(FIRST, "echo 0.9.0");
        bench.prints(FIRST, "0.9.0");
        bench.put_on_path("testcli", &[FIRST, CLI]);
        bench.services.store.enable(STORE);
        bench.detector(strict("testcli")).detect(None, LIVE).await;
        // The first one is broken since, and the store still has its version.
        let bench = relaunch(bench).await;
        bench.answers(FIRST, exit_code(1, ""));
        let detector = bench.detector(strict("testcli"));
        detector.detect(None, AHEAD).await;
        assert_eq!(*detector.detect(None, LIVE).await, found(CLI, "1.2.3"));
    }

    /// The original has no answer to remember there, so its list asks the CLI and knows it as one in use.
    #[tokio::test]
    async fn a_list_after_a_look_ahead_remembers_only_an_earlier_launch() {
        const OTHER: &str = "/first/testcli";
        let bench = a_cli();
        bench.services.store.enable(STORE);
        bench.write(OTHER, "another vendor");
        bench.prints(OTHER, "usage: some other tool");
        bench.put_on_path("testcli", &[OTHER, CLI]);
        let detector = bench.detector(strict("testcli"));
        detector.detect(None, AHEAD).await;
        assert_eq!(*detector.detect(None, LIST).await, found(CLI, "1.2.3"));
        assert_eq!(detector.live_found_paths(), [CLI]);
        assert_eq!(bench.times_asked(), 2);

        // The same after an update.
        let bench = after_a_launch().await;
        bench.write(CLI, "a new build of the CLI");
        bench.prints(CLI, "1.3.0");
        let detector = bench.detector(strict("testcli"));
        detector.detect(None, AHEAD).await;
        assert_eq!(*detector.detect(None, LIST).await, found(CLI, "1.3.0"));
        assert_eq!(bench.times_asked(), 1);
    }

    #[tokio::test]
    async fn looks_ahead_only_where_the_answer_can_be_kept() {
        let bench = a_cli();
        let detector = bench.testcli();
        detector.detect(Some(CLI), AHEAD).await;
        assert_eq!(bench.times_asked(), 0);
        let bench = Bench::new(Platform::Windows);
        bench
            .services
            .store
            .enable(r"C:\config\agent-probe-cache.json");
        let mut config = strict("testcli");
        config.supports_wsl_cli = true;
        let in_a_distro = r"\\wsl.localhost\Ubuntu\home\dev\bin\testcli";
        bench
            .detector(config)
            .detect(Some(in_a_distro), AHEAD)
            .await;
        assert_eq!(
            (bench.times_asked(), bench.script().distro_reads.len()),
            (0, 0)
        );
    }

    #[tokio::test]
    async fn gives_a_list_the_live_answer_that_came_first() {
        let bench = after_a_launch().await;
        let detector = bench.detector(strict("testcli"));
        let (release, held) = oneshot::channel();
        bench.script().held_lookup = Some(held);
        let own = detector.clone();
        let listed = tokio::spawn(async move { own.detect(None, LIST).await });
        while bench.script().names_asked.is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let live = detector.detect(None, LIVE).await;
        release.send(()).unwrap();
        assert!(Arc::ptr_eq(&live, &listed.await.unwrap()));
        assert!(Arc::ptr_eq(&live, &detector.detect(None, LIST).await));
        assert_eq!(bench.times_asked(), 1);
    }

    #[tokio::test]
    async fn asks_a_file_that_changed_since() {
        let bench = after_a_launch().await;
        bench.write(CLI, "a new build of the CLI");
        bench.prints(CLI, "1.3.0");
        let detector = bench.detector(strict("testcli"));
        assert_eq!(*detector.detect(None, LIST).await, found(CLI, "1.3.0"));
        assert_eq!(detector.cached_version(Some(CLI)).as_deref(), Some("1.3.0"));
        assert_eq!(bench.times_asked(), 1);
    }

    #[tokio::test]
    async fn walks_past_a_file_it_remembers_as_another_tool() {
        const OTHER: &str = "/first/testcli";
        let bench = a_cli();
        bench.services.store.enable(STORE);
        bench.write(OTHER, "another vendor");
        bench.prints(OTHER, "usage: some other tool");
        bench.put_on_path("testcli", &[OTHER, CLI]);
        bench.detector(strict("testcli")).detect(None, LIVE).await;
        assert_eq!(bench.times_asked(), 2);
        let bench = relaunch(bench).await;
        let result = bench.detector(strict("testcli")).detect(None, LIST).await;
        assert_eq!(*result, remembered(CLI, "1.2.3"));
        assert_eq!(bench.times_asked(), 0);
    }

    #[tokio::test]
    async fn remembers_no_failure_that_says_nothing_about_the_install() {
        let bench = a_cli();
        bench.services.store.enable(STORE);
        bench.prints(CLI, "");
        bench
            .detector(strict("testcli"))
            .detect(Some(CLI), LIVE)
            .await;
        let bench = relaunch(bench).await;
        bench.prints(CLI, "1.0.0");
        let result = bench
            .detector(strict("testcli"))
            .detect(Some(CLI), LIST)
            .await;
        assert_eq!(*result, found(CLI, "1.0.0"));
    }

    #[tokio::test]
    async fn detects_for_real_where_the_store_is_off() {
        let bench = a_cli();
        let detector = bench.testcli();
        assert_eq!(*detector.detect(Some(CLI), LIST).await, found(CLI, "1.2.3"));
        assert_eq!(detector.cached_version(Some(CLI)).as_deref(), Some("1.2.3"));
    }

    #[tokio::test]
    async fn gives_two_lists_at_once_one_answer_from_the_last_launch() {
        let bench = after_a_launch().await;
        let detector = bench.detector(strict("testcli"));
        let (first, second) =
            tokio::join!(detector.detect(None, LIST), detector.detect(None, LIST),);
        assert_eq!(*first, remembered(CLI, "1.2.3"));
        assert!(Arc::ptr_eq(&first, &second));
    }

    /// What was asked of the program before an update is not the answer of the program after it.
    #[tokio::test]
    async fn keeps_no_answer_of_a_cli_that_changed_while_it_was_asked() {
        let bench = a_cli();
        bench.put_on_path("testcli", &[CLI]);
        bench.services.store.enable(STORE);
        let release = bench.hold();
        let detector = bench.detector(strict("testcli"));
        let detection = start(&detector, None);
        bench.until_asked(1).await;
        bench.write(CLI, "echo 1.2.4 from the update");
        release.send("1.2.3".to_owned()).unwrap();
        assert_eq!(*detection.await.unwrap(), found(CLI, "1.2.3"));
        let next = relaunch(bench).await;
        next.detector(strict("testcli")).detect(None, LIST).await;
        assert_eq!(next.times_asked(), 1);
    }

    /// Without the file that would be asked there is nothing to tell a later change by.
    #[tokio::test]
    async fn keeps_no_answer_of_a_cli_whose_launch_file_cannot_be_read() {
        const LAUNCH: &str = "/lib/testcli.js";
        let with_launch = || AgentDetectorConfig {
            version_launch: Some(Arc::new(|_| {
                Some(VersionLaunch {
                    file: LAUNCH.to_owned(),
                    ..VersionLaunch::default()
                })
            })),
            ..strict("testcli")
        };
        let bench = a_cli();
        bench.prints(LAUNCH, "1.2.3");
        bench.put_on_path("testcli", &[CLI]);
        bench.services.store.enable(STORE);
        bench.detector(with_launch()).detect(None, LIVE).await;
        let next = relaunch(bench).await;
        next.detector(with_launch()).detect(None, LIST).await;
        assert_eq!(next.times_asked(), 1);
    }
}

mod wsl {
    use super::*;
    use kangentic_shared_types::{StoredWslCliTarget, StoredWslCliTargetKind};

    const PATH: &str = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\claude";

    fn in_distro(info: AgentInfo) -> AgentInfo {
        AgentInfo {
            cli_target: Some(StoredCliTarget::StoredWslCliTarget(StoredWslCliTarget {
                kind: StoredWslCliTargetKind::Wsl,
                distro: "Ubuntu".to_owned(),
                home_linux: None,
                home_unc: None,
                unc_root: None,
                env: None,
                linux_cli_path: None,
            })),
            ..info
        }
    }

    fn claude() -> AgentDetectorConfig {
        AgentDetectorConfig {
            supports_wsl_cli: true,
            version_launch: Some(Arc::new(|path| panic!("asked for the launch of {path}"))),
            ..strict("claude")
        }
    }

    fn next(bench: &Bench, replies: impl IntoIterator<Item = Reply>) {
        bench.script().next.extend(replies);
    }

    #[tokio::test]
    async fn asks_the_cli_in_its_distro_and_keeps_the_answer() {
        let dump = AgentDetectorConfig {
            version_args: Some(vec!["dump-debug-info".to_owned()]),
            ..claude()
        };
        for (config, args) in [(claude(), "--version"), (dump, "dump-debug-info")] {
            let bench = Bench::new(Platform::Windows);
            next(&bench, [printed("2.1.311\n", "")]);
            let detector = bench.detector(config);
            detector.on_cli_replaced(Some(Arc::new(|path| panic!("{path} was not replaced"))));
            let first = detector.detect(Some(PATH), LIVE).await;
            assert_eq!(*first, in_distro(found(PATH, "2.1.311")));
            let asked = bench.script().asked.clone();
            let ExecCommand::File {
                file,
                args: asked_args,
            } = &asked[0].command
            else {
                panic!("{asked:?}");
            };
            assert!(file.to_lowercase().ends_with("wsl.exe"));
            let path = "PATH=/node/bin:/usr/bin";
            let program = "/home/dev/.local/bin/claude";
            assert_eq!(
                *asked_args,
                ["-d", "Ubuntu", "-e", "env", path, program, args]
            );
            assert_eq!(asked[0].options.timeout, Some(Duration::from_secs(30)));
            let env = asked[0].options.env.as_ref().unwrap();
            assert_eq!(env.get("WSL_UTF8").map(String::as_str), Some("1"));
            assert!(Arc::ptr_eq(
                &first,
                &detector.detect(Some(PATH), LIVE).await
            ));
            assert_eq!(
                detector.cached_version(Some(PATH)).as_deref(),
                Some("2.1.311")
            );
            assert_eq!(bench.times_asked(), 1);
            bench.line("[agent-detect] claude: found in WSL Ubuntu at /home/dev/.local/bin/claude (2.1.311)");
        }
    }

    #[tokio::test]
    async fn reads_a_distro_again_that_could_not_be_read() {
        let bench = Bench::new(Platform::Windows);
        let message = "There is no distribution with the supplied name.";
        let error = ExecError::Other(message.to_owned());
        bench.script().distro_errors.push_back(error);
        let detector = bench.detector(claude());
        let first = detector.detect(Some(PATH), LIVE).await;
        assert_eq!(*first, in_distro(not_found(PATH, message)));
        assert_eq!(bench.times_asked(), 0);
        assert_eq!(detector.cached_version(Some(PATH)), None);
        next(&bench, [printed("2.1.311\n", "")]);
        let second = detector.detect(Some(PATH), LIVE).await;
        assert_eq!(*second, in_distro(found(PATH, "2.1.311")));
        assert!(!bench.script().distro_reads.is_empty());
    }

    #[tokio::test]
    async fn keeps_a_not_found_the_cli_caused() {
        let no_node = "/usr/bin/env: 'node': No such file or directory";
        let usage = "Usage: claude [options]\r\nRun claude --help\r\n";
        let cases = [
            (exit_code(127, &format!("{no_node}\n")), no_node),
            (printed(usage, ""), "Usage: claude [options]"),
            (
                printed("", "error: unknown option\nsecond line\n"),
                "error: unknown option",
            ),
        ];
        for (reply, detail) in cases {
            let bench = Bench::new(Platform::Windows);
            next(&bench, [reply]);
            let detector = bench.detector(claude());
            let first = detector.detect(Some(PATH), LIVE).await;
            assert_eq!(*first, in_distro(not_found(PATH, detail)));
            assert!(Arc::ptr_eq(
                &first,
                &detector.detect(Some(PATH), LIVE).await
            ));
            assert_eq!(bench.times_asked(), 1);
        }
    }

    #[tokio::test]
    async fn asks_a_distro_again_after_a_failure_that_says_nothing_about_the_install() {
        let [host_timeout, host_exit] = host_errors();
        for reply in [printed("  \n", ""), Err(host_timeout), Err(host_exit)] {
            let is_empty = reply.is_ok();
            let bench = Bench::new(Platform::Windows);
            next(&bench, [reply, printed("", "2.1.311\n")]);
            let detector = bench.detector(claude());
            let first = detector.detect(Some(PATH), LIVE).await;
            assert!(!first.found && first.cli_target.is_some());
            assert_eq!(
                first.detection_error.as_deref() == Some("empty output"),
                is_empty
            );
            let second = detector.detect(Some(PATH), LIVE).await;
            assert_eq!(*second, in_distro(found(PATH, "2.1.311")));
        }
    }

    #[tokio::test]
    async fn answers_a_list_from_an_earlier_answer_without_the_distro() {
        for version in ["2.1.311", "Usage: claude"] {
            let bench = Bench::new(Platform::Windows);
            bench
                .services
                .store
                .enable(r"C:\config\agent-probe-cache.json");
            next(&bench, [printed(version, "")]);
            bench.detector(claude()).detect(Some(PATH), LIVE).await;
            let listed = bench.detector(claude()).detect(Some(PATH), LIST).await;
            let expected = if version == "2.1.311" {
                found(PATH, version)
            } else {
                not_found(PATH, version)
            };
            let expected = AgentInfo {
                remembered: true,
                ..in_distro(expected)
            };
            assert_eq!(*listed, expected);
            assert_eq!(bench.times_asked(), 1);
        }
    }

    #[tokio::test]
    async fn asks_nothing_for_an_agent_that_does_not_run_from_wsl() {
        let bench = Bench::new(Platform::Windows);
        let result = bench
            .detector(strict("claude"))
            .detect(Some(PATH), LIVE)
            .await;
        let expected = AgentInfo {
            path: Some(PATH.to_owned()),
            unsupported_target: true,
            ..AgentInfo::default()
        };
        assert_eq!(*result, in_distro(expected));
        assert_eq!(bench.times_asked(), 0);
        assert!(bench.script().distro_reads.is_empty());
    }

    #[tokio::test]
    async fn takes_the_path_as_any_other_off_windows() {
        let bench = Bench::new(Platform::Linux);
        let result = bench.detector(claude()).detect(Some(PATH), LIVE).await;
        assert_eq!(*result, not_found(PATH, "the file does not exist on disk"));
    }
}
