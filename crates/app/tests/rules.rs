//! Reads the source of all crates for what a rule in `.claude/rules/` forbids and no compiler sees. Each test names
//! its rule. The parts here read text alone, so none of them starts anything.
//! `src/main.rs` has them. A test program of their own would make Cargo compile the whole app once more beside its tests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(file: &str) -> String {
    let path = crates().join(file);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Folders whose code only tests and example pages run.
const NOT_THE_APP: [&str; 7] = [
    "tests",
    "testing",
    "test_support",
    "recordings",
    "fixtures",
    "examples",
    "target",
];

/// The code of a file that the app runs: no comments, and no item that only tests have. `rustfmt` ends an item at the depth
/// it began.
fn code_of(text: &str) -> String {
    let depth = |line: &str| line.len() - line.trim_start().len();
    let mut lines = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"));
    let mut code = Vec::new();
    while let Some(line) = lines.next() {
        if line.trim() == "#[cfg(test)]" {
            lines.find(|item| depth(item) == depth(line) && item.ends_with([';', ',', '}']));
        } else {
            code.push(line);
        }
    }
    code.join("\n")
}

/// `rust-screens.md`: a logic edit empties it in an open page, so a shortcut acts while it is being recorded.
#[test]
fn no_screen_keeps_its_state_where_a_live_update_resets_it() {
    // What is found out again when it is empty is no state.
    const ASKED_AGAIN: [&str; 1] = ["renderer/hooks/src/format/datetime.rs"];
    let mut files = Vec::new();
    for folder in ["renderer", "app/src/screen"] {
        sources(&crates().join(folder), &mut files);
    }
    let resets = files
        .iter()
        .filter(|(_, code)| code.contains("thread_local!"));
    let resets: Vec<&str> = resets.map(|(file, _)| file.as_str()).collect();
    assert_eq!(resets, ASKED_AGAIN, "take a `GlobalSignal`");
}

#[test]
fn only_what_tests_alone_have_is_left_out() {
    let text = "use one;\n#[cfg(test)]\nuse two;\n// three\nimpl Four {\n    #[cfg(test)]\n    #[must_use]\n    fn five() {\n        six();\n    }\n\n    fn seven() {}\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n}\nfn eight() {}\n";
    assert_eq!(
        code_of(text),
        "use one;\nimpl Four {\n\n    fn seven() {}\n}\n\nfn eight() {}"
    );
}

/// Every source file of the app under `folder`, as its path below `crates/` and its code.
fn sources(folder: &Path, found: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if !NOT_THE_APP.contains(&name.as_str()) {
                sources(&path, found);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            let below = path.strip_prefix(crates()).unwrap();
            let below = below.to_string_lossy().replace('\\', "/");
            found.push((below, code_of(&fs::read_to_string(&path).unwrap())));
        }
    }
}

fn all_sources() -> Vec<(String, String)> {
    let mut found = Vec::new();
    sources(&crates(), &mut found);
    assert!(found.len() > 1_000, "only {} files were read", found.len());
    found
}

/// Without `cursor`, which is also a pointer, a place in a text and a page of a list.
const AGENTS: [&str; 14] = [
    "aider",
    "antigravity",
    "claude",
    "codex",
    "copilot",
    "droid",
    "gemini",
    "goose",
    "grok",
    "kilo",
    "kimi",
    "opencode",
    "qwen",
    "warp",
];

/// The code that may know an agent by its name: the adapters, and what they are built from.
const AGENTS_OWN: [&str; 5] = [
    "main/agent/adapters/",
    "main/agent/bridge/",
    "main/agent/common/",
    "main/agent/core/",
    "main/agent/launch/",
];

/// Where an agent's name is data that a user reads or that a file holds, and nothing branches on it.
const NAMES_AN_AGENT: [(&str, &str); 13] = [
    (
        "app/src/tooling/preview/data.rs",
        "the settings that a preview starts with",
    ),
    (
        "main/db/database/src/upkeep.rs",
        "a repair of rows that an old version wrote for this agent",
    ),
    ("devtools/main/src/seed/knowledge_graph.rs", "made-up data"),
    ("devtools/main/src/seed/usage_data.rs", "made-up data"),
    (
        "shared/content/src/artifacts/platforms.rs",
        "a website that artifacts come from, no agent",
    ),
    (
        "port-tools/repo-tools/src/docs/rules.rs",
        "a folder in the source of another program, which a page names",
    ),
    ("shared/types/src/artifacts.rs", "the same website"),
    (
        "shared/types/src/permissions.rs",
        "the agent a new project starts with",
    ),
    (
        "renderer/components/artifacts/src/artifacts/view/overview/artifacts_intro_card.rs",
        "the same website",
    ),
    (
        "renderer/components/artifacts/src/artifacts/view/overview/artifacts_overview.rs",
        "the same website",
    ),
    ("renderer/components/common/src/marks/data.rs", "the logos"),
    (
        "renderer/utils/board/src/format/agent_display_name.rs",
        "the names and pages that are shown",
    ),
    (
        "renderer/components/settings/panel/src/settings/settings_registry.rs",
        "words to search a setting by",
    ),
];

fn names_an_agent(code: &str) -> bool {
    AGENTS
        .iter()
        .any(|agent| code.contains(&format!("\"{agent}\"")))
}

/// `rust-agents.md`: what differs between agents is asked of the agent's adapter, and never decided by its name.
#[test]
fn no_code_outside_an_agents_own_crate_knows_an_agent_by_name() {
    assert!(names_an_agent("if agent == \"codex\" {"));
    let named: BTreeSet<String> = all_sources()
        .into_iter()
        .filter(|(file, code)| {
            !AGENTS_OWN.iter().any(|folder| file.starts_with(folder)) && names_an_agent(code)
        })
        .map(|(file, _)| file)
        .collect();
    let allowed: BTreeSet<String> = NAMES_AN_AGENT
        .iter()
        .map(|(file, _)| (*file).to_owned())
        .collect();
    let new: Vec<_> = named.difference(&allowed).collect();
    assert!(
        new.is_empty(),
        "these name an agent. Ask its adapter instead: {new:#?}"
    );
    let gone: Vec<_> = allowed.difference(&named).collect();
    assert!(
        gone.is_empty(),
        "these name no agent any more, so take them off the list: {gone:#?}"
    );
}

