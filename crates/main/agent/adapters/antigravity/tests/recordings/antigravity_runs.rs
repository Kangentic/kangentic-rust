//! The runs of agy that Antigravity's adapter starts, played by the tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_antigravity::antigravity::answer::{
    answer_args, remove_conversation, user_message,
};
use kangentic_agent_antigravity::antigravity::capabilities::HelpFeatures;
use kangentic_agent_antigravity::antigravity::data_paths::AntigravityData;
use kangentic_agent_antigravity::antigravity::{AntigravityAdapter, OpenAnswerError};
use kangentic_agent_antigravity::spawn::AnswerOptions;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::ExecError;
use kangentic_agent_launch::conversation::TranscriptPageRead;
use kangentic_shared_types::SessionIdLoginEvidence;
use serde_json::{Value, json};

use crate::bench::{Bench, Run, Runs, failed, printed, variables};
use crate::fake_disk::FakeDisk;
use crate::log::Log;
use crate::support::first_page;

const ID: &str = "edb1c8c1-50ba-4f3f-87eb-412d0e9d47c3";
const OTHER: &str = "11111111-2222-4333-8444-555555555555";
const HELP: &str = include_str!("../../../../../../../tests/fixtures/antigravity-help-1.6.3.txt");

struct Agy {
    adapter: Arc<AntigravityAdapter>,
    disk: Arc<FakeDisk>,
    runs: Runs,
    /// Where it keeps what it saves.
    data: &'static str,
}

fn agy(platform: Platform) -> Agy {
    let bench = Bench::new(platform, Environment::new());
    Agy {
        adapter: Arc::new(AntigravityAdapter::new(bench.services)),
        disk: bench.disk,
        runs: bench.runs,
        data: "/home/dev/.gemini/antigravity-cli",
    }
}

impl Agy {
    fn conversation_file(&self) -> String {
        format!("{}/conversations/{ID}.db", self.data)
    }

    fn saves_a_conversation(&self) {
        self.disk.put(&self.conversation_file(), "");
    }

    async fn has_removed_the_conversation(&self) -> bool {
        // The removal runs on a thread of its own.
        for _ in 0..200 {
            if !self.disk.files().contains_key(&self.conversation_file()) {
                return true;
            }
            tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(2)))
                .await
                .unwrap();
        }
        false
    }

    /// The title of a run that `play` plays, and what it cost.
    async fn title(&self, play: impl FnOnce(&Run)) -> (Result<String, String>, Option<Value>) {
        self.title_of("/usr/bin/agy", play).await
    }

    async fn title_of(
        &self,
        cli_path: &'static str,
        play: impl FnOnce(&Run),
    ) -> (Result<String, String>, Option<Value>) {
        let cost = Arc::new(Mutex::new(None));
        let (adapter, reported) = (Arc::clone(&self.adapter), Arc::clone(&cost));
        let title = tokio::spawn(async move {
            let options = AnswerOptions {
                model: Some("gemini-3-5-flash"),
                effort: Some(""),
                on_usage: Some(Box::new(move |usage| {
                    *reported.lock().unwrap() = Some(json!(usage));
                })),
                on_event: None,
            };
            adapter.summarize("the task", cli_path, options).await
        });
        play(&*self.runs.next().await);
        let title = title.await.unwrap().map_err(|error| error.to_string());
        let cost = cost.lock().unwrap().take();
        (title, cost)
    }
}

fn result(response: &str) -> String {
    let usage = json!({ "input_tokens": 2230, "output_tokens": 317, "cache_read_tokens": 14972 });
    json!({ "conversation_id": ID, "status": "SUCCESS", "response": response, "usage": usage })
        .to_string()
}

