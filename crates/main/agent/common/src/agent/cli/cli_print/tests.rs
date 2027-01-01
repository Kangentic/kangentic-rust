//! The recordings, and the cases of `run-cli-print-summarize.test.ts`, with a fake process for each CLI.

use super::*;
use crate::agent::cli::cli_target::{CliPlace, WslCliPlace};
use crate::agent::fake_wsl::{TestTags, wsl_distros_with};
use crate::agent::prompt::auto_name::{clean_summarize_output, run_cli_print_summarize};
use crate::agent::wsl_distro::{NetworkingMode, WslDistroFacts};
use crate::files::MemoryFiles;
use crate::process::fake::{Asked, FakeChild, FakeProcesses};
use crate::process::{Signal, SignalTarget};
use crate::shared::child_env::Environment;
use indexmap::IndexMap;
use kangentic_port_fixtures::{Case, load};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

fn cases(name: &str) -> impl Iterator<Item = Case> {
    load(env!("CARGO_MANIFEST_DIR"), name).into_iter()
}

#[test]
fn reads_and_quotes_as_the_original() {
    for case in cases("quote-for-cmd-shell") {
        case.assert_returns(&quote_for_cmd_shell(&case.argument::<String>(0)));
    }
    for case in cases("stderr-excerpt") {
        case.assert_returns(&stderr_excerpt(&case.argument::<String>(0)));
    }
    for case in cases("parse-json-line") {
        case.assert_returns(&parse_json_line(&case.argument::<String>(0)));
    }
    for case in cases("pick-string-field") {
        case.assert_returns(&pick_string_field(
            &case.argument(0),
            &case.argument::<String>(1),
        ));
    }
    for platform in [Platform::Windows, Platform::Linux] {
        for case in cases(&format!("cli-runs-through-shell-{platform}")) {
            case.assert_returns(&cli_runs_through_shell(
                &case.argument::<String>(0),
                platform,
            ));
        }
    }
}

pub(crate) fn facts() -> WslDistroFacts {
    WslDistroFacts {
        distro: "Ubuntu".to_owned(),
        home_linux: "/home/dev".to_owned(),
        home_unc: r"\\wsl.localhost\Ubuntu\home\dev".to_owned(),
        unc_root: r"\\wsl.localhost\Ubuntu".to_owned(),
        interactive_path: "/usr/bin".to_owned(),
        env: IndexMap::new(),
        networking_mode: NetworkingMode::Nat,
    }
}

/// CLI runs on processes and a disk that only a test has.
pub(crate) struct Bench {
    pub processes: Arc<FakeProcesses>,
    pub files: Arc<MemoryFiles>,
    pub off_main: Arc<OffMain>,
    pub runs: Arc<CliRuns>,
}

impl Bench {
    pub fn on(platform: Platform) -> Self {
        let processes = Arc::new(FakeProcesses::default());
        let off_main = Arc::new(OffMain::new(processes.clone(), platform, None));
        let environment = Environment::from_iter([
            ("PATH".to_owned(), "/usr/bin".to_owned()),
            (
                "CHROME_CRASHPAD_PIPE_NAME".to_owned(),
                r"\\.\pipe\x".to_owned(),
            ),
        ]);
        let distros = Arc::new(wsl_distros_with(facts()));
        let targets = CliTargets::new(Arc::clone(&off_main), distros, Arc::new(TestTags), platform)
            .with_environment(Arc::new(move || environment.clone()));
        let files = Arc::new(MemoryFiles::new(&BTreeMap::from([(
            "/run/a".to_owned(),
            String::new(),
        )])));
        let runs = CliRuns::new(
            Arc::clone(&off_main),
            Arc::new(targets),
            files.clone(),
            platform,
        );
        Self {
            processes,
            files,
            off_main,
            runs: Arc::new(runs),
        }
    }

    /// A run asked for a title, and its process.
    async fn summarize(&self, options: RunCliPrintOptions) -> (Run, Arc<FakeChild>) {
        let answer = tokio::spawn(run_cli_print_summarize(&self.runs, options));
        settle().await;
        (answer, self.processes.last())
    }
}

type Run = tokio::task::JoinHandle<Result<String, CliPrintError>>;

/// Lets everything that can go on do so, without time passing.
pub(crate) async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