/// `rust-agents.md`: whether an agent waits or works is decided in one place.
#[test]
fn activity_states_are_sorted_in_one_place() {
    let sorts = |code: &str| {
        let code: String = code.split_whitespace().collect();
        [("Idle", "Permission"), ("Permission", "Idle")]
            .iter()
            .any(|(one, other)| {
                code.contains(&format!("ActivityState::{one}|ActivityState::{other}"))
                    || code.contains(&format!(
                        "Some(ActivityState::{one})|Some(ActivityState::{other})"
                    ))
            })
    };
    assert!(sorts(
        "ActivityState::Idle\n    | ActivityState::Permission => true"
    ));
    let found = all_sources().into_iter().filter(|(_, code)| sorts(code));
    let files: Vec<String> = found.map(|(file, _)| file).collect();
    assert_eq!(files, ["shared/domain/src/activity_engine.rs"]);
}

/// What can end a program: a call to the system, a limit of a job, a method of a child, or a tool that is started for it.
const ENDS: [&str; 17] = [
    "TerminateProcess(",
    "TerminateJobObject(",
    "KILL_ON_JOB_CLOSE",
    "GenerateConsoleCtrlEvent(",
    "ClosePseudoConsole(",
    "libc::kill(",
    "killpg(",
    "SYS_kill",
    "rustix::process::kill",
    "SYS_pidfd_send_signal",
    "kill_on_drop(",
    "start_kill(",
    "kill_with(",
    "\"taskkill",
    "(\"kill\"",
    "(\"pkill",
    "Stop-Process",
];

/// Where a program is ended, and why it can be no program of somebody else. The door is `Fence` of `run-guard`. Each of the others
/// holds what it ends since it started it.
const ENDS_A_PROGRAM: [(&str, &str, &str); 23] = [
    (
        "main/updates/src/system.rs",
        ".kill()",
        "the handle of its own unpack, once its time is over",
    ),
    (
        "shared/run-guard/src/fence/unix.rs",
        "libc::kill(",
        "the door",
    ),
    (
        "shared/run-guard/src/fence/unix.rs",
        "SYS_pidfd_send_signal",
        "the door",
    ),
    (
        "shared/run-guard/src/fence/windows.rs",
        "TerminateProcess(",
        "the door",
    ),
    (
        "shared/run-guard/src/fence/windows.rs",
        "KILL_ON_JOB_CLOSE",
        "the job of a preview",
    ),
    (
        "main/activity-engine/tracking/src/background_shell/process_table.rs",
        "kill_on_drop(",
        "the handle of its own tool",
    ),
    (
        "main/agent/common/src/process.rs",
        "\"taskkill",
        "a line that only doubles write down",
    ),
    (
        "main/agent/common/src/process/system.rs",
        "\"taskkill",
        "the names that the real one refuses to start",
    ),
    (
        "main/agent/common/src/process/system.rs",
        "libc::kill(",
        "signal 0, which only asks",
    ),
    (
        "main/agent/common/src/process/windows.rs",
        "KILL_ON_JOB_CLOSE",
        "a job for its own children",
    ),
    (
        "app/src/tooling/preview/children.rs",
        "KILL_ON_JOB_CLOSE",
        "a job for its own builders",
    ),
    (
        "app/src/tooling/preview/children.rs",
        ".kill()",
        "the handle of its own builder",
    ),
    (
        "app/src/tooling/preview/supervisor.rs",
        ".kill()",
        "the handle of its own window",
    ),
    (
        "main/transcription/src/client/process.rs",
        "kill_on_drop(",
        "the handle of its own worker",
    ),
    (
        "main/transcription/src/client/process.rs",
        "start_kill(",
        "the handle of its own worker",
    ),
    (
        "main/retrieval/embedder/src/embedder/process.rs",
        "kill_on_drop(",
        "the handle of its own worker",
    ),
    (
        "main/retrieval/embedder/src/embedder/process.rs",
        "start_kill(",
        "the handle of its own worker",
    ),
    (
        "main/retrieval/worker/src/launcher.rs",
        "kill_on_drop(",
        "the handle of its own worker",
    ),
    (
        "main/retrieval/worker/src/launcher.rs",
        "start_kill(",
        "the handle of its own worker",
    ),
    (
        "main/git/core/src/process/zombie_reaper.rs",
        "\"taskkill",
        "what the log says when `end_tree` failed",
    ),
    (
        "main/pty/host/src/system_terminals/console_library.rs",
        "ClosePseudoConsole(",
        "reaches only what runs in its own console, the built-in one and the newer",
    ),
    (
        "main/pty/output/src/process_tag/readers/tool.rs",
        ".kill()",
        "the handle of its own tool",
    ),
    (
        "main/remote/link/src/system_programs/job.rs",
        "KILL_ON_JOB_CLOSE",
        "a job for its own children",
    ),
];

/// The files of that list where one of them stands more than once. A new one beside them needs a look too.
const ENDS_MORE_THAN_ONCE: [(&str, &str, usize); 8] = [
    ("main/agent/common/src/process/system.rs", "\"taskkill", 2),
    (
        "main/agent/common/src/process/windows.rs",
        "KILL_ON_JOB_CLOSE",
        2,
    ),
    (
        "app/src/tooling/preview/children.rs",
        "KILL_ON_JOB_CLOSE",
        2,
    ),
    ("app/src/tooling/preview/supervisor.rs", ".kill()", 2),
    (
        "main/git/core/src/process/zombie_reaper.rs",
        "\"taskkill",
        3,
    ),
    (
        "main/remote/link/src/system_programs/job.rs",
        "KILL_ON_JOB_CLOSE",
        2,
    ),
    ("shared/run-guard/src/fence/unix.rs", "libc::kill(", 4),
    (
        "shared/run-guard/src/fence/windows.rs",
        "KILL_ON_JOB_CLOSE",
        3,
    ),
];

/// What ends a program in this code, and how often.
fn ends_in(code: &str) -> Vec<(&'static str, usize)> {
    let counted = |end| (end, code.matches(end).count());
    let mut found: Vec<_> = ENDS
        .into_iter()
        .map(counted)
        .filter(|(_, count)| *count > 0)
        .collect();
    // Elsewhere it is a method of the port's own, which leads to one of the above.
    let has_children = code.contains("std::process::") || code.contains("tokio::process::");
    if has_children && code.contains(".kill()") {
        found.push(counted(".kill()"));
    }
    found
}