/// `antigravity-print-runner.test.ts`
#[tokio::test(start_paused = true)]
async fn titles_a_task_in_a_terminal() {
    let agy = agy(Platform::Linux);
    agy.saves_a_conversation();
    let (title, cost) = agy
        .title(|run| {
            run.prints(&"n".repeat(80 * 1024));
            run.prints(&result("  \"Fix the login timeout bug.\"\nand more"));
            run.exits(0);
        })
        .await;
    assert_eq!(title.unwrap(), "Fix the login timeout bug");
    let cost = cost.unwrap();
    assert_eq!(
        [
            &cost["inputTokens"],
            &cost["outputTokens"],
            &cost["cacheReadInputTokens"]
        ],
        [&json!(2230), &json!(317), &json!(14972)]
    );
    assert!(agy.has_removed_the_conversation().await);

    let run = &agy.runs.started()[0];
    let scratch = "/tmp/kangentic-antigravity-print";
    assert_eq!(
        (run.command.as_str(), run.cwd.as_deref()),
        ("/usr/bin/agy", Some(scratch))
    );
    let [flag, prompt, rest @ ..] = run.args.as_slice() else {
        panic!("no prompt")
    };
    assert_eq!(flag, "-p");
    assert!(
        prompt.contains("the task") && !prompt.contains('\n'),
        "{prompt}"
    );
    assert_eq!(
        rest,
        ["--output-format", "json", "--model", "gemini-3-5-flash"]
    );
    let settings = &agy.disk.files()["/home/dev/.gemini/antigravity-cli/settings.json"];
    let settings: Value = serde_json::from_str(settings).unwrap();
    assert_eq!(settings, json!({ "trustedWorkspaces": [scratch] }));
}

/// An agy in a distro is started there, trusts its scratch folder there, and leaves no conversation there.
#[tokio::test(start_paused = true)]
async fn titles_a_task_in_a_distro() {
    let agy = Agy {
        data: "//wsl.localhost/Ubuntu/home/dev/.gemini/antigravity-cli",
        ..agy(Platform::Windows)
    };
    agy.saves_a_conversation();
    let path = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\agy";
    let play = |run: &Run| {
        run.prints(&result("A title"));
        run.exits(0);
    };
    assert_eq!(agy.title_of(path, play).await.0.unwrap(), "A title");
    assert!(agy.has_removed_the_conversation().await);
    let run = &agy.runs.started()[0];
    assert_eq!(run.command, r"C:\Windows\System32\wsl.exe");
    assert_eq!(
        run.cwd.as_deref(),
        Some(r"C:\Users\dev\Temp\kangentic-antigravity-print")
    );
    let start = [
        "-d",
        "Ubuntu",
        "-e",
        "env",
        "PATH=/usr/bin",
        "/home/dev/.local/bin/agy",
        "-p",
    ];
    assert_eq!(run.args[..7], start);
    assert_eq!(
        run.args[8..],
        ["--output-format", "json", "--model", "gemini-3-5-flash"]
    );
    let settings: Value =
        serde_json::from_str(&agy.disk.files()[&format!("{}/settings.json", agy.data)]).unwrap();
    let scratch = "/mnt/c/Users/dev/Temp/kangentic-antigravity-print";
    assert_eq!(settings, json!({ "trustedWorkspaces": [scratch] }));
}

/// The original only logs that agy will ask about the folder.
#[tokio::test(start_paused = true)]
async fn titles_a_task_when_its_folder_cannot_be_trusted() {
    let agy = agy(Platform::Linux);
    let settings = format!("{}/settings.json", agy.data);
    agy.disk
        .fail("write", &settings, std::io::ErrorKind::PermissionDenied);
    let (title, _) = agy
        .title(|run| {
            run.prints(&result("A title"));
            run.exits(0);
        })
        .await;
    assert_eq!(title.unwrap(), "A title");
    assert!(!agy.disk.files().contains_key(&settings));
}

