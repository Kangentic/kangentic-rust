//! `opencode-hook-manager.test.ts` and `opencode-hook-load-evidence.test.ts`.

use std::io;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_opencode::opencode::*;
use kangentic_agent_opencode::spawn::SpawnOptions;
use kangentic_shared_types::SessionIdHookLoadEvidence;
use serde_json::{Value, json};

use crate::bench::Bench;
use crate::log::Log;
use crate::opencode::builder;

const PROJECT: &str = "/projects/my-app";
const WORKTREE: &str = "/projects/my-app/.kangentic/worktrees/task-a";
const V1: &str = "/projects/my-app/.opencode/plugins/kangentic-activity.js";
const LEGACY: &str = "/projects/my-app/.opencode/plugins/kangentic-activity.mjs";
const V2: &str = "/projects/my-app/.opencode/plugins/kangentic-activity/index.js";
const EXCLUDE: &str = "/projects/my-app/.git/info/exclude";
const EARLIER_BUILD: &str = "// kangentic-activity\n// earlier build\n";
const USERS_OWN: &str = "// the user's own plugin\nexport const Mine = async () => ({});\n";

const PLUGINS: [(&str, &str); 2] = [
    (
        OPENCODE_1_PLUGIN,
        include_str!(
            "../../../../../../../src/main/agent/adapters/opencode/plugin/kangentic-activity.mjs"
        ),
    ),
    (
        OPENCODE_2_PLUGIN,
        include_str!(
            "../../../../../../../src/main/agent/adapters/opencode/plugin/kangentic-activity-v2.mjs"
        ),
    ),
];

struct Project(Bench);

impl Project {
    fn new() -> Self {
        let bench = Bench::new(Platform::Linux, Environment::new());
        for (name, contents) in PLUGINS {
            let packaged = format!("/app/plugins/opencode/{name}.mjs");
            bench.disk.put(&packaged, contents);
        }
        bench.disk.put_folder(PROJECT);
        Self(bench)
    }

    fn with_git() -> Self {
        let project = Self::new();
        project
            .0
            .disk
            .put("/projects/my-app/.git/HEAD", "ref: refs/heads/main\n");
        project
    }

    fn build(&self, open_code_2: bool) {
        let folders = &self.0.services.plugins;
        build_hooks(
            &*self.0.disk,
            Platform::Linux,
            folders,
            PROJECT,
            open_code_2,
        );
    }

    fn remove(&self) {
        remove_hooks(&*self.0.disk, Platform::Linux, PROJECT);
    }

    fn holds(&self, path: &str) -> bool {
        self.0.disk.exists(path)
    }

    fn text(&self, path: &str) -> String {
        self.0.disk.read_text(path).unwrap()
    }

    fn has_plugin_folder(&self) -> bool {
        self.holds("/projects/my-app/.opencode")
    }

    fn excluded(&self) -> Vec<String> {
        self.text(EXCLUDE).lines().map(str::to_owned).collect()
    }
}

#[test]
fn both_plugins_name_themselves_on_their_first_line() {
    for (name, contents) in PLUGINS {
        let first_line = contents.lines().next().unwrap();
        assert!(first_line.contains("// kangentic-activity"), "{name}");
    }
}

#[test]
fn installs_a_copy_and_takes_it_out_again() {
    for (open_code_2, file, (_, contents)) in [(false, V1, PLUGINS[0]), (true, V2, PLUGINS[1])] {
        let project = Project::new();
        project.build(open_code_2);
        assert_eq!(project.text(file), contents);
        assert_ne!(project.holds(V1), project.holds(V2));
        // Not a repository, so there is no list of ignored files to write.
        assert!(!project.holds(EXCLUDE));
        let writes = project.0.disk.count("write");
        project.build(open_code_2);
        // Only the folder is asked for again.
        assert_eq!(project.0.disk.count("write"), writes + 1);
        project.0.disk.put(file, EARLIER_BUILD);
        project.build(open_code_2);
        assert_eq!(project.text(file), contents);
        project.remove();
        assert!(!project.has_plugin_folder());
    }
}