/// Other agents run on a developer's computer too, so a program is ended through the fence, which asks the
/// system whether it is one of ours.
#[test]
fn a_program_is_ended_through_the_fence_or_by_whoever_holds_it() {
    assert_eq!(
        ends_in("use std::process::Child;\nunsafe { TerminateProcess(it, 1) };\nchild.kill()"),
        [("TerminateProcess(", 1), (".kill()", 1)]
    );
    assert_eq!(
        ends_in("Command::new(\"taskkill.exe\");\nrun(\"taskkill\")"),
        [("\"taskkill", 2)]
    );
    let found: BTreeMap<(String, &str), usize> = all_sources()
        .into_iter()
        .flat_map(|(file, code)| {
            let ends = ends_in(&code).into_iter();
            ends.map(move |(end, count)| ((file.clone(), end), count))
        })
        .collect();
    let mut allowed: BTreeMap<(String, &str), usize> = ENDS_A_PROGRAM
        .iter()
        .map(|(file, end, _)| (((*file).to_owned(), *end), 1))
        .collect();
    for (file, end, count) in ENDS_MORE_THAN_ONCE {
        let once = allowed.insert((file.to_owned(), end), count);
        assert_eq!(
            once,
            Some(1),
            "{file} has to stand in ENDS_A_PROGRAM with a reason"
        );
    }
    let new: Vec<_> = found
        .iter()
        .filter(|(end, count)| allowed.get(*end).is_none_or(|allowed| *count > allowed))
        .collect();
    assert!(
        new.is_empty(),
        "these can end a program past the fence. Use `Fence::here()` of `kangentic-run-guard`: {new:#?}"
    );
    let gone: Vec<_> = allowed
        .iter()
        .filter(|(end, count)| found.get(*end).is_none_or(|found| found < *count))
        .collect();
    assert!(
        gone.is_empty(),
        "these end nothing any more, or less often, so correct the lists: {gone:#?}"
    );
}

/// Doubles in a file of their own, which only tests build. `end_tree` of the trait writes the original's line for them.
const DOUBLES_OF_PROCESSES: [&str; 4] = [
    "main/agent/common/src/process/fake.rs",
    "main/git/core/src/test_support.rs",
    "main/pty/host/src/spawn/testing.rs",
    "main/pr/src/test_support.rs",
];

/// For each `impl Processes for ..` of the code, whether it has an `end_tree` of its own.
fn has_own_end_tree(code: &str) -> Vec<bool> {
    let depth = |line: &str| line.len() - line.trim_start().len();
    let is_one = |line: &str| {
        let item = line.trim_start().split_once(" for ");
        item.is_some_and(|(before, _)| {
            let name = before.rsplit([' ', ':']).next();
            before.starts_with("impl") && name == Some("Processes")
        })
    };
    let lines: Vec<&str> = code.lines().collect();
    let starts = lines.iter().enumerate().filter(|(_, line)| is_one(line));
    let own = starts.map(|(at, first)| {
        let block = lines[at + 1..].iter();
        !first.ends_with("{}")
            && block
                .take_while(|line| line.trim() != "}" || depth(line) != depth(first))
                .any(|line| line.trim_start().starts_with("fn end_tree("))
    });
    own.collect()
}

/// `end_tree` of the trait starts `taskkill`, which only a double may do. One that hands on to another has to hand this on too:
/// else it asks the real `spawn` for `taskkill`, which refuses, and nothing is ended.
#[test]
fn every_real_processes_ends_a_tree_by_itself() {
    let sample = "impl Processes for One {\n    fn spawn() {\n    }\n}\nimpl<Of> process::Processes for Two<Of> {\n    \
                  fn end_tree(&self) {\n    }\n}\nimpl OtherProcesses for Three {\n}\nimpl Processes for Four {}";
    assert_eq!(has_own_end_tree(sample), [false, true, false]);
    let real: BTreeMap<String, Vec<bool>> = all_sources()
        .into_iter()
        .filter(|(file, _)| !DOUBLES_OF_PROCESSES.contains(&file.as_str()))
        .map(|(file, code)| (file, has_own_end_tree(&code)))
        .filter(|(_, own)| !own.is_empty())
        .collect();
    for known in [
        "main/agent/common/src/process/system.rs",
        "main/core/src/developer/here.rs",
        "main/agent/common/src/elsewhere.rs",
        "main/agent/preview-limits/src/programs.rs",
        "main/git/worktrees/src/git/only_git.rs",
        "devtools/main/src/spawn_tracer.rs",
    ] {
        assert!(real.contains_key(known), "nothing was found in {known}");
    }
    let without: Vec<_> = real
        .iter()
        .filter(|(_, own)| own.contains(&false))
        .collect();
    assert!(
        without.is_empty(),
        "these need an `end_tree` of their own, which hands on to the one inside: {without:#?}"
    );
}

/// The fields of a column, read from its type.
fn column_fields() -> Vec<String> {
    let text = read("shared/types/src/swimlanes.rs");
    let start = text.find("pub struct Swimlane {").unwrap();
    let fields = &text[start..];
    let fields = &fields[..fields.find("\n}").unwrap()];
    let names = fields.lines().filter_map(|line| {
        let (name, _) = line.trim_start().strip_prefix("pub ")?.split_once(':')?;
        Some(name.to_owned())
    });
    let names: Vec<String> = names.collect();
    assert!(names.len() > 20, "{names:?}");
    names
}

/// Fields of a column that a team does not share, as the original's `SWIMLANE_FIELD_SHARING` has them.
const KEPT_ON_THIS_COMPUTER: [(&str, &str); 6] = [
    (
        "board_id",
        "the file says it by the list that a column stands in",
    ),
    ("auto_command", "retired: the column's automations have it"),
    (
        "auto_command_mode",
        "retired: the column's automations have it",
    ),
    (
        "position",
        "the order of the file is the order of the columns",
    ),
    ("is_ghost", "a state of this database, and no setting"),
    ("created_at", "a time of this database"),
];

