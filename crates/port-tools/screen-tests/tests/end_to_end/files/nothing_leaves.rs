//! What a first run leaves on the computer beside the data folder. When it breaks, the computer can start the program unasked, other pages
//! can open it through a link, or a saved setting can open a server for developers.
//!
//! It sees a first run of the built program and no installer. It cannot see what the program sends: the container has no network, and a
//! test cannot turn reports on there.
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::board::{create_project, create_task};
use crate::expect::poll;
use crate::folders::{Data, Project};
use crate::program::{App, Start, is_port};
use crate::runner::File;
use crate::steps::{attempt, set_timeout};

pub const FILE: File = File::free(&[(
    "a first run adds no start with the system, no link scheme and no server for developers",
    leaves_nothing,
)]);

/// Every file below a folder. A link is not followed.
fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).expect("a folder of the home") {
        let entry = entry.expect("an entry of the home");
        if entry.file_type().expect("its kind").is_dir() {
            files.extend(files_below(&entry.path()));
        } else {
            files.push(entry.path());
        }
    }
    files
}

/// Whether a file of a home folder starts a program with the system, or gives it links to open.
fn starts_or_opens_by_itself(file: &Path) -> bool {
    let is_in = |name: &str| file.components().any(|part| part.as_os_str() == name);
    let is_list = file.file_name().is_some_and(|name| name == "mimeapps.list");
    is_in("autostart")
        || is_in("LaunchAgents")
        || file.to_string_lossy().ends_with(".desktop")
        || (is_list
            && fs::read_to_string(file)
                .expect("the list of programs for links")
                .contains("x-scheme-handler"))
}

fn leaves_nothing() {
    set_timeout(90_000);
    let name = "nothing-leaves";
    let data = Data::new(name);
    let home =
        Data::in_folder(&std::env::temp_dir().join(format!("{name}-home-{}", std::process::id())));
    let project = Project::new(name);
    data.write_settings(&json!({
        "developer": { "previewInspectionServer": true, "previewEvalEnabled": true },
        "git": { "worktreesEnabled": false },
    }));
    let inside = |folder: &str| home.path().join(folder).display().to_string();
    let place = home.path().display().to_string();
    let (settings, shared) = (inside(".config"), inside(".local/share"));
    let environment = [
        ("HOME", place.as_str()),
        ("XDG_CONFIG_HOME", settings.as_str()),
        ("XDG_DATA_HOME", shared.as_str()),
    ];
    let how = Start {
        environment: &environment,
        ..Start::default()
    };
    let app = App::start_with(&data, &how);
    // The program that was started has the home folder of the test, so what it writes there is seen.
    let found = fs::read(format!("/proc/{}/environ", app.process())).expect("what it was given");
    let found = String::from_utf8_lossy(&found);
    let wanted = format!("HOME={place}");
    assert!(found.split('\0').any(|one| one == wanted));
    create_project(&app, &project);
    create_task(&app.page(), "A first card", "");

    // The build of 0.74.0 for tests has its tools for developers, and so has a port that is played with them.
    if is_port() {
        let lock = project.path().join(".kangentic/preview.lock");
        // A server that must not come gets the time that a wanted one has.
        let came = attempt(|| poll(|| lock.exists()).timeout(5_000).to_be(true)).is_ok();
        let has_tools = std::env::var("PORT_SPEC_TOOLS").is_ok_and(|tools| !tools.is_empty());
        assert_eq!(came, has_tools);
    }

    app.close_until_gone();
    let mut left = files_below(home.path());
    left.retain(|file| starts_or_opens_by_itself(file));
    assert!(left.is_empty(), "{left:?}");
}