#[tokio::test(start_paused = true)]
async fn says_why_a_run_gave_no_title() {
    let no_answer = "antigravity print run produced no parseable response";
    let agy_without_answer = agy(Platform::Linux);
    agy_without_answer.saves_a_conversation();
    let (title, cost) = agy_without_answer
        .title(|run| {
            run.prints(&result(""));
            run.exits(0);
        })
        .await;
    assert_eq!(title.unwrap_err(), no_answer);
    assert!(cost.is_some());
    assert!(agy_without_answer.has_removed_the_conversation().await);

    let (title, cost) = agy(Platform::Linux)
        .title(|run| {
            run.prints("no result object here");
            run.exits(0);
        })
        .await;
    assert_eq!((title.unwrap_err().as_str(), cost), (no_answer, None));

    let (title, _) = agy(Platform::Linux)
        .title(|run| {
            run.prints(&result("```\ncode\n```"));
            run.exits(0);
        })
        .await;
    assert_eq!(title.unwrap_err(), "summarize produced empty output");

    let slow = agy(Platform::Linux);
    slow.saves_a_conversation();
    let (title, _) = slow.title(|run| run.prints(&result(""))).await;
    assert_eq!(title.unwrap_err(), "antigravity print run timed out");
    assert!(slow.runs.started()[0].is_stopped());
    assert!(slow.has_removed_the_conversation().await);
}

/// The original keeps the last 64 KiB, and reads on for a tenth of a second after the exit.
#[tokio::test(start_paused = true)]
async fn reads_the_end_of_what_a_run_prints() {
    let (title, _) = agy(Platform::Linux)
        .title(|run| {
            run.prints(&result("Too early"));
            run.prints(&"n".repeat(64 * 1024));
            run.exits(0);
        })
        .await;
    assert_eq!(
        title.unwrap_err(),
        "antigravity print run produced no parseable response"
    );
    let (title, _) = agy(Platform::Linux)
        .title(|run| {
            run.exits(0);
            run.prints(&result("After the exit"));
        })
        .await;
    assert_eq!(title.unwrap(), "After the exit");
    // `pty-host-client.ts`: a terminal whose host is gone is told as an exit.
    let (title, _) = agy(Platform::Linux)
        .title(|run| {
            run.prints(&result("Before the loss"));
            run.loses_its_terminal();
        })
        .await;
    assert_eq!(title.unwrap(), "Before the loss");
}

#[tokio::test(start_paused = true)]
async fn titles_a_task_with_an_effort() {
    let agy = agy(Platform::Linux);
    let adapter = Arc::clone(&agy.adapter);
    let title = tokio::spawn(async move {
        let options = AnswerOptions {
            effort: Some("high"),
            ..AnswerOptions::default()
        };
        adapter.summarize("x", "/usr/bin/agy", options).await
    });
    let run = agy.runs.next().await;
    run.prints(&result("A title"));
    run.exits(0);
    assert_eq!(title.await.unwrap().unwrap(), "A title");
    assert_eq!(
        run.args[2..],
        ["--output-format", "json", "--effort", "high"]
    );
}

#[tokio::test(start_paused = true)]
async fn starts_a_batch_file_through_cmd() {
    let bench = Bench::new(Platform::Windows, Environment::new());
    let adapter = Arc::new(AntigravityAdapter::new(bench.services));
    let path = r"C:\tools\agy.CMD";
    let title =
        tokio::spawn(async move { adapter.summarize("x", path, AnswerOptions::default()).await });
    let run = bench.runs.next().await;
    run.prints(&result("A title"));
    run.exits(0);
    assert_eq!(title.await.unwrap().unwrap(), "A title");
    assert_eq!(run.command, "cmd.exe");
    assert_eq!(run.args[..3], ["/c", path, "-p"]);
}

fn event(event: &str, body: Value) -> String {
    format!(
        "{}\n",
        json!({ "event": event, "conversation_id": ID, event: body })
    )
}

fn text(delta: &str) -> String {
    event(
        "step_update",
        json!({ "step_type": "agent_response", "state": "ACTIVE", "text_delta": delta }),
    )
}