/// Fields of a column that no tool sets, as the original's `MCP_UNEXPOSED_COLUMN_FIELDS` has them.
const NOT_FOR_TOOLS: [(&str, &str); 7] = [
    ("board_id", "a column stays on the board it was made on"),
    (
        "is_archived",
        "a change of Done must not take it off the board",
    ),
    ("role", "fixed when the column is made"),
    ("is_ghost", "a state, and no setting"),
    ("id", "a tool names a column by its name"),
    ("created_at", "written once"),
    (
        "position",
        "set as a column is made, and else an order of the whole board",
    ),
];

/// Whether the code has this field, and not only one whose name begins like it.
fn has_field(code: &str, field: &str) -> bool {
    let goes_on = |rest: &str| rest.starts_with(|next: char| next.is_alphanumeric() || next == '_');
    code.match_indices(field)
        .any(|(at, _)| !goes_on(&code[at + field.len()..]))
}

/// `rust-board-fields.md`: a new field of a column reaches the team's file, or somebody said why not.
#[test]
fn every_field_of_a_column_is_shared_or_has_a_reason() {
    let builder = code_of(&read("main/config/src/config/board/columns.rs"));
    // The first message is one entry of the file, made from four fields.
    let first_message = code_of(&read("shared/content/src/automations/first_message.rs"));
    let is_shared = |field: &str| {
        has_field(&builder, &format!("lane.{field}"))
            || (field.starts_with("first_message")
                && has_field(&first_message, &format!("column.{field}")))
    };
    assert!(!has_field("lane.name_of", "lane.name") && has_field("(lane.name)", "lane.name"));
    let is_kept = |field: &str| KEPT_ON_THIS_COMPUTER.iter().any(|(kept, _)| *kept == field);
    let fields = column_fields();
    for field in &fields {
        assert!(
            is_shared(field) || is_kept(field),
            "{field} has to be written to the board's file, or to stand in KEPT_ON_THIS_COMPUTER with a reason"
        );
    }
    for (kept, _) in KEPT_ON_THIS_COMPUTER {
        assert!(
            fields.iter().any(|field| field == kept),
            "a column has no field {kept}"
        );
    }
}

/// `rust-board-fields.md`: a tool can set what the settings can, or somebody said why not.
#[test]
fn every_field_of_a_column_is_for_tools_or_has_a_reason() {
    let tool = code_of(&read("main/agent/commands/src/columns.rs"));
    let update = &tool[tool.find("fn update_column").unwrap()..];
    for field in column_fields() {
        // Both the parts of a message are written as an automation.
        let is_set = has_field(update, &format!("updates.{field}")) || field == "auto_command";
        let is_left_out = NOT_FOR_TOOLS.iter().any(|(left_out, _)| *left_out == field);
        assert!(
            is_set != is_left_out,
            "{field} has to be a parameter of the column tools, or to stand in NOT_FOR_TOOLS with a reason"
        );
    }
}

/// Files of the app that only a build with the tools for developers has, as a whole. Their module is behind the feature.
const FOR_DEVELOPERS: [&str; 4] = [
    "main/core/src/developer.rs",
    "main/core/src/developer/",
    "main/core/src/retrieval/workers/developer.rs",
    "app/src/screen/developer.rs",
];

/// The program, its core and what the two are built from.
const OF_THE_PROGRAM: [&str; 10] = [
    "app/src/",
    "main/agent/no-agents/src/",
    "main/agent/preview-limits/src/",
    "main/app-traits/src/",
    "main/browser/window-panes/src/",
    "main/core/src/",
    "main/pty/session-access/src/",
    "main/remote/live/src/",
    "main/window-link/src/",
    "main/window/src/",
];

fn has_the_switch(code: &str) -> bool {
    code.contains("IS_DEV") || code.contains("feature = \"devtools\"")
}

/// `rust-dev-tools.md`: a shared file of the app that names the tools' crates has the one switch in it too.
#[test]
fn the_tools_for_developers_are_behind_their_feature() {
    let uses = |code: &str| code.contains("kangentic_devtools");
    let sources = all_sources();
    for folder in OF_THE_PROGRAM {
        let is_there = sources.iter().any(|(file, _)| file.starts_with(folder));
        assert!(is_there, "{folder} has moved");
    }
    let app: Vec<_> = sources
        .into_iter()
        .filter(|(file, _)| OF_THE_PROGRAM.iter().any(|folder| file.starts_with(folder)))
        .collect();
    assert!(
        app.iter()
            .any(|(file, code)| file == "main/core/src/developer/here.rs" && uses(code))
    );
    let open = app.iter().filter(|(file, code)| {
        uses(code)
            && !has_the_switch(code)
            && !FOR_DEVELOPERS.iter().any(|folder| file.starts_with(folder))
    });
    let open: Vec<_> = open.map(|(file, _)| file).collect();
    assert!(
        open.is_empty(),
        "ask `crate::dev::IS_DEV` before these use the tools: {open:#?}"
    );
}

/// What a debug build does in another way than a release, and why that is no tool for developers.
const DEBUG_BUILDS_DIFFER: [(&str, &str); 16] = [
    (
        "app/src/window.rs",
        "whether the app is packaged, and may install an update as it opens",
    ),
    (
        "main/core/src/startup/app_program.rs",
        "whether the app is packaged",
    ),
    (
        "main/core/src/dictation.rs",
        "what its worker writes goes to the console, which an installed app has not",
    ),
    ("main/updates/src/news.rs", "whether the app is packaged"),
    (
        "main/core/src/startup/passes.rs",
        "whether the app is packaged",
    ),
    (
        "main/core/src/retrieval/search.rs",
        "whether the app is packaged",
    ),
    (
        "main/core/src/remote/hosts.rs",
        "only an installed app waits for its host program after an update",
    ),
    ("app/src/main.rs", "a release opens no console"),
    (
        "main/browser/app-window/src/window.rs",
        "Tauri asks a runtime for the browser's own tools in a debug build alone",
    ),
    (
        "main/crash-reports/src/release.rs",
        "whether this build is a release, which alone reports by itself",
    ),
    (
        "main/program/src/place.rs",
        "the core and a preview run from copies, so Cargo can replace the program",
    ),
    (
        "main/config/src/databases/open.rs",
        "a thread that waits for the core with a database in its hands is an error of ours, which a user cannot mend",
    ),
    (
        "renderer/app/src/app/launch.rs",
        "the time of the first drawing",
    ),
    (
        "renderer/components/common/src/overlays/tooltip.rs",
        "a warning for who writes a tooltip",
    ),
    ("renderer/kit/src/live.rs", "live updates"),
    (
        "renderer/window-manager/src/store/window_store.rs",
        "a check of the tiles, which goes to the log",
    ),
];