async fn message(run: Run) -> String {
    run.await.unwrap().unwrap_err().to_string()
}

fn start(cli_path: &str) -> CliStart {
    CliStart {
        cli_path: cli_path.to_owned(),
        cwd: "/run".to_owned(),
        ..CliStart::default()
    }
}

fn options() -> RunCliPrintOptions {
    RunCliPrintOptions {
        start: start("/usr/bin/fake"),
        prompt: "a prompt".to_owned(),
        ..RunCliPrintOptions::default()
    }
}

fn terminated(pid: u32) -> (SignalTarget, Option<Signal>) {
    (SignalTarget::Group(pid), Some(Signal::Terminate))
}

#[tokio::test(start_paused = true)]
async fn gives_the_prompt_on_stdin_and_answers_with_the_title() {
    let bench = Bench::on(Platform::Linux);
    let mut asked = options();
    asked.start.args = vec!["--print".to_owned()];
    asked.start.env = RunVariables::from_iter([("NO_COLOR".to_owned(), Some("1".to_owned()))]);
    let (run, child) = bench.summarize(asked).await;
    assert_eq!(bench.processes.lines(), ["/usr/bin/fake --print"]);
    assert_eq!(
        child.asked(),
        [Asked::Write("a prompt".to_owned()), Asked::EndStdin]
    );
    let options = &child.options;
    assert_eq!(options.env.keys().collect::<Vec<_>>(), ["PATH", "NO_COLOR"]);
    assert!(options.detached && !options.shell && options.windows_hide);
    // It costs tokens, so it ends with the app.
    assert!(!options.outlives_app);
    assert_eq!(options.cwd.as_deref(), Some("/run"));
    child.prints("\"Fix Login Bug.\"\n");
    child.exits(0);
    assert_eq!(run.await.unwrap().unwrap(), "Fix Login Bug");
}

#[tokio::test(start_paused = true)]
async fn stops_a_run_that_prints_too_much_and_keeps_what_came_before() {
    let bench = Bench::on(Platform::Linux);
    let (run, child) = bench.summarize(options()).await;
    child.prints(&"A".repeat(2000));
    for _ in 0..5 {
        child.prints(&"B".repeat(100));
    }
    settle().await;
    assert_eq!(bench.processes.signals(), [terminated(4321)]);
    child.exits(0);
    assert_eq!(run.await.unwrap().unwrap(), "A".repeat(80));

    let (run, child) = bench.summarize(options()).await;
    child.prints(&"Z".repeat(3000));
    child.exits(0);
    assert_eq!(
        message(run).await,
        "the agent terminated before producing output"
    );
}

#[tokio::test(start_paused = true)]
async fn times_out_once_the_stopped_run_has_ended() {
    let bench = Bench::on(Platform::Linux);
    let short = || RunCliPrintOptions {
        timeout: Some(Duration::from_millis(500)),
        ..options()
    };
    let (run, child) = bench.summarize(short()).await;
    child.prints("Half An Answ");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(bench.processes.signals(), [terminated(4321)]);
    assert!(!run.is_finished());
    child.exits(0);
    assert_eq!(message(run).await, "the agent timed out");

    // One that never ends is waited for no longer than this.
    let (run, _child) = bench.summarize(short()).await;
    tokio::time::sleep(Duration::from_millis(3_400)).await;
    assert!(!run.is_finished());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(message(run).await, "the agent timed out");
    let killed = (SignalTarget::Group(4322), Some(Signal::Kill));
    assert_eq!(bench.processes.signals()[1..], [terminated(4322), killed]);
}

#[tokio::test(start_paused = true)]
async fn stops_the_whole_tree_on_windows() {
    let bench = Bench::on(Platform::Windows);
    for cli_path in [r"C:\my tools\fake.cmd", r"C:\tools\fake.exe"] {
        let mut asked = options();
        asked.start = start(cli_path);
        asked.start.args = vec!["100% done".to_owned()];
        asked.output_budget = Some(1);
        let (run, child) = bench.summarize(asked).await;
        assert!(!child.options.detached);
        child.prints("more");
        settle().await;
        assert_eq!(child.asked().len(), 2);
        child.exits(0);
        message(run).await;
    }
    assert_eq!(
        bench.processes.lines(),
        [
            r#""C:\my tools\fake.cmd" "100"^%" done""#,
            "taskkill /pid 4321 /T /F",
            r"C:\tools\fake.exe 100% done",
            "taskkill /pid 4323 /T /F"
        ]
    );
    let shells: Vec<bool> = bench
        .processes
        .started()
        .iter()
        .map(|child| child.options.shell)
        .collect();
    assert_eq!(shells, [true, false, false, false]);
}