/// `antigravity-answer-stream.test.ts`
#[tokio::test(start_paused = true)]
async fn answers_a_question() {
    let agy = agy(Platform::Linux);
    agy.saves_a_conversation();
    let events = Arc::new(Mutex::new(Vec::new()));
    let (adapter, told) = (Arc::clone(&agy.adapter), Arc::clone(&events));
    let answer = tokio::spawn(async move {
        let options = AnswerOptions {
            model: Some("m"),
            effort: Some("low"),
            on_event: Some(Box::new(move |event| {
                told.lock().unwrap().push(json!(event))
            })),
            on_usage: None,
        };
        let asked =
            adapter.answer_from_context("first\nsecond", "/usr/bin/agy", "/answers", options);
        asked.await.map_err(|error| error.to_string())
    });
    let run = agy.runs.next().await;
    run.prints(&text("Hel"));
    run.prints(&text("lo"));
    run.prints(&event(
        "result",
        json!({ "status": "SUCCESS", "response": "Hello" }),
    ));
    run.exits(0);
    assert_eq!(answer.await.unwrap().unwrap(), "Hello");
    let heard = json!([{ "kind": "text", "text": "Hel" }, { "kind": "text", "text": "lo" }]);
    assert_eq!(Value::Array(events.lock().unwrap().clone()), heard);
    assert_eq!(
        (run.command.as_str(), run.cwd.as_deref()),
        ("/usr/bin/agy", Some("/answers"))
    );
    assert_eq!(run.args, answer_args(Some("m"), Some("low")));
    assert_eq!(run.written(), user_message("first\nsecond"));
    assert!(agy.has_removed_the_conversation().await);
}

/// What a run cost is told, and its conversation removed, when it failed too.
#[tokio::test(start_paused = true)]
async fn cleans_up_after_an_answer_that_failed() {
    for (exit_code, is_answered) in [(0, true), (1, false)] {
        let agy = agy(Platform::Linux);
        agy.saves_a_conversation();
        let cost = Arc::new(Mutex::new(None));
        let (adapter, reported) = (Arc::clone(&agy.adapter), Arc::clone(&cost));
        let answer = tokio::spawn(async move {
            let options = AnswerOptions {
                on_usage: Some(Box::new(move |usage| {
                    *reported.lock().unwrap() = Some(json!(usage));
                })),
                ..AnswerOptions::default()
            };
            let asked = adapter.answer_from_context("why", "/usr/bin/agy", "/answers", options);
            asked.await.map_err(|error| error.to_string())
        });
        let run = agy.runs.next().await;
        run.prints(&text("Be"));
        if is_answered {
            let usage = json!({ "input_tokens": 3, "output_tokens": 4 });
            run.prints(&event(
                "result",
                json!({ "response": "Because", "usage": usage }),
            ));
        }
        run.exits(exit_code);
        assert_eq!(answer.await.unwrap().is_ok(), is_answered);
        let cost = cost.lock().unwrap().take();
        assert_eq!(
            cost.map(|cost| cost["outputTokens"].clone()),
            is_answered.then(|| json!(4))
        );
        assert!(agy.has_removed_the_conversation().await);
    }
}

/// `antigravity-answer-session.test.ts`
#[tokio::test(start_paused = true)]
async fn keeps_a_session_for_answers() {
    let agy = agy(Platform::Linux);
    agy.saves_a_conversation();
    let session = agy
        .adapter
        .open_answer_session("/usr/bin/agy", "/answers", None, None)
        .unwrap();
    let run = agy.runs.next().await;
    assert_eq!(run.args, answer_args(None, None));
    run.prints(&event("init", json!({ "cwd": "/answers" })));
    let answer = tokio::spawn(session.ask("first\nsecond", None));
    while run.written().is_empty() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(run.written(), user_message("first\nsecond"));
    run.prints(&text("Hi"));
    run.prints(&event("result", json!({ "response": "Hi there" })));
    assert_eq!(answer.await.unwrap().unwrap(), "Hi there");
    assert!(session.is_alive());
    assert!(agy.disk.files().contains_key(&agy.conversation_file()));
    session.dispose();
    assert!(agy.has_removed_the_conversation().await);
}