/// `rust-dev-tools.md`: a debug build is no switch for the tools.
#[test]
fn debug_builds_differ_only_where_somebody_said_why() {
    let found = all_sources()
        .into_iter()
        .filter(|(_, code)| code.contains("debug_assertions"));
    let found: BTreeSet<String> = found.map(|(file, _)| file).collect();
    let listed = DEBUG_BUILDS_DIFFER
        .iter()
        .map(|(file, _)| (*file).to_owned());
    assert_eq!(
        found,
        listed.collect(),
        "a tool for developers asks `IS_DEV`. All else goes on the list with its reason"
    );
}

/// Each program and page that users have, with the file and the call by which it hears its own panics.
const PROGRAMS: [(&str, &str, &str); 3] = [
    ("app/src/main.rs", "app/src/main.rs", "failures::hear("),
    (
        "main/agent/core/src/bin/agent-hook.rs",
        "main/agent/core/src/hook/program.rs",
        "Hook::of_small_program(",
    ),
    (
        "main/browser/chromium/src/bin/kangentic-chromium.rs",
        "main/browser/chromium/src/helper/system.rs",
        "Hook::of_small_program(",
    ),
];

/// Those that report nothing, and why.
const REPORT_NOTHING: [(&str, &str); 2] = [
    (
        "renderer/artifact-page/src/main.rs",
        "a page in a Browser pane, and the original reports nothing of one",
    ),
    (
        "main/remote/host-program/src/main.rs",
        "it runs on another computer and writes its last words there, as the original's does",
    ),
];

/// `rust-error-reports.md`: a program that hears nothing of its own failures leaves no trace of them.
#[test]
fn every_program_hears_its_own_panics() {
    let sources: BTreeMap<_, _> = all_sources().into_iter().collect();
    let programs = sources
        .keys()
        .filter(|file| file.ends_with("/src/main.rs") || file.contains("/src/bin/"))
        .filter(|file| !file.starts_with("port-tools/"))
        .map(String::as_str);
    let listed = PROGRAMS.iter().map(|(file, ..)| *file);
    let listed = listed.chain(REPORT_NOTHING.iter().map(|(file, _)| *file));
    assert_eq!(
        programs.collect::<BTreeSet<_>>(),
        listed.collect(),
        "a new program hears its panics, or goes on the list with its reason"
    );
    for (program, file, call) in PROGRAMS {
        assert!(sources[file].contains(call), "{program} hears nothing");
    }
}

/// The window refuses a command that `build.rs` does not name or its page has no permission for. Only a log line says so.
// runs-here: it reads the text of two files.
#[test]
fn the_page_may_use_every_command_of_its_window() {
    let window = code_of(&read("app/src/window.rs"));
    let build = code_of(&read("app/build.rs"));
    let (_, handler) = window.split_once("generate_handler![").unwrap();
    let (commands, _) = handler.split_once("\n    ];").unwrap();
    let commands: Vec<&str> = commands
        .lines()
        .map(|line| line.trim().trim_end_matches(','))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.rsplit("::").next())
        .collect();
    assert!(commands.len() > 15, "{commands:?}");
    for command in commands {
        let permission = format!("\"allow-{}\"", command.replace('_', "-"));
        assert!(build.contains(&format!("\"{command}\"")), "{command}");
        assert!(window.contains(&permission), "{command}");
    }
}

/// The manifests below a folder. No crate lies inside another.
fn manifests(folder: &Path) -> Vec<PathBuf> {
    let own = folder.join("Cargo.toml");
    if own.is_file() {
        return vec![own];
    }
    let inside = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    inside
        .filter(|path| path.is_dir())
        .flat_map(|path| manifests(&path))
        .collect()
}

/// `rust-dev-tools.md`: nobody gets the tools without asking for them.
#[test]
fn no_crate_has_the_tools_for_developers_by_default() {
    let mut seen = 0;
    for manifest in manifests(&crates()) {
        let text = fs::read_to_string(manifest).unwrap();
        let features = text.split("\n[features]").nth(1).unwrap_or_default();
        let features = features.split("\n[").next().unwrap_or_default();
        // Another feature or a dependency that asks for it would bring the tools along unseen.
        let own = features.split_once("\ndevtools = [");
        let own = own.map_or("", |(_, own)| own.split(']').next().unwrap_or_default());
        let rest = if own.is_empty() {
            text.clone()
        } else {
            text.replacen(own, "", 1)
        };
        seen += usize::from(features.contains("\ndevtools = ["));
        // Dioxus has a feature of that name for its live updates.
        let asks = rest.lines().find(|line| {
            !line.starts_with("dioxus = ")
                && (line.contains("\"devtools\"") || line.contains("/devtools\""))
        });
        assert!(asks.is_none(), "{asks:?} in {text}");
    }
    assert!(seen > 3, "only {seen} crates have the feature");
}

/// Every crate that depends on one of these is built once for a preview and once for the tests. This is about the program. In
/// the page `kangentic-ui-settings-panel` has the feature too, and what is built on it is not looked at.
const BUILT_TWICE: [&str; 5] = [
    "kangentic-app",
    "kangentic-app-link",
    "kangentic-core",
    "kangentic-program",
    "kangentic-window-link",
];

/// Those that may: the program, its core, the two parts of the core that talk with the window, and the pages that show the app to a
/// browser.
const ON_TOP_OF_THEM: [&str; 8] = [
    "app",
    "main/browser/window-panes",
    "main/core",
    "main/program",
    "main/window",
    "main/window-link",
    "port-tools/demo-page",
    "port-tools/spec-page",
];