#[tokio::test(start_paused = true)]
async fn says_why_there_is_no_answer() {
    let bench = Bench::on(Platform::Linux);
    for (stderr, code, said) in [
        (
            "  fatal: not a git repo  ",
            Some(2),
            "the agent exited 2: fatal: not a git repo",
        ),
        ("   \n  ", Some(3), "the agent exited 3"),
        ("", None, "the agent exited null"),
        ("ignored", Some(0), "the agent produced empty output"),
    ] {
        let (run, child) = bench.summarize(options()).await;
        child.complains(stderr);
        child.tell(ChildEvent::StdinFailed(NodeError {
            message: "write EPIPE".to_owned(),
            code: None,
        }));
        child.tell(ChildEvent::Close(ExitStatus { code, signal: None }));
        assert_eq!(message(run).await, said);
    }
    let (run, child) = bench.summarize(options()).await;
    child.tell(ChildEvent::Failed(NodeError {
        message: "spawn /usr/bin/fake ENOENT".to_owned(),
        code: Some("ENOENT".to_owned()),
    }));
    assert_eq!(message(run).await, "spawn /usr/bin/fake ENOENT");
}

#[tokio::test(start_paused = true)]
async fn hands_the_output_to_the_reader_of_it() {
    let bench = Bench::on(Platform::Linux);
    let reads = |answer: Result<&'static str, &'static str>| RunCliPrintOptions {
        extract_raw: Some(Box::new(move |stdout| {
            assert_eq!(stdout, "raw");
            answer.map(str::to_owned).map_err(Into::into)
        })),
        ..options()
    };
    let (run, child) = bench.summarize(reads(Ok("# Refactor Auth Layer"))).await;
    child.prints("raw");
    child.exits(0);
    assert_eq!(run.await.unwrap().unwrap(), "Refactor Auth Layer");
    let (run, child) = bench
        .summarize(reads(Err("unexpected stream format")))
        .await;
    child.prints("raw");
    child.exits(0);
    assert_eq!(message(run).await, "unexpected stream format");
}

#[tokio::test(start_paused = true)]
async fn streams_whole_characters() {
    let bench = Bench::on(Platform::Linux);
    let chunks = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&chunks);
    let asked = RunCliPrintOptions {
        on_chunk: Some(Box::new(move |text| lock(&heard).push(text.to_owned()))),
        shape: Some(Box::new(str::to_owned)),
        ..options()
    };
    let (run, child) = bench.summarize(asked).await;
    let whole = "Route: caf\u{e9} \u{2192} done";
    for part in [
        &whole.as_bytes()[..11],
        &whole.as_bytes()[11..14],
        &whole.as_bytes()[14..],
    ] {
        child.tell(ChildEvent::Stdout(part.to_vec()));
    }
    child.exits(0);
    assert_eq!(run.await.unwrap().unwrap(), whole);
    assert_eq!(*lock(&chunks), ["Route: caf", "\u{e9} ", "\u{2192} done"]);
}

