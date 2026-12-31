//! What arrives at a stand-in for the server when a program of the running app fails, and that nothing of the user is in it.
//!
//! The original has its crashes from Electron's own handler and has no test for one.

use std::ffi::OsStr;

#[cfg(feature = "devtools")]
use super::columns::row;
use super::stand_in::StandIn;
use super::*;

/// In the title of the task, in the text of its agent and in the path of all that the app has.
const OF_THE_USER: &str = "zebra-marker";
/// Longer than the time between two looks at what the programs wrote down.
const ARRIVES: Duration = Duration::from_secs(90);

struct Report {
    event: Value,
    has_dump: bool,
}

/// The parts of an envelope: one line of JSON for each part's head, and then as many bytes as it says.
fn read_report(body: &[u8]) -> Report {
    let line = |rest: &mut &[u8]| {
        let end = rest.iter().position(|byte| *byte == b'\n');
        let (line, after) = rest.split_at(end.unwrap_or(rest.len()));
        *rest = after.get(1..).unwrap_or_default();
        serde_json::from_slice::<Value>(line).unwrap()
    };
    let mut rest = body;
    line(&mut rest);
    let (mut event, mut has_dump) = (Value::Null, false);
    while !rest.is_empty() {
        let head = line(&mut rest);
        let length = usize::try_from(head["length"].as_u64().unwrap()).unwrap();
        let (part, after) = rest.split_at(length);
        match head["type"].as_str().unwrap() {
            "event" => event = serde_json::from_slice(part).unwrap(),
            "attachment" => has_dump = part.starts_with(b"MDMP"),
            other => panic!("nobody sends a part of the kind {other}"),
        }
        rest = after.strip_prefix(b"\n").unwrap_or(after);
    }
    Report { event, has_dump }
}

fn reports(server: &StandIn) -> Vec<Report> {
    let requests = server.requests().into_iter();
    requests.map(|request| read_report(&request.body)).collect()
}

/// Those of one program of the app.
fn of_program(server: &StandIn, program: &str) -> Vec<Report> {
    let mut all = reports(server);
    all.retain(|report| report.event["tags"]["program"] == program);
    all
}

/// The processes of this app that were started with this word.
pub(super) fn processes(data: &Path, word: &str) -> Vec<u32> {
    let own = format!("KANGENTIC_DATA_DIR={}\0", data.display());
    let all = fs::read_dir("/proc").unwrap().flatten();
    let numbers = all.filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
    numbers
        .filter(|number| {
            let read = |file: &str| fs::read(format!("/proc/{number}/{file}")).unwrap_or_default();
            let (command, variables) = (read("cmdline"), read("environ"));
            command.split(|byte| *byte == 0).nth(1) == Some(word.as_bytes())
                && String::from_utf8_lossy(&variables).contains(&own)
        })
        .collect()
}

/// The program gets the signal of a crash, as from the system.
fn crashes(process: u32, signal: &str) {
    // It can have ended in between, and then there is nobody to send it to.
    let sent = Command::new("kill")
        .args([format!("-{signal}"), process.to_string()])
        .status();
    sent.unwrap();
}

fn assert_nothing_of_the_user(server: &StandIn, folder: &Path) {
    let folder = folder.to_str().unwrap();
    for request in server.requests() {
        for text in [OF_THE_USER, folder] {
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            for bytes in [text.as_bytes(), &wide] {
                let has_it = |place: &[u8]| place.windows(bytes.len()).any(|part| part == bytes);
                assert!(!has_it(&request.body), "{text} was sent");
                assert!(!has_it(request.head.as_bytes()), "{text} was sent");
            }
        }
    }
}