/// `rust-dev-tools.md`: a feature for the tools makes Cargo compile a crate twice, and all that is built on it.
#[test]
fn few_crates_are_built_on_those_with_the_tools_for_developers() {
    let mut found = BTreeSet::new();
    for manifest in manifests(&crates()) {
        let text = fs::read_to_string(&manifest).unwrap();
        // What only tests take from another crate is in no preview.
        let mut is_for_tests = false;
        let used: Vec<&str> = text
            .lines()
            .filter(|line| {
                if line.starts_with('[') {
                    is_for_tests = line.contains("dev-dependencies");
                }
                !is_for_tests
            })
            .collect();
        let depends = |name: &&str| {
            used.iter().any(|line| {
                line.strip_prefix(*name)
                    .is_some_and(|rest| rest.starts_with(['.', ' ']))
            })
        };
        if BUILT_TWICE.iter().any(depends) {
            let folder = manifest.parent().unwrap().strip_prefix(crates()).unwrap();
            found.insert(folder.to_string_lossy().replace('\\', "/"));
        }
    }
    assert_eq!(
        found,
        ON_TOP_OF_THEM.map(str::to_owned).into(),
        "take what you need from a crate below these, or let the app hand it in"
    );
}

/// The types of the app that stand for this trait, each with its file.
fn stand_for(name: &str, sources: &[(String, String)]) -> Vec<(String, String)> {
    let mut types = Vec::new();
    for (file, code) in sources {
        // A long one goes over more than one line.
        let code = code.split_whitespace().collect::<Vec<_>>().join(" ");
        for head in code.split("impl").skip(1) {
            let head = head.split('{').next().unwrap_or_default();
            let Some((before, of)) = head.split_once(" for ") else {
                continue;
            };
            if before.rsplit([' ', ':', '>']).next() == Some(name) {
                let of = of.split(" where ").next().unwrap_or_default();
                types.push((file.clone(), of.trim().to_owned()));
            }
        }
    }
    types
}

/// Every text file below a folder, by its place in the repository.
fn texts_below(folder: &Path, found: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            texts_below(&path, found);
        } else if let Ok(text) = fs::read_to_string(&path) {
            found.push((path.to_string_lossy().replace('\\', "/"), text));
        }
    }
}