/// A session that was opened ahead and never asked has a conversation in the user's list too.
#[tokio::test(start_paused = true)]
async fn removes_the_conversation_of_a_session_nobody_asked() {
    let agy = agy(Platform::Linux);
    agy.saves_a_conversation();
    let session = agy
        .adapter
        .open_answer_session("/usr/bin/agy", "/answers", None, None)
        .unwrap();
    let run = agy.runs.next().await;
    run.prints(&event("init", json!({ "cwd": "/answers" })));
    // The held time only moves on once the line was read.
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert!(agy.disk.files().contains_key(&agy.conversation_file()));
    session.dispose();
    assert!(agy.has_removed_the_conversation().await);
    assert_eq!(run.written(), "");
}

/// The files agy keeps of one conversation.
fn files_of(id: &str) -> [String; 4] {
    let data = "/home/dev/.gemini/antigravity-cli";
    [
        format!("{data}/annotations/{id}.pbtxt"),
        format!("{data}/brain/{id}/.system_generated/logs/transcript.jsonl"),
        format!("{data}/conversations/{id}.db"),
        format!("{data}/presence/{id}.lock"),
    ]
}

/// Two conversations of the user's list, and where agy keeps them.
fn with_two_conversations() -> (FakeDisk, AntigravityData) {
    let disk = FakeDisk::default();
    for file in [ID, OTHER].iter().flat_map(|id| files_of(id)) {
        disk.put(&file, "");
    }
    let data = AntigravityData::new(Platform::Linux, "/home/dev", None);
    (disk, data)
}

#[test]
fn removes_no_conversation_but_its_own() {
    let (disk, data) = with_two_conversations();
    remove_conversation(&disk, &data, ID);
    let left: Vec<String> = disk.files().into_keys().collect();
    assert_eq!(left, files_of(OTHER));
}

/// The id is read from what agy prints and becomes part of the path of a folder that is removed with all in it.
#[test]
fn removes_nothing_for_an_id_that_is_no_id() {
    let (disk, data) = with_two_conversations();
    let before = disk.files();
    let one_short = &ID[1..];
    let with_a_folder = format!("{ID}/..");
    for id in [
        "",
        ".",
        "..",
        "../..",
        "../../..",
        one_short,
        &with_a_folder,
    ] {
        remove_conversation(&disk, &data, id);
        assert_eq!(disk.count("remove"), 0, "{id}");
        assert_eq!(disk.files(), before, "{id}");
    }
}

#[tokio::test]
async fn opens_no_session_in_a_distro_that_was_not_read() {
    let agy = agy(Platform::Windows);
    let path = r"\\wsl.localhost\Gone\home\dev\.local\bin\agy";
    let session = agy
        .adapter
        .open_answer_session(path, r"C:\answers", None, None);
    assert!(matches!(session, Err(OpenAnswerError::DistroNotRead(_))));
    assert!(agy.runs.started().is_empty());
}