async fn start_with_marker(address: &str, reporting: &str) -> AgentRun {
    let variables = [
        ("KANGENTIC_ERROR_REPORT_STAND_IN", OsStr::new(address)),
        ("KANGENTIC_ERROR_REPORTING", OsStr::new(reporting)),
    ];
    let test_box = TestBox::here().unwrap();
    let run = AgentRun::begin_with(test_box, "claude", write_agent, &variables).await;
    let input = json!({ "title": format!("Fix the {OF_THE_USER}"), "description": format!("{OF_THE_USER} is broken"), "swimlane_id": run.column("To Do").await });
    let asked = json!({ "input": input, "projectId": null });
    let task = run.send::<tasks::Create>(asked).await;
    let input = json!({ "taskId": task.id, "targetSwimlaneId": run.column("Executing").await });
    run.send::<tasks::Move>(json!({ "input": input, "projectId": null }))
        .await;
    until("the agent runs", LIMIT, || {
        run.folder.path().join(PROCESSES).exists()
    })
    .await;
    run
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_program_that_crashes_is_reported_once_with_its_dump_and_nothing_of_the_user() {
    let server = StandIn::start();
    let address = server.address();
    let mut core = start_with_marker(&address, "1").await;
    let data = core.folder.path().join("data");
    // The first start has to find the number that stands for this install.
    let kept = data.join("analytics-client-id.json");
    until("the start knows the install", LIMIT, || kept.exists()).await;
    let kept: Value = serde_json::from_slice(&fs::read(kept).unwrap()).unwrap();

    let terminals = processes(&data, "terminals");
    assert_eq!(terminals.len(), 1);
    crashes(terminals[0], "SEGV");
    until("the crash of the terminals arrives", ARRIVES, || {
        !of_program(&server, "terminals").is_empty()
    })
    .await;

    // The core cannot tell of its own end. The next one does.
    crashes(core.process.id(), "ABRT");
    until("the core has ended", LIMIT, || {
        core.process.try_wait().unwrap().is_some()
    })
    .await;
    assert!(of_program(&server, "core").iter().all(|one| !one.has_dump));
    let variables = [
        ("KANGENTIC_ERROR_REPORT_STAND_IN", OsStr::new(&address)),
        ("KANGENTIC_ERROR_REPORTING", OsStr::new("1")),
    ];
    let test_box = TestBox::here().unwrap();
    let folder = core.folder.path().to_owned();
    (core.process, core.window) = AgentRun::start_with(test_box, &folder, &variables).await;
    until("the crash of the core arrives", ARRIVES, || {
        of_program(&server, "core").iter().any(|one| one.has_dump)
    })
    .await;
    core.finish_run().await;

    for program in ["terminals", "core"] {
        let crashes = of_program(&server, program).into_iter();
        let crashes: Vec<_> = crashes.filter(|one| one.has_dump).collect();
        assert_eq!(crashes.len(), 1, "{program}");
        assert_eq!(crashes[0].event["level"], "fatal");
        assert_eq!(crashes[0].event["tags"]["event.environment"], "native");
        assert_eq!(
            crashes[0].event["user"]["id"], kept["clientId"],
            "{program}"
        );
    }
    for report in reports(&server) {
        println!("{}", report.event);
    }
    assert_nothing_of_the_user(&server, &folder);
    let left = fs::read_dir(data.join("crash-records")).unwrap().flatten();
    let left: Vec<_> = left.map(|entry| entry.file_name()).collect();
    assert!(left.is_empty(), "what arrived is still kept: {left:?}");
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn a_program_that_crashes_leaves_nothing_when_reports_are_off() {
    let server = StandIn::start();
    let mut core = start_with_marker(&server.address(), "0").await;
    let data = core.folder.path().join("data");
    until("the terminals have ended", LIMIT, || {
        let left = processes(&data, "terminals");
        // Rust has a handler of its own for this signal. The first one from outside only takes that away.
        for process in &left {
            crashes(*process, "SEGV");
        }
        left.is_empty()
    })
    .await;
    core.finish_run().await;
    assert!(server.requests().is_empty());
    assert!(!data.join("crash-records").exists());
}

/// Asks for what cannot be done.
#[cfg(feature = "devtools")]
async fn is_refused(core: &AgentRun, name: &str, fields: Value) {
    let fields = serde_json::value::to_raw_value(&fields).unwrap();
    // Some of it is answered with an error, and some with a word for the user.
    let _ = core.window.ask_by_name(name, fields).await.unwrap().await;
}

/// What a user has goes wrong in many places, and each has the marker: names, paths, a branch, a host, a script, what it
/// prints, the file of the board, and an error of the page. Then each program panics and crashes with it in its memory.
#[cfg(feature = "devtools")]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_day_of_failures_tells_nothing_of_the_user() {
    let server = StandIn::start();
    let mut core = start_with_marker(&server.address(), "1").await;
    let project = core.project().await;
    start_repository(&project.path);
    let project_folder = Path::new(&project.path);

    let error = json!({
        "name": OF_THE_USER, "message": format!("{OF_THE_USER} is no title"), "code": null, "errno": null, "syscall": null,
        "stack": format!("Error: {OF_THE_USER}\n    at go ({}/{OF_THE_USER}.js:4:9)", project.path),
    });
    let failed = json!({ "error": error, "tags": { "source": "render" }, "contexts": {}, "fingerprint": null });
    core.ask("window.failed", failed).await;

    let script = format!("echo {OF_THE_USER}; echo {OF_THE_USER} >&2; exit 3");
    let host = format!("http://{OF_THE_USER}.invalid/{OF_THE_USER}");
    let rows = [
        row(
            OF_THE_USER,
            "run_script",
            "enter",
            json!({ "script": script }),
        ),
        row(
            "Tell",
            "webhook",
            "enter",
            json!({ "url": host, "method": "POST", "headers": {}, "body": OF_THE_USER }),
        ),
    ];
    core.give_rows("Testing", &rows).await;
    let task = core.new_task(OF_THE_USER).await;
    core.move_to(&task, "Testing").await;

    let settings = json!({ "git": { "worktreesEnabled": true, "initScript": script } });
    is_refused(&core, "config:setProject", json!({ "overrides": settings })).await;
    let to_do = core.column("To Do").await;
    let executing = core.column("Executing").await;
    for base in ["main", OF_THE_USER] {
        let input = json!({ "title": OF_THE_USER, "description": OF_THE_USER, "swimlane_id": to_do, "baseBranch": base,
            "useWorktree": true, "customBranchName": format!("{OF_THE_USER}/{base}") });
        let asked = json!({ "input": input, "projectId": null });
        let made = core.ask("task:create", asked).await;
        let input = json!({ "taskId": made["id"], "targetSwimlaneId": executing });
        is_refused(
            &core,
            "task:move",
            json!({ "input": input, "projectId": null }),
        )
        .await;
    }
    let input = json!({ "taskId": OF_THE_USER, "targetSwimlaneId": OF_THE_USER });
    is_refused(
        &core,
        "task:move",
        json!({ "input": input, "projectId": null }),
    )
    .await;
    let nowhere = format!("/{OF_THE_USER}/{OF_THE_USER}");
    is_refused(&core, "project:openByPath", json!({ "path": nowhere })).await;
    is_refused(
        &core,
        "git:diffFiles",
        json!({ "input": { "worktreePath": nowhere, "projectPath": nowhere } }),
    )
    .await;
    fs::write(
        project_folder.join("kangentic.json"),
        format!("{{ {OF_THE_USER}"),
    )
    .unwrap();
    // A database that lost a table, and a folder where the settings and the files of a session belong.
    let database = format!("data/projects/{}.db", project.id);
    let database = Connection::open(core.folder.path().join(database)).unwrap();
    database.busy_timeout(LIMIT).unwrap();
    database
        .execute_batch("ALTER TABLE backlog_tasks RENAME TO gone")
        .unwrap();
    drop(database);
    is_refused(&core, "backlog:list", json!({ "projectId": null })).await;
    let settings = core.folder.path().join("data/config.json");
    fs::remove_file(&settings).unwrap();
    fs::create_dir_all(settings.join(OF_THE_USER)).unwrap();
    is_refused(
        &core,
        "config:set",
        json!({ "config": { "theme": "light" } }),
    )
    .await;
    // Time for the file to be seen, and for the scripts to end.
    sleep(Duration::from_secs(10)).await;

    let folder = core.folder.path().join("data/fail-now");
    fs::create_dir_all(&folder).unwrap();
    // The core is the last, because the others are its own.
    for (program, way) in [
        ("search-worker", "panic"),
        ("terminals", "panic"),
        ("core", "panic"),
        ("search-worker", "access"),
        ("terminals", "full-stack"),
    ] {
        let asked = folder.join(program);
        fs::write(&asked, format!("{way} {OF_THE_USER}")).unwrap();
        until(program, ARRIVES, || !asked.exists()).await;
    }
    let is_crash = |program: &str| of_program(&server, program).iter().any(|one| one.has_dump);
    let panicked = |program: &str| {
        of_program(&server, program)
            .iter()
            .any(|one| one.event["fingerprint"][0] == "panic")
    };
    // A panic of the core is held for a moment, until it is clear that the core goes on. So wait for it too.
    until(
        "both dumps and the panic of the core arrive",
        ARRIVES,
        || is_crash("search-worker") && is_crash("terminals") && panicked("core"),
    )
    .await;
    core.finish_run().await;

    for report in reports(&server) {
        println!("{}", report.event);
    }
    let sources: std::collections::BTreeSet<String> = reports(&server)
        .iter()
        .filter_map(|report| Some(report.event["tags"]["source"].as_str()?.to_owned()))
        .collect();
    println!("the sources of what arrived: {sources:?}");
    assert!(sources.contains("render"), "{sources:?}");
    assert!(sources.len() > 2, "{sources:?}");
    for program in ["search-worker", "terminals", "core"] {
        assert!(panicked(program), "{program}");
    }
    assert_nothing_of_the_user(&server, core.folder.path());
}

/// A build for developers fails when a file says so (`program/src/failures/on_purpose.rs`).
#[cfg(feature = "devtools")]
#[tokio::test]
#[ignore = "needs the VM"]
async fn a_thousand_panics_are_one_report_and_a_count() {
    let server = StandIn::start();
    let mut core = start_with_marker(&server.address(), "1").await;
    let folder = core.folder.path().join("data/fail-now");
    fs::create_dir_all(&folder).unwrap();
    for program in ["core", "terminals"] {
        let asked = format!("a-thousand-panics {OF_THE_USER}");
        fs::write(folder.join(program), asked).unwrap();
    }
    let panics = |program: &str| {
        let mut all = of_program(&server, program);
        all.retain(|one| {
            one.event["tags"]["part"].is_string() && one.event["fingerprint"][0] == "panic"
        });
        all
    };
    until("both arrive", ARRIVES, || {
        !panics("core").is_empty() && !panics("terminals").is_empty()
    })
    .await;
    core.finish_run().await;
    for program in ["core", "terminals"] {
        let all = panics(program);
        let counted = all
            .iter()
            .filter(|one| one.event["tags"]["repeated"].is_string());
        println!("{program}: {} reports", all.len());
        assert_eq!(all.len() - counted.count(), 1, "{program}");
    }
    assert!(server.requests().len() < 50);
    assert_nothing_of_the_user(&server, core.folder.path());
}