#[tokio::test(start_paused = true)]
async fn gives_the_prompt_in_a_file_for_as_long_as_the_run_takes() {
    let target = CliTarget::new(
        CliPlace::Wsl(WslCliPlace {
            distro: "Ubuntu".to_owned(),
            facts: facts(),
            linux_cli_path: None,
        }),
        "/home/dev/agent",
    );
    for (platform, cwd, cli_target, line) in [
        (
            Platform::Linux,
            "/run",
            None,
            "/usr/bin/fake --flag --prompt-file /run/kangentic-prompt.md",
        ),
        (
            Platform::Windows,
            r"C:\run",
            Some(target),
            "C:\\Windows\\System32\\wsl.exe -d Ubuntu -e env PATH=/usr/bin /home/dev/agent --flag \
             --prompt-file /mnt/c/run/kangentic-prompt.md",
        ),
    ] {
        let bench = Bench::on(platform);
        bench.files.create_directories(cwd).unwrap();
        let mut asked = options();
        asked.start.cwd = cwd.to_owned();
        asked.start.args = vec!["--flag".to_owned()];
        asked.start.cli_target = cli_target;
        asked.prompt_via = PromptVia::File {
            flag: "--prompt-file".to_owned(),
            directory: None,
        };
        let path = platform.join(&[cwd, PROMPT_FILE_NAME]);
        let answer = tokio::spawn(run_cli_print_summarize(&bench.runs, asked));
        // The file is written on another thread.
        while bench.processes.started().is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let child = bench.processes.last();
        assert_eq!(bench.processes.lines(), [line]);
        assert_eq!(bench.files.read_text(&path).unwrap(), "a prompt");
        assert_eq!(child.asked(), [Asked::EndStdin]);
        child.prints("Title");
        child.exits(0);
        assert_eq!(answer.await.unwrap().unwrap(), "Title");
        assert!(!bench.files.exists(&path));
    }
}

#[tokio::test(start_paused = true)]
async fn gives_the_prompt_as_an_argument_and_refuses_a_file_without_a_flag() {
    let bench = Bench::on(Platform::Linux);
    let mut asked = options();
    asked.prompt_via = PromptVia::Argument;
    let (_run, child) = bench.summarize(asked).await;
    assert_eq!(child.args, ["a prompt"]);
    assert_eq!(child.asked(), [Asked::EndStdin]);
    let mut asked = options();
    asked.prompt_via = PromptVia::File {
        flag: String::new(),
        directory: None,
    };
    let refused = run_cli_print_summarize(&bench.runs, asked)
        .await
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "promptVia \"file\" needs a promptFileFlag"
    );
    assert_eq!(bench.processes.started().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_prompt_that_the_disk_refuses_is_told_in_the_words_of_the_disk() {
    let bench = Bench::on(Platform::Linux);
    bench.files.create_directories("/run").unwrap();
    bench.files.refuse_next_write("/run/kangentic-prompt.md");
    let mut asked = options();
    asked.prompt_via = PromptVia::File {
        flag: "--prompt-file".to_owned(),
        directory: None,
    };
    let refused = run_cli_print_summarize(&bench.runs, asked).await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "ENOSPC: no space left on device, write"
    );
    assert!(bench.processes.started().is_empty());
}

#[tokio::test(start_paused = true)]
async fn stops_the_runs_of_one_chat_and_at_a_quit_the_rest() {
    let bench = Bench::on(Platform::Linux);
    let runs = &bench.runs;
    let spawn = || drop(runs.spawn_cli(&start("/usr/bin/fake")).unwrap());
    let (never, always) = (|| false, async { settle().await });
    run_cli_for_chat("a", never, async {
        spawn();
        always.await;
        spawn();
        outside_chat_runs(async { spawn() }).await;
        runs.start_cli_cleanup(&start("/usr/bin/fake")).unwrap();
        tokio::spawn(in_current_chat({
            let runs = Arc::clone(runs);
            async move { drop(runs.spawn_cli(&start("/usr/bin/fake")).unwrap()) }
        }))
        .await
        .unwrap();
    })
    .await;
    run_cli_for_chat("b", never, async { spawn() }).await;
    spawn();
    spawn();
    let started = bench.processes.started();
    started[6].exits(0);
    started[7].tell(ChildEvent::Failed(NodeError {
        message: "spawn ENOENT".to_owned(),
        code: None,
    }));
    settle().await;
    runs.stop_cli_runs_for_chat("a");
    assert_eq!(
        bench.processes.signals(),
        [4321, 4322, 4325].map(terminated)
    );
    runs.stop_all_cli_runs();
    runs.stop_all_cli_runs();
    assert_eq!(
        bench.processes.signals()[3..],
        [4323, 4324, 4326].map(terminated)
    );
}