#[test]
fn removes_the_copy_an_earlier_build_left_and_no_file_of_the_users() {
    for open_code_2 in [false, true] {
        let project = Project::new();
        project.0.disk.put(LEGACY, EARLIER_BUILD);
        project.build(open_code_2);
        assert!(!project.holds(LEGACY));
        project.0.disk.put(LEGACY, USERS_OWN);
        project.build(open_code_2);
        project.remove();
        assert_eq!(project.text(LEGACY), USERS_OWN);
    }

    let project = Project::new();
    project.remove();
    project.build(false);
    project.build(true);
    project.0.disk.put(LEGACY, EARLIER_BUILD);
    project.remove();
    assert!(!project.has_plugin_folder());

    for file in [V1, V2] {
        for text in [
            "// not ours\nexport default {};\n",
            "// mine\n// kangentic-activity\n",
        ] {
            project.0.disk.put(file, text);
            project.remove();
            assert!(project.holds(file));
        }
    }
}

#[test]
fn keeps_what_the_user_has_beside_the_plugin() {
    let project = Project::new();
    project.build(true);
    let notes = "/projects/my-app/.opencode/plugins/kangentic-activity/notes.md";
    project.0.disk.put(notes, "mine");
    project.remove();
    assert!(!project.holds(V2) && project.holds(notes));

    let project = Project::new();
    project.build(false);
    let own = "/projects/my-app/.opencode/plugins/mine.js";
    project.0.disk.put(own, USERS_OWN);
    project.remove();
    assert!(!project.holds(V1) && project.holds(own));
}

#[test]
fn a_leftover_goes_and_open_code_2s_copy_stays() {
    let project = Project::new();
    let remove = || remove_leftover_plugin(&*project.0.disk, Platform::Linux, PROJECT);
    project
        .0
        .disk
        .put_folder("/projects/my-app/.opencode/plugins");
    remove();
    assert!(project.holds("/projects/my-app/.opencode/plugins"));
    project.build(false);
    project.build(true);
    project.0.disk.put(LEGACY, EARLIER_BUILD);
    remove();
    assert!(!project.holds(V1) && !project.holds(LEGACY) && project.holds(V2));
}

#[test]
fn survives_a_path_it_cannot_read() {
    let project = Project::new();
    project.0.disk.put_folder(LEGACY);
    project.build(false);
    assert!(project.holds(V1) && project.holds(LEGACY));
    let project = Project::new();
    project.0.disk.put_folder(V1);
    project.remove();
    assert!(project.holds(V1));
}

#[test]
fn hides_the_copy_from_git() {
    for (open_code_2, pattern) in [
        (false, ".opencode/plugins/kangentic-activity.js"),
        (true, ".opencode/plugins/kangentic-activity/"),
    ] {
        let project = Project::with_git();
        project.0.disk.put(EXCLUDE, "node_modules/\n*.log\n");
        project.build(open_code_2);
        project.build(open_code_2);
        let marker = "# kangentic: agent runtime files (local ignore, safe to remove)";
        assert_eq!(
            project.excluded(),
            ["node_modules/", "*.log", marker, pattern]
        );
        assert!(!project.holds("/projects/my-app/.gitignore"));
    }

    let project = Project::with_git();
    let denied = io::ErrorKind::PermissionDenied;
    project.0.disk.fail("write", V1, denied);
    project.build(false);
    assert!(!project.holds(V1) && !project.holds(EXCLUDE));
}