/// `AGENTS.md`: analytics and error reports stay off in every build, a packaged one too. Every count and every report goes
/// out through one of these. A count has only the one that drops it. A report has a sender, which the core makes only
/// with an address, and no file of the repository gives one.
#[test]
fn no_build_can_send_what_a_user_does_or_what_broke() {
    let wrapped = "impl<Client: Sends>\n    crate::umami::UsageTransport\n    for Sender<Client>\nwhere\n    Client: Send,\n{\n}";
    let wrapped = [("a.rs".to_owned(), wrapped.to_owned())];
    let found = [("a.rs".to_owned(), "Sender<Client>".to_owned())];
    assert_eq!(stand_for("UsageTransport", &wrapped), found);
    let sources = all_sources();
    let usage = ("main/analytics/src/analytics/umami.rs", "UsageTransportOff");
    let dropped = (
        "main/analytics/src/analytics/error_reporting.rs",
        "ErrorSinkOff",
    );
    let sent = ("main/error-sender/src/sender.rs", "Sender");
    // It hands what the page caught to the core.
    let to_the_core = ("app/src/screen/reports.rs", "CoreReports");
    for (name, expected) in [
        ("UsageTransport", vec![usage]),
        ("ErrorSink", vec![dropped, sent]),
        ("ErrorService", vec![to_the_core]),
    ] {
        let found: BTreeSet<_> = stand_for(name, &sources).into_iter().collect();
        let expected = expected.into_iter();
        let expected = expected.map(|(file, of)| (file.to_owned(), of.to_owned()));
        assert_eq!(found, expected.collect(), "a sender of {name}");
    }
    let naming = |word: &str| {
        let with = sources.iter().filter(|(_, code)| code.contains(word));
        with.map(|(file, _)| file.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(
        naming("kangentic_error_sender"),
        ["main/core/src/reports.rs"]
    );
    // `release.rs` reads it when a program is built. What builds one has to be told it, and nothing here tells.
    const ADDRESS: &str = "KANGENTIC_ERROR_REPORT_ADDRESS";
    assert_eq!(naming(ADDRESS), ["main/crash-reports/src/release.rs"]);
    let repository = crates().join("..");
    let mut builders = Vec::new();
    for folder in [".github", ".cargo", "scripts", "build"] {
        texts_below(&repository.join(folder), &mut builders);
    }
    for file in ["Cargo.toml", "package.json", "crates/app/build.rs"] {
        let text = fs::read_to_string(repository.join(file)).unwrap();
        builders.push((file.to_owned(), text));
    }
    assert!(builders.len() > 50, "only {} files", builders.len());
    // The workflow of a release takes it from the settings of the one repository that it runs in. What it builds has the
    // released identity, which compiles nowhere else, and the script only asks whether an address is there. A list of names
    // can hold no address.
    let named = builders.iter().flat_map(|(file, text)| {
        let name = file.rsplit('/').next().unwrap_or(file);
        let lines = text.lines().map(str::trim);
        let naming = lines.filter(|line| line.contains(ADDRESS));
        naming.map(move |line| {
            let is_name = |word: &str| word.chars().all(|sign| matches!(sign, 'A'..='Z' | '_'));
            match line.split_once(": ") {
                Some((list, names)) if names.split(' ').all(is_name) => (name, list),
                _ => (name, line),
            }
        })
    });
    let known = [
        (
            "port-release.mjs",
            "KANGENTIC_ERROR_REPORT_ADDRESS: 'the address that the app sends its error reports to',",
        ),
        (
            "rust-release.yml",
            "KANGENTIC_ERROR_REPORT_ADDRESS: ${{ vars.KANGENTIC_ERROR_REPORT_ADDRESS }}",
        ),
        ("rust-release.yml", "PORT_BOX_HANDS_ON"),
    ];
    assert_eq!(named.collect::<BTreeSet<_>>(), BTreeSet::from(known));
}

/// What a program here can reach another computer with, over the network or from the page.
const REACHES_THE_NETWORK: [&str; 12] = [
    "reqwest",
    "hyper",
    "tungstenite",
    "std::net",
    "tokio::net",
    "TcpStream",
    "UdpSocket",
    "RelayHttp",
    "fetch_with",
    "send_beacon",
    "WebSocket",
    "XmlHttpRequest",
];

fn reaches_the_network(code: &str) -> Vec<&'static str> {
    let names = REACHES_THE_NETWORK.into_iter();
    names.filter(|name| code.contains(name)).collect()
}

/// A launch that failed and every other report end in the log of this computer. So neither what takes a report nor what
/// writes the log has a way to another computer.
#[test]
fn what_takes_a_report_or_writes_the_log_reaches_no_other_computer() {
    let sends = "let _ = reqwest::Client::new().post(address);";
    assert_eq!(reaches_the_network(sends), ["reqwest"]);
    // A client that the workspace has under another name would not be seen.
    let workspace = read("../Cargo.toml");
    for client in ["reqwest", "hyper", "tokio-tungstenite"] {
        assert!(workspace.contains(&format!("\n{client} = ")), "{client}");
        assert!(!reaches_the_network(client).is_empty(), "{client}");
    }

    let sources = all_sources();
    let mut takes = BTreeSet::new();
    for name in [
        "LaunchReports",
        "Telemetry",
        "ErrorReports",
        "FailureLog",
        "MessageReports",
    ] {
        let found = stand_for(name, &sources);
        assert!(!found.is_empty(), "nothing takes {name}");
        takes.extend(found.into_iter().map(|(file, _)| file));
    }
    let of_the_log = ["tracing_subscriber", "set_global_default"];
    let logs = sources
        .iter()
        .filter(|(_, code)| of_the_log.iter().any(|name| code.contains(name)));
    takes.extend(logs.map(|(file, _)| file.clone()));
    for file in [
        "main/core/src/outside.rs",
        "main/core/src/log.rs",
        "main/diagnostics/src/logs/log_mirror.rs",
        "main/pty/sessions/src/reports/launch.rs",
    ] {
        assert!(takes.contains(file), "{file} is not looked at");
    }
    for (file, code) in sources.iter().filter(|(file, _)| takes.contains(file)) {
        let found = reaches_the_network(code);
        assert!(found.is_empty(), "{file} has {found:?}");
    }
}

/// Every window hears that a publish ended, and only the main one says so in a notice. A window of its own that said it too
/// would show the same notice a second time.
#[test]
fn only_the_main_window_says_that_a_publish_ended() {
    let sources = all_sources();
    let has = |text: &str| {
        let with = sources.iter().filter(|(_, code)| code.contains(text));
        with.map(|(file, code)| (file.as_str(), code.matches(text).count()))
            .collect::<Vec<_>>()
    };
    let notices = "renderer/components/artifacts/src/artifacts/publish_toasts.rs";
    // Where it is made, and the one answer that shows it.
    let shows = [("app/src/screen/between/views.rs", 1), (notices, 1)];
    assert_eq!(sorted(has("toast_publish_ended(")), shows);
    assert_eq!(has("publish_ended_toast("), [(notices, 2)]);
    let main_window = "renderer/app/src/app/notices.rs";
    assert_eq!(has(".publish_ended("), [(main_window, 1)]);
}

fn sorted<T: Ord>(mut list: Vec<T>) -> Vec<T> {
    list.sort_unstable();
    list
}

/// One place installs a new version. It gets no file but one that the download has compared with the sum of the release, and where a
/// system knows who signed a program, it asks that before it hands the file over.
#[test]
fn one_engine_installs_a_new_version_and_asks_who_signed_it() {
    let sources = all_sources();
    let engine = ("main/updates/src/engine.rs".to_owned(), "Engine".to_owned());
    assert_eq!(stand_for("UpdateEngine", &sources), [engine]);
    for (file, asks) in [
        // Nobody else can make one, because what is in it is private.
        ("download.rs", "pub struct CheckedFile(PathBuf);"),
        ("install/windows.rs", ".signer_of(file.path())"),
        ("install/mac.rs", "check_signer(programs, app, &new)?;"),
    ] {
        let file = format!("main/updates/src/{file}");
        let (_, code) = sources.iter().find(|(name, _)| *name == file).unwrap();
        assert!(code.contains(asks), "{file} has no {asks}");
    }
}

/// `contextIsolation` and the preload script of the original keep a web page from the core. Here Tauri answers only its own web
/// views, and of those only the windows with the app's page. A Browser pane, which also shows saved pages, is none of Tauri's.
#[test]
fn only_the_windows_of_the_app_may_ask_the_core() {
    let sources = all_sources();
    let uses = |text: &str| {
        let with = sources.iter().filter(|(_, code)| code.contains(text));
        with.map(|(file, code)| (file.as_str(), code.matches(text).count()))
            .collect::<Vec<_>>()
    };
    let window = "app/src/window.rs";
    for text in [
        ".permission(\"allow-core-request\")",
        "CapabilityBuilder::new(",
        // The address of the live updates, in a program that was started for them.
        ".remote(format!(\"{url}*\"))",
        "\"core_request\" {",
    ] {
        assert_eq!(uses(text), [(window, 1)], "{text}");
    }
    let of_window = &sources.iter().find(|(file, _)| file == window).unwrap().1;
    let live = "Shows::Server(address) | Shows::Pages(address) => {";
    let (before, after) = of_window.split_once(live).unwrap();
    assert!(!before.contains(".remote("));
    assert!(after.trim_start().starts_with("let url = Url::parse("));
    // A page of the web is drawn by these two, without Tauri.
    for crate_of_pages in ["pane", "chromium"] {
        let manifest = read(&format!("main/browser/{crate_of_pages}/Cargo.toml"));
        let (_, needs) = manifest.split_once("\n[dependencies]").unwrap();
        let (needs, _) = needs.split_once("dev-dependencies]").unwrap();
        assert!(!needs.contains("tauri"), "{crate_of_pages} takes Tauri");
    }
}

/// The setters by which one part hands another what it needs: `set_` and a value that is called or that can be missing.
fn slots_in(code: &str) -> Vec<String> {
    let takes = ["Option<", "impl Fn", "Arc<dyn", "Rc<dyn", "Box<dyn"];
    let code = code.split_whitespace().collect::<Vec<_>>().join(" ");
    let setters = code.split("pub fn set_").skip(1).filter_map(|rest| {
        let (name, parameters) = rest.split_once('(')?;
        let parameters = parameters.trim_start().strip_prefix("&self,")?;
        let (_, kind) = parameters.split_once(':')?;
        let kind = kind.trim_start();
        // A value that can be missing is one of the user's when it is a number or a text.
        let is_plain = ["Option<u", "Option<f", "Option<String", "Option<&"]
            .iter()
            .any(|plain| kind.starts_with(plain));
        // What is called can have a type with a name of its own.
        let is_called = name.starts_with("on_");
        (is_called || !is_plain && takes.iter().any(|take| kind.starts_with(take)))
            .then(|| format!("set_{name}"))
    });
    setters.collect()
}

/// How often the code calls it. Its own `fn` line is no call.
fn calls_of(code: &str, setter: &str) -> usize {
    let called = |before: &str| {
        !before.ends_with("fn ")
            && !before.ends_with(|last: char| last.is_alphanumeric() || last == '_')
    };
    let call = format!("{setter}(");
    code.match_indices(&call)
        .filter(|(at, _)| called(&code[..*at]))
        .count()
}

/// A part that waits for another one works without it, only worse, so nobody sees that the two were never connected. And
/// the second of two calls takes away what the first one gave.
#[test]
fn what_one_part_needs_of_another_is_handed_in_once() {
    assert_eq!(
        slots_in(
            "pub fn set_stop(&self, stop: Option<Stop>) {}\npub fn set_name(&self, name: Option<String>) {}"
        ),
        ["set_stop"]
    );
    assert_eq!(
        slots_in("pub fn set_on_end(&self, on_end: OnEnd) {}"),
        ["set_on_end"]
    );
    assert_eq!(
        calls_of(
            "pub fn set_stop(&self) {}\nit.set_stop(None);\nreset_stop(1)",
            "set_stop"
        ),
        1
    );
    // Only the tests of `running.rs` start the app with it.
    let sources: Vec<_> = all_sources()
        .into_iter()
        .filter(|(file, _)| {
            file != "main/startup/src/running.rs" && !file.ends_with("test_support.rs")
        })
        .collect();
    let mut slots = BTreeMap::<String, usize>::new();
    for (_, code) in sources.iter().filter(|(file, _)| file.starts_with("main/")) {
        for slot in slots_in(code) {
            *slots.entry(slot).or_default() += 1;
        }
    }
    assert!(slots.len() > 20, "only {} were found", slots.len());
    let calls_below = |folder: &str, slot: &str| -> usize {
        let here = sources.iter().filter(|(file, _)| file.starts_with(folder));
        here.map(|(_, code)| calls_of(code, slot)).sum()
    };
    let never: BTreeSet<&str> = slots
        .keys()
        .filter(|slot| calls_below("", slot) == 0)
        .map(String::as_str)
        .collect();
    assert!(
        never.is_empty(),
        "only tests call these, so the app runs without them: {never:?}"
    );
    // Two setters with one name belong to two parts.
    let twice: Vec<_> = slots
        .iter()
        .filter(|(slot, parts)| {
            let calls = OF_THE_PROGRAM.map(|folder| calls_below(folder, slot));
            calls.iter().sum::<usize>() > **parts
        })
        .collect();
    assert!(
        twice.is_empty(),
        "the second call replaces the first: {twice:#?}"
    );
}

/// Where a missing file is told from others by the kind of the error, and why it may be there.
const TOLD_BY_KIND: [(&str, &str); 9] = [
    ("app/src/tooling/clean/builds.rs", "a tool for developers"),
    (
        "app/src/tooling/preview/kept_page.rs",
        "a tool for developers",
    ),
    (
        "devtools/main/src/seed/git_changes.rs",
        "a tool for developers",
    ),
    (
        "main/remote/link/src/helper/host_files.rs",
        "runs on a host, which is no Windows",
    ),
    (
        "shared/run-guard/src/lib.rs",
        "goes on to the parent, and refuses when the root is not there either",
    ),
    (
        "port-tools/repo-tools/src/public_scan.rs",
        "a tool for developers, which says so when it goes on without the list",
    ),
    ("shared/core-link/src/endpoint/unix.rs", "never on Windows"),
    (
        "shared/core-link/src/endpoint/windows.rs",
        "only says that no core answers, and the next try reads the file again",
    ),
    (
        "shared/domain/src/missing_file.rs",
        "the place that decides",
    ),
];

/// Rust says `NotFound` for a network share that does not answer too, and Node does not. Whoever takes that for a missing file
/// writes an empty one over it, or deletes its copy elsewhere.
#[test]
fn a_lost_network_share_is_not_taken_for_a_missing_file() {
    let mut found = BTreeSet::new();
    for (file, code) in all_sources() {
        let code: String = code.split_whitespace().collect();
        if ["==", "!="].iter().any(|sign| {
            ["", "io::", "std::io::"]
                .iter()
                .any(|path| code.contains(&format!("kind(){sign}{path}ErrorKind::NotFound")))
        }) {
            found.insert(file);
        }
    }
    let allowed: BTreeSet<String> = TOLD_BY_KIND
        .iter()
        .map(|(file, _)| (*file).to_owned())
        .collect();
    assert_eq!(
        found, allowed,
        "`is_not_found` of `shared-domain` tells them apart"
    );
}

/// The names of the functions in the block that begins at `head`.
fn functions_after(code: &str, head: &str) -> BTreeSet<String> {
    let (_, block) = code.split_once(head).unwrap();
    let block = block.split("\n}\n").next().unwrap();
    block
        .split("fn ")
        .skip(1)
        .filter_map(|rest| rest.split_once('(').map(|(name, _)| name.to_owned()))
        .collect()
}

/// Each of these has a harmless answer of its own. So an agent's answer that is not passed on is missed by nobody: on an SSH
/// host three agents ran without their hooks.
#[test]
fn a_terminal_hears_all_that_an_agent_can_answer() {
    let read = |file: &str| {
        let text = std::fs::read_to_string(crates().join(file)).unwrap();
        text.replace("\r\n", "\n")
    };
    let side = read("main/agent/bridge/src/session_side.rs");
    for (file, name) in [
        ("main/pty/lifecycle/src/agent_parser.rs", "AgentParser"),
        ("main/pty/sessions/src/agent.rs", "SessionAgent"),
    ] {
        let asked = functions_after(&read(file), &format!("pub trait {name}"));
        let passed_on = functions_after(&side, &format!("impl {name} for SessionSide"));
        assert!(asked.len() > 10, "{name}: {asked:?}");
        let missing: Vec<_> = asked.difference(&passed_on).collect();
        // The hooks run the app's own program, and no Node.js.
        let known: &[&str] = match name {
            "AgentParser" => &["hooks_run_node"],
            _ => &[],
        };
        assert_eq!(missing, known, "{name}");
    }
}