#[tokio::test(start_paused = true)]
async fn stops_a_run_right_after_it_was_asked_for() {
    let bench = Bench::on(Platform::Linux);
    // Both go on with nobody waiting for them.
    drop(run_cli_print_summarize(&bench.runs, options()));
    let in_chat = async { drop(run_cli_print_summarize(&bench.runs, options())) };
    run_cli_for_chat("a", || false, in_chat).await;
    assert_eq!(bench.processes.started().len(), 2);
    bench.runs.stop_cli_runs_for_chat("a");
    assert_eq!(bench.processes.signals(), [terminated(4322)]);
    bench.runs.stop_all_cli_runs();
    assert_eq!(bench.processes.signals()[1..], [terminated(4321)]);

    // One whose prompt file is still being written starts nothing any more.
    let mut asked = options();
    asked.prompt_via = PromptVia::File {
        flag: "--prompt-file".to_owned(),
        directory: None,
    };
    bench.files.create_directories("/run").unwrap();
    let answer = run_cli_print_summarize(&bench.runs, asked);
    bench.runs.stop_all_cli_runs();
    assert_eq!(
        answer.await.unwrap_err().to_string(),
        "the agent exited null"
    );
    assert_eq!(bench.processes.started().len(), 2);
    assert!(!bench.files.exists("/run/kangentic-prompt.md"));
}

#[tokio::test(start_paused = true)]
async fn ends_a_hosted_run_by_its_number_too_at_a_quit() {
    let bench = Bench::on(Platform::Linux);
    let hosted = Arc::new(Mutex::new(None));
    let made = Arc::clone(&hosted);
    bench
        .off_main
        .set_cli_spawner(Some(Arc::new(move |command, args, options| {
            let (fake, child) = FakeChild::start(command, args, options, Some(77), true);
            *lock(&made) = Some(fake);
            child
        })));
    drop(bench.runs.spawn_cli(&start("/usr/bin/fake")).unwrap());
    bench.runs.stop_all_cli_runs();
    let asked = lock(&hosted).as_ref().unwrap().asked();
    assert_eq!(asked, [Asked::StopTree(CliStopMode::Tree)]);
    let killed = (SignalTarget::Group(77), Some(Signal::Kill));
    assert_eq!(bench.processes.signals(), [killed]);
}