/// `antigravity-adapter.test.ts`: what agy says about itself, read once.
#[tokio::test]
async fn asks_a_cli_what_it_can_do() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let programs = bench.programs;
    // agy has printed its help and then ended badly.
    programs.answer(Err(failed(2, "", HELP)));
    programs.answer(printed("gemini-3-5-flash\tGemini 3.5 Flash\n"));
    let (first, second) = tokio::join!(
        adapter.discover_capabilities("/agy", false),
        adapter.discover_capabilities("/agy", false)
    );
    assert_eq!(first, second);
    assert_eq!(
        json!(first),
        json!({
            "supportsModelOverride": true,
            "effortLevels": ["none", "low", "medium", "high", "xhigh", "max"],
            "models": ["gemini-3-5-flash"],
            "modelDisplayNames": { "gemini-3-5-flash": "Gemini 3.5 Flash" },
        })
    );
    adapter.discover_capabilities("/agy", false).await;
    assert_eq!(programs.asked(), ["/agy --help", "/agy models"]);
    assert!(
        adapter
            .capabilities()
            .help_features("/agy")
            .unwrap()
            .session_settings
    );

    programs.answer(Err(failed(1, "", "")));
    let refused = adapter.discover_capabilities("/agy", true).await;
    assert_eq!(
        json!(refused),
        json!({ "supportsModelOverride": false, "effortLevels": [] })
    );

    // The help was read, but no list of models. Then another CLI takes its place.
    programs.answer(printed("  --model  Model\n"));
    programs.answer(Err(failed(1, "", "offline")));
    let without_models = json!({ "supportsModelOverride": true, "effortLevels": [] });
    assert_eq!(
        json!(adapter.discover_capabilities("/other", false).await),
        without_models
    );
    let asked = programs.asked().len();
    adapter.discover_capabilities("/other", false).await;
    assert_eq!(programs.asked().len(), asked);
    programs.answer(Err(failed(1, "", "")));
    adapter.discover_capabilities("/agy", false).await;
    assert_eq!(programs.asked()[asked..], ["/agy --help"]);
}

/// `antigravity-launch-evidence.test.ts`
#[tokio::test]
async fn asks_whether_someone_is_signed_in() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let ask = || adapter.login_evidence(Some("/agy"), None);
    assert_eq!(ask().await, SessionIdLoginEvidence::Unknown);
    assert!(bench.programs.asked().is_empty());
    let features = HelpFeatures {
        login_command: true,
        ..HelpFeatures::default()
    };
    adapter.capabilities().note_help_features("/agy", features);
    let signed_out = "Error: not signed in; run '/agy login' to sign in\r\n";
    for (answer, evidence) in [
        (printed("dev@example.com"), SessionIdLoginEvidence::SignedIn),
        (
            Err(failed(1, "", signed_out)),
            SessionIdLoginEvidence::SignedOut,
        ),
        (
            Err(failed(2, "", signed_out)),
            SessionIdLoginEvidence::Unknown,
        ),
        (
            Err(failed(1, "", "Error: offline")),
            SessionIdLoginEvidence::Unknown,
        ),
    ] {
        bench.programs.answer(answer);
        assert_eq!(ask().await, evidence);
    }
    assert_eq!(bench.programs.asked()[0], "/agy login --status");
    let distro = serde_json::from_value(json!({ "kind": "wsl", "distro": "Ubuntu" })).unwrap();
    let elsewhere = adapter.login_evidence(Some("/agy"), Some(&distro)).await;
    assert_eq!(elsewhere, SessionIdLoginEvidence::Unknown);
}

/// agy prints the account's address when someone is signed in, and also beside an error.
#[tokio::test]
async fn logs_nothing_of_who_is_signed_in() {
    let log = Log::default();
    kangentic_port_fixtures::keep_every_line();
    let _listens = tracing::subscriber::set_default(log.clone());
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let features = HelpFeatures {
        login_command: true,
        ..HelpFeatures::default()
    };
    adapter.capabilities().note_help_features("/agy", features);
    for answer in [
        printed("dev@example.com"),
        Err(failed(1, "dev@example.com", "dev@example.com: offline")),
    ] {
        bench.programs.answer(answer);
        adapter.login_evidence(Some("/agy"), None).await;
    }
    assert_eq!(bench.programs.asked().len(), 2);
    tracing::info!("the log is heard");
    let heard = log.heard();
    assert!(heard.contains("the log is heard"));
    assert!(!heard.contains("dev@example.com"), "{heard}");
}