/// The OpenCode 1 cases of `opencode-adapter.test.ts`: only the project's own folder is ever touched.
#[test]
fn a_worktrees_session_is_told_where_the_plugin_is() {
    let project = Project::new();
    project.0.disk.put_folder(WORKTREE);
    let builder = builder(&project.0);
    let options = SpawnOptions {
        project_root: Some(PROJECT),
        events_output_path: Some("/projects/my-app/events.jsonl"),
        ..SpawnOptions::new("opencode", WORKTREE)
    };
    let config = |version| {
        let env = builder.env(&options, version).unwrap();
        env.map(|env| serde_json::from_str::<Value>(&env["OPENCODE_CONFIG_CONTENT"]).unwrap())
    };
    let named = json!({ "plugin": ["file:///app/plugins/opencode/kangentic-activity.mjs"] });
    project.0.disk.put(V1, EARLIER_BUILD);
    project.0.disk.put(LEGACY, EARLIER_BUILD);
    builder.command(&options, Some("1.19.5")).unwrap();
    assert!(!project.has_plugin_folder());
    assert_eq!(config(Some("1.19.5")), Some(named));

    builder.command(&options, None).unwrap();
    assert!(project.holds(V2) && !project.holds(V1));
    assert!(!project.holds("/projects/my-app/.kangentic/worktrees/task-a/.opencode"));
    assert_eq!(config(None), None);

    let packaged = "/app/plugins/opencode/kangentic-activity.mjs";
    project.0.disk.remove_file(packaged).unwrap();
    assert_eq!(config(Some("1.19.5")), None);
}

#[test]
fn says_whether_the_plugin_was_loaded() {
    use SessionIdHookLoadEvidence::{Events, None as Missing, Setup, Unknown};
    const SPAWNED: i64 = 1_795_608_000_000;
    let project = Project::new();
    let disk = &project.0.disk;
    let marker = "/sessions/s1/opencode-plugin.json";
    let read = |spawned_at, slack| {
        let events = "/sessions/s1/events.jsonl";
        read_plugin_load_evidence(&**disk, Platform::Linux, events, spawned_at, slack)
    };
    let here = || read(Some(SPAWNED), LOAD_MARKER_CLOCK_SLACK_MS);
    let in_distro = || read(Some(SPAWNED), LOAD_MARKER_DISTRO_CLOCK_SLACK_MS);
    assert_eq!(here(), Unknown);
    disk.put_folder("/sessions/s1");
    assert_eq!(here(), Missing);
    for (setup_at, first_event_at, expected, expected_in_distro) in [
        (SPAWNED - 1000, None, Setup, Setup),
        (SPAWNED - 1000, Some(SPAWNED), Events, Events),
        (SPAWNED - 1001, None, Missing, Setup),
        (SPAWNED - 30_000, None, Missing, Setup),
        (SPAWNED - 30_001, None, Missing, Missing),
    ] {
        let text = json!({ "setupAt": setup_at, "firstEventAt": first_event_at }).to_string();
        disk.put(marker, text);
        assert_eq!(
            (here(), in_distro()),
            (expected, expected_in_distro),
            "{setup_at}"
        );
        assert_ne!(read(None, LOAD_MARKER_CLOCK_SLACK_MS), Missing);
    }
    let text = json!({ "setupAt": SPAWNED, "firstEventAt": "5" }).to_string();
    disk.put(marker, text);
    assert_eq!(here(), Setup);
    for text in ["", "null", "[]", "{}", "{bad", r#"{"setupAt":"5"}"#] {
        disk.put(marker, text);
        assert_eq!(here(), Unknown, "{text}");
    }
    disk.remove_file(marker).unwrap();
    // A real disk refuses to read a folder.
    disk.put_folder(marker);
    disk.fail("read", marker, io::ErrorKind::IsADirectory);
    assert_eq!(here(), Unknown);
}

/// A folder for the plugin that cannot be made leaves the project without one.
#[test]
fn installs_no_plugin_without_a_folder_for_it() {
    let project = Project::new();
    let plugins = "/projects/my-app/.opencode/plugins";
    project
        .0
        .disk
        .fail("write", plugins, std::io::ErrorKind::PermissionDenied);
    let (log, _listening) = Log::listen();
    project.build(false);
    let said = log.heard();
    assert!(
        said.contains(&format!("Failed to create {plugins}")),
        "{said}"
    );
    let files = project.0.disk.files();
    assert!(
        !files.keys().any(|path| path.starts_with(plugins)),
        "{files:?}"
    );
}