#[tokio::test(start_paused = true)]
async fn stops_a_run_whose_process_is_just_starting() {
    let stop_chat: fn(&CliRuns) = |runs| runs.stop_cli_runs_for_chat("a");
    let in_file = PromptVia::File {
        flag: "--prompt-file".to_owned(),
        directory: None,
    };
    for prompt_via in [PromptVia::Argument, in_file] {
        for (stop, is_quit) in [(stop_chat, false), (CliRuns::stop_all_cli_runs, true)] {
            let bench = Bench::on(Platform::Linux);
            bench.files.create_directories("/run").unwrap();
            let hosted = Arc::new(Mutex::new(None));
            let (made, runs) = (Arc::clone(&hosted), Arc::downgrade(&bench.runs));
            bench
                .off_main
                .set_cli_spawner(Some(Arc::new(move |command, args, options| {
                    // What another thread does while the process starts.
                    stop(&runs.upgrade().unwrap());
                    let (fake, child) = FakeChild::start(command, args, options, Some(77), true);
                    *lock(&made) = Some(fake);
                    child
                })));
            let mut asked = options();
            asked.prompt_via = prompt_via.clone();
            let in_chat = async { drop(run_cli_print_summarize(&bench.runs, asked)) };
            run_cli_for_chat("a", || false, in_chat).await;
            while lock(&hosted).is_none() {
                tokio::task::yield_now().await;
            }
            settle().await;
            let fake = lock(&hosted).clone().unwrap();
            assert_eq!(
                fake.asked(),
                [Asked::StopTree(CliStopMode::Tree), Asked::EndStdin]
            );
            let killed = (SignalTarget::Group(77), Some(Signal::Kill));
            assert_eq!(
                bench.processes.signals(),
                vec![killed; usize::from(is_quit)]
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn starts_nothing_for_a_chat_that_ended() {
    let bench = Bench::on(Platform::Linux);
    let ended = Arc::new(AtomicBool::new(false));
    let asks = Arc::clone(&ended);
    let answer = run_cli_for_chat("a", move || asks.load(Ordering::SeqCst), async {
        settle().await;
        ended.store(true, Ordering::SeqCst);
        run_cli_print_summarize(&bench.runs, options()).await
    });
    assert_eq!(answer.await.unwrap_err().to_string(), "the chat ended");
    assert!(bench.processes.started().is_empty());
}

#[tokio::test(start_paused = true)]
async fn goes_on_when_nobody_waits_for_it() {
    let bench = Bench::on(Platform::Linux);
    let mut asked = options();
    asked.timeout = Some(Duration::from_millis(500));
    drop(run_cli_print_summarize(&bench.runs, asked));
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(bench.processes.signals(), [terminated(4321)]);
    assert_eq!(clean_summarize_output("x"), "x");
}

/// A process whose host is gone.
struct Lost;

impl crate::process::ChildHandle for Lost {
    fn pid(&self) -> Option<u32> {
        None
    }

    fn exit_status(&self) -> ExitStatus {
        ExitStatus::default()
    }

    fn write_stdin(&self, _: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, _: Signal) -> bool {
        false
    }
}

/// What was printed before may be cut off, so it is no answer.
#[tokio::test(start_paused = true)]
async fn fails_when_the_process_was_lost() {
    let killed = || ExitStatus {
        code: None,
        signal: Some("SIGKILL".to_owned()),
    };
    let lost = "The pty host stopped while the agent was running";
    let failed = NodeError {
        message: lost.to_owned(),
        code: None,
    };
    // What the client of the terminals' program tells when that program ends, and then a run that tells no end.
    for (told, expected) in [
        (
            vec![
                ChildEvent::Failed(failed),
                ChildEvent::Exit(killed()),
                ChildEvent::Close(killed()),
            ],
            lost,
        ),
        (Vec::new(), "the agent timed out"),
    ] {
        let bench = Bench::on(Platform::Linux);
        let told = Mutex::new(told);
        bench
            .off_main
            .set_cli_spawner(Some(Arc::new(move |_, _, _| {
                let (events, receiver) = mpsc::unbounded_channel();
                events
                    .send(ChildEvent::Stdout(b"Fix Login Bug".to_vec()))
                    .unwrap();
                for event in told.lock().unwrap().drain(..) {
                    events.send(event).unwrap();
                }
                Child {
                    handle: Arc::new(Lost),
                    events: receiver,
                }
            })));
        let answer = run_cli_print_summarize(&bench.runs, options()).await;
        assert_eq!(answer.unwrap_err().to_string(), expected);
    }
}

#[tokio::test(start_paused = true)]
async fn counts_no_run_as_live_that_never_started() {
    let bench = Bench::on(Platform::Linux);
    bench.files.create_directories("/run").unwrap();
    let mut asked = options();
    asked.prompt_via = PromptVia::File {
        flag: "--prompt-file".to_owned(),
        directory: None,
    };
    let in_chat = async { run_cli_print_summarize(&bench.runs, asked).await };
    let answer = run_cli_for_chat("a", || true, in_chat).await;
    assert_eq!(answer.unwrap_err().to_string(), "the chat ended");
    assert!(bench.processes.started().is_empty());
    assert!(lock(&bench.runs.live).runs.is_empty());
    assert!(!bench.files.exists("/run/kangentic-prompt.md"));
}

#[tokio::test(start_paused = true)]
async fn stops_a_run_whose_chat_ended_while_it_started() {
    let bench = Bench::on(Platform::Linux);
    let asks = std::sync::atomic::AtomicUsize::new(0);
    // Not yet over when it is asked before the start, and over right after it.
    let ended = move || asks.fetch_add(1, Ordering::SeqCst) > 0;
    let in_chat = async { drop(run_cli_print_summarize(&bench.runs, options())) };
    run_cli_for_chat("a", ended, in_chat).await;
    assert_eq!(bench.processes.signals(), [terminated(4321)]);
}

#[tokio::test(start_paused = true)]
async fn does_not_leave_the_caller_waiting_when_the_reader_of_the_output_fails() {
    let bench = Bench::on(Platform::Linux);
    let asked = RunCliPrintOptions {
        on_chunk: Some(Box::new(|_| panic!("the reader failed"))),
        ..options()
    };
    let (run, child) = bench.summarize(asked).await;
    child.prints("text");
    assert!(run.await.unwrap_err().is_panic());
}