#[tokio::test]
async fn finds_agy() {
    let folder = variables([("LOCALAPPDATA", r"C:\Users\dev\AppData\Local")]);
    let bench = Bench::new(Platform::Windows, folder);
    let program = r"C:\Users\dev\AppData\Local\agy\bin\agy.exe";
    bench.disk.put(program, "");
    let adapter = AntigravityAdapter::new(bench.services);
    bench.programs.answer(printed("1.6.3\n"));
    let found = adapter.detect(None, DetectOptions::default()).await;
    assert_eq!(
        (found.found, found.path.as_deref(), found.version.as_deref()),
        (true, Some(program), Some("1.6.3"))
    );
    adapter.invalidate_detection_cache();
    bench.programs.answer(printed("agy: not a version"));
    let other = adapter
        .detect(Some(program), DetectOptions::default())
        .await;
    assert_eq!(other.version, None);

    let nowhere = Bench::new(Platform::Windows, Environment::new());
    let adapter = AntigravityAdapter::new(nowhere.services);
    assert!(!adapter.detect(None, DetectOptions::default()).await.found);
    assert!(nowhere.programs.asked().is_empty());

    let bench = Bench::new(Platform::Linux, Environment::new());
    let program = "/home/dev/.local/bin/agy";
    bench.disk.put(program, "");
    bench.programs.answer(printed("1.6.3"));
    let adapter = AntigravityAdapter::new(bench.services);
    let found = adapter.detect(None, DetectOptions::default()).await;
    assert_eq!((found.found, found.path.as_deref()), (true, Some(program)));
}

/// `ensureTrust` of the adapter: a spawn waits for what agy says about itself, but not long.
#[tokio::test]
async fn readies_a_folder_for_a_launch() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    bench.disk.put("/custom/agy", "");
    let adapter = AntigravityAdapter::new(bench.services);
    bench.programs.answer(printed("1.6.3"));
    adapter
        .detect(Some("/custom/agy"), DetectOptions::default())
        .await;
    bench.programs.answer(printed(HELP));
    bench.programs.answer(printed(""));
    adapter.ensure_trust("/work", None).await;
    let settings = "/home/dev/.gemini/antigravity-cli/settings.json";
    assert!(bench.disk.files()[settings].contains("\"/work\""));
    let features = adapter.capabilities().help_features("/custom/agy");
    assert!(features.unwrap().session_settings);
    adapter.on_project_relocated("/work", "/moved");
    let moved = bench.disk.files()[settings].clone();
    assert!(moved.contains("\"/moved\"") && !moved.contains("\"/work\""));
    adapter.on_worktree_removed("/moved", None);
    assert!(!bench.disk.files()[settings].contains("\"/moved\""));
}

#[tokio::test(start_paused = true)]
async fn waits_for_the_file_of_a_conversation() {
    let agy = agy(Platform::Linux);
    let path = format!(
        "/home/dev/.gemini/antigravity-cli/brain/{ID}/.system_generated/logs/transcript.jsonl"
    );
    assert_eq!(
        agy.adapter.locate_session_history_file(ID, None).await,
        None
    );
    assert_eq!(agy.disk.count("stat"), 10);
    let (adapter, disk) = (Arc::clone(&agy.adapter), Arc::clone(&agy.disk));
    let found = tokio::spawn(async move { adapter.locate_session_history_file(ID, None).await });
    tokio::time::sleep(Duration::from_millis(1200)).await;
    disk.put(&path, "");
    assert_eq!(found.await.unwrap().as_deref(), Some(path.as_str()));

    // One on a host is looked for once.
    let looks = agy.disk.count("stat");
    let host = crate::support::place_of("host");
    let elsewhere = agy
        .adapter
        .locate_session_history_file("gone", host.as_ref());
    assert_eq!(elsewhere.await, None);
    assert_eq!(agy.disk.count("stat"), looks + 1);
}

