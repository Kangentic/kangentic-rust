//! Another program finds the inspection server of a preview by its file, and asks it something. A server that runs a script although the
//! switch for that is off would let any program on this computer work in the app.
use serde_json::json;

use crate::counted::present;
use crate::devtools::{Asked, lockfile};
use crate::expect::poll;
use crate::folders::{Data, Project};
use crate::program::App;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "Devtools inspection bridge > writes a lockfile under the project root",
        writes_its_file,
    ),
    (
        "Devtools inspection bridge > GET /info returns pid + port + kangenticVersion",
        says_what_its_file_says,
    ),
    (
        "Devtools inspection bridge > POST /eval returns 403 when previewEvalEnabled is off",
        runs_no_script,
    ),
])
.with_tools();

/// They end in this order.
struct Preview {
    _app: App,
    project: Project,
    _data: Data,
}

fn open() -> Preview {
    let name = "devtools-inspection";
    let (data, project) = (Data::new(name), Project::new(name));
    data.write_settings(&json!({
        "developer": { "previewInspectionServer": true, "activityDebugOverlay": false, "previewEvalEnabled": false },
        "git": { "worktreesEnabled": false },
    }));
    let app = App::start(&data);
    // The server writes its file into the project that is open.
    app.open_by_path(project.path());
    poll(|| lockfile(&project).is_some())
        .timeout(10_000)
        .to_be(true);
    Preview {
        _app: app,
        project,
        _data: data,
    }
}

fn writes_its_file() {
    let file = present(lockfile(&shared(open).project), "file of the server");
    assert!(file.pid > 0);
    assert!(file.port > 0);
    let version = &file.kangentic_version;
    assert!(
        version.starts_with(|sign: char| sign.is_ascii_digit()),
        "{version}"
    );
}

fn says_what_its_file_says() {
    let file = present(lockfile(&shared(open).project), "file of the server");
    let info = Asked::new(&file).ask("/info");
    assert_eq!(info.status, 200);
    assert_eq!(info.body["pid"], file.pid);
    assert_eq!(info.body["port"], file.port);
    assert!(info.body["kangenticVersion"].is_string());
}

fn runs_no_script() {
    let file = present(lockfile(&shared(open).project), "file of the server");
    let refused = Asked::new(&file).post("/eval", &json!({ "expression": "1 + 1" }));
    assert_eq!(refused.status, 403);
    assert_eq!(refused.body["error"]["kind"], "eval-disabled");
}