/// `transcriptToolCounts(input)`: a path that is given wins over the session, an empty one too.
#[test]
fn counts_the_calls_of_a_conversation() {
    let agy = agy(Platform::Linux);
    let call = |tool: &str| {
        json!({ "step_index": 0, "type": "PLANNER_RESPONSE", "tool_calls": [{ "name": tool }] })
            .to_string()
    };
    let own = format!(
        "/home/dev/.gemini/antigravity-cli/brain/{ID}/.system_generated/logs/transcript.jsonl"
    );
    agy.disk.put(&own, call("own") + "\n");
    agy.disk.put("/given.jsonl", call("given"));
    agy.disk.put(
        "/quiet.jsonl",
        json!({ "step_index": 0, "type": "USER_INPUT", "content": "x" }).to_string(),
    );
    let tool = |path, id| {
        let counts = agy.adapter.transcript_tool_counts(path, id, None)?;
        Some(counts.tool_breakdown[0].tool_name.clone())
    };
    assert_eq!(tool(None, Some(ID)).as_deref(), Some("own"));
    let request = first_page();
    let TranscriptPageRead::Page(page) = agy.adapter.read_transcript_page(ID, &request, None)
    else {
        panic!("no page")
    };
    assert_eq!(page.entries.len(), 1);
    assert_eq!(
        tool(Some("/given.jsonl"), Some(ID)).as_deref(),
        Some("given")
    );
    for (path, id) in [
        (Some(""), Some(ID)),
        (Some("/gone.jsonl"), Some(ID)),
        (Some("/quiet.jsonl"), None),
        (None, Some("")),
        (None, None),
    ] {
        assert_eq!(tool(path, id), None, "{path:?} {id:?}");
    }
}

/// The second exit is what a terminal says that is closed after its program ended.
#[tokio::test(start_paused = true)]
async fn titles_a_task_after_more_output_than_is_kept() {
    let agy = agy(Platform::Linux);
    let (title, _) = agy
        .title(|run| {
            run.prints(&"n".repeat(300 * 1024));
            run.prints(&result("A title"));
            run.exits(0);
            run.exits(0);
        })
        .await;
    assert_eq!(title.unwrap(), "A title");
}

/// Without the id of a conversation there is nothing that is surely this session's, so nothing is removed.
#[tokio::test(start_paused = true)]
async fn removes_no_conversation_for_a_session_that_never_named_one() {
    let agy = agy(Platform::Linux);
    agy.saves_a_conversation();
    let session = agy
        .adapter
        .open_answer_session("/usr/bin/agy", "/answers", None, None)
        .unwrap();
    let exited = session.exited();
    agy.runs.next().await.exits(0);
    exited.await;
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(agy.disk.count("remove"), 0);
    assert!(agy.disk.files().contains_key(&agy.conversation_file()));
}

/// An agy that could not be asked can do nothing, and says nothing of who is signed in.
#[tokio::test(start_paused = true)]
async fn claims_nothing_of_an_agy_that_did_not_answer() {
    let bench = Bench::new(Platform::Linux, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let gave_up = || {
        Err(ExecError::HostTimeout {
            method: "exec".to_owned(),
        })
    };
    bench.programs.answer(gave_up());
    let capabilities = adapter.discover_capabilities("/agy", false).await;
    assert_eq!(capabilities.supports_model_override, Some(false));
    assert_eq!(capabilities.models, None);
    assert!(adapter.capabilities().help_features("/agy").is_none());
    assert_eq!(bench.programs.asked().len(), 1);

    let features = HelpFeatures {
        login_command: true,
        ..HelpFeatures::default()
    };
    adapter.capabilities().note_help_features("/agy", features);
    bench.programs.answer(gave_up());
    let evidence = adapter.login_evidence(Some("/agy"), None).await;
    assert_eq!(evidence, SessionIdLoginEvidence::Unknown);
}

#[tokio::test(start_paused = true)]
async fn asks_nothing_of_an_agy_in_a_distro_that_cannot_be_read() {
    let bench = Bench::new(Platform::Windows, Environment::new());
    let adapter = AntigravityAdapter::new(bench.services);
    let path = r"\\wsl.localhost\Gone\usr\bin\agy";
    let capabilities = adapter.discover_capabilities(path, true).await;
    assert_eq!(capabilities.supports_model_override, Some(false));
    assert_eq!(bench.programs.asked(), Vec::<String>::new());
}
