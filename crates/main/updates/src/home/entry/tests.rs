//! The cases of `linux-launch-handoff.test.ts` of the Electron app, on real folders. A mistake here leaves somebody with a version
//! that does not start.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::KIND_FILE;
use crate::home::base::MANIFEST;
use crate::home::record::VersionState;

/// What a version does after its start.
type Does = Box<dyn FnMut(&Path, Duration) -> Option<End>>;

/// The installed package, the home folder and the programs that start.
struct Computer {
    _folder: TempDir,
    program: PathBuf,
    root: PathBuf,
    /// What each start does, in turn. `None` does not start.
    starts: RefCell<VecDeque<Option<Does>>>,
    started: RefCell<Vec<Start>>,
    became: RefCell<Vec<Start>>,
    waited: Cell<Duration>,
    has_helper: Cell<bool>,
    /// The system does not say whether a program still runs.
    says_nothing: Cell<bool>,
}

struct Running {
    does: Does,
    root: PathBuf,
    asked: Duration,
    says_nothing: bool,
}

impl Started for Running {
    fn ended(&mut self) -> io::Result<Option<End>> {
        if self.says_nothing {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let end = (self.does)(&self.root, self.asked);
        self.asked += LOOKS_EVERY;
        Ok(end)
    }
}

impl EntrySystem for Computer {
    fn start(&self, start: &Start) -> io::Result<Box<dyn Started>> {
        self.started.borrow_mut().push(start.clone());
        let does = self
            .starts
            .borrow_mut()
            .pop_front()
            .expect("no more starts");
        let does = does.ok_or(io::ErrorKind::PermissionDenied)?;
        Ok(Box::new(Running {
            does,
            root: self.root.clone(),
            asked: Duration::ZERO,
            says_nothing: self.says_nothing.get(),
        }))
    }

    fn become_program(&self, start: &Start) -> io::Error {
        self.became.borrow_mut().push(start.clone());
        io::ErrorKind::NotFound.into()
    }

    fn runs_as_root(&self, file: &Path) -> bool {
        self.has_helper.get() && file.ends_with("chromium/chrome-sandbox")
    }

    fn sleep(&self, time: Duration) {
        self.waited.set(self.waited.get() + time);
    }
}

/// It shows its window.
fn opens(version: &'static str) -> Option<Does> {
    Some(Box::new(move |root, _| {
        let mut record = Record::load(root).unwrap();
        record.note_window(version);
        record.save(root).unwrap();
        None
    }))
}

fn ends(end: End) -> Option<Does> {
    Some(Box::new(move |_, _| Some(end)))
}

impl Computer {
    /// With the package of version 1.0.0.
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().canonicalize().unwrap();
        let computer = Self {
            program: home.join("lib").join("App").join("app"),
            root: home.join("versions"),
            _folder: folder,
            starts: RefCell::default(),
            started: RefCell::default(),
            became: RefCell::default(),
            waited: Cell::default(),
            has_helper: Cell::default(),
            says_nothing: Cell::default(),
        };
        computer.installs("1.0.0");
        computer
    }

    fn installs(&self, version: &str) {
        let folder = self.program.parent().unwrap();
        let [inside, name] = MANIFEST;
        fs::create_dir_all(folder.join(inside)).unwrap();
        fs::write(folder.join(KIND_FILE), "deb").unwrap();
        let manifest = crate::home::base::manifest(version, "2.35");
        fs::write(folder.join(inside).join(name), manifest).unwrap();
        fs::write(&self.program, version).unwrap();
    }

    fn base(&self) -> Base {
        base_of(&self.program).unwrap()
    }

    /// Unpacks these versions and lists them.
    fn has(&self, versions: &Value) {
        self.has_with(versions, &json!({}));
    }

    fn has_with(&self, versions: &Value, more: &Value) {
        for version in versions.as_object().unwrap().keys() {
            let folder = self.root.join(version);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("app"), version).unwrap();
        }
        let mut state = more.clone();
        state["versions"] = versions.clone();
        fs::write(self.root.join("state.json"), state.to_string()).unwrap();
        let mut record = Record::load(&self.root).unwrap();
        record.base = Some(self.base());
        record.save(&self.root).unwrap();
    }

    fn state(&self, version: &str) -> Option<VersionState> {
        Record::load(&self.root).unwrap().state(version)
    }

    /// The version that a launch would start, whose start is on the disk then.
    fn chooses(&self) -> Option<String> {
        choose(&self.root, &self.base()).unwrap_or_default()
    }

    fn launch(&self) -> Next {
        self.launch_beside(None)
    }

    fn launch_beside(&self, core: Option<&Path>) -> Next {
        let arguments = ["--cwd=/work".into()];
        open_newest(self, &self.program, &self.root, core, &arguments)
    }

    fn plays(&self, starts: impl IntoIterator<Item = Option<Does>>) {
        self.starts.borrow_mut().extend(starts);
    }

    fn started(&self) -> Vec<PathBuf> {
        let started = self.started.take();
        assert!(
            started
                .iter()
                .all(|start| start.arguments == ["--cwd=/work"])
        );
        started.into_iter().map(|start| start.program).collect()
    }

    fn of(&self, version: &str) -> PathBuf {
        self.root.join(version).join("app")
    }

    /// No write of the record gets through, as on a full disk.
    fn is_full(&self) {
        let part = format!("state.json.tmp.{}", std::process::id());
        fs::create_dir(self.root.join(part)).unwrap();
    }
}

fn starts(state: Option<VersionState>) -> u64 {
    state.unwrap().unconfirmed_starts.unwrap()
}

#[test]
fn the_newest_version_starts_and_its_start_is_on_the_disk_first() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true }, "1.10.0": {}, "1.9.0": {} }));
    let root = computer.root.clone();
    computer.plays([Some(Box::new(move |_: &Path, asked| {
        let started = Record::load(&root).unwrap().state("1.10.0");
        assert_eq!(starts(started), 1);
        if asked < LOOKS_EVERY * 3 {
            return None;
        }
        opens("1.10.0").unwrap()(&root, asked)
    }) as Does)]);
    assert_eq!(computer.launch(), Next::Ends);
    assert_eq!(computer.started(), [computer.of("1.10.0")]);
    assert_eq!(computer.waited.get(), LOOKS_EVERY * 3);
    let opened = computer.state("1.10.0").unwrap();
    assert!(opened.confirmed && opened.unconfirmed_starts == Some(0));
}

#[test]
fn the_package_opens_without_a_version_that_is_whole_and_listed() {
    let computer = Computer::new();
    assert_eq!(computer.launch(), Next::Opens);
    assert!(
        !computer.root.exists(),
        "nothing is made for somebody without an update"
    );
    computer.has(&json!({ "1.1.0": {} }));
    fs::remove_dir_all(computer.root.join("1.1.0")).unwrap();
    for folder in ["1.2.0", ".staging-1.3.0"] {
        fs::create_dir(computer.root.join(folder)).unwrap();
    }
    assert_eq!(computer.launch(), Next::Opens);
    assert!(computer.started().is_empty());
}

/// The program asks this before it asks for a core. A no for the package would leave its own version open after every update.
#[test]
fn only_the_package_looks_for_a_newer_version_and_only_after_an_update() {
    let computer = Computer::new();
    let is_package = || is_base(&computer.program, &computer.root);
    assert!(!is_package(), "nothing is in the home folder yet");
    computer.has(&json!({ "1.1.0": {} }));
    assert!(is_package());
    // An unpacked version holds the files of a package too.
    let folder = computer.program.parent().unwrap();
    let [inside, name] = MANIFEST;
    let unpacked = computer.root.join("1.1.0");
    fs::create_dir_all(unpacked.join(inside)).unwrap();
    for file in [PathBuf::from(KIND_FILE), Path::new(inside).join(name)] {
        fs::copy(folder.join(&file), unpacked.join(&file)).unwrap();
    }
    assert!(base_of(&computer.of("1.1.0")).is_some());
    assert!(!is_base(&computer.of("1.1.0"), &computer.root));
    // A build that nobody installed from a package.
    fs::remove_file(folder.join(KIND_FILE)).unwrap();
    assert!(!is_package());
}

#[test]
fn a_broken_version_gives_way_to_the_one_before_and_not_to_the_package() {
    let computer = Computer::new();
    computer.has(&json!({
        "1.1.0": { "confirmed": true }, "1.2.0": { "failed": true }, "1.3.0": { "needsPackage": true },
    }));
    assert_eq!(computer.chooses().as_deref(), Some("1.1.0"));
}

#[test]
fn three_starts_that_said_nothing_end_a_version() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true } }));
    for _ in 0..3 {
        assert_eq!(computer.chooses().as_deref(), Some("1.1.0"));
    }
    assert_eq!(computer.chooses(), None);
}

#[test]
fn without_automatic_updates_only_one_that_has_run_or_was_chosen_starts() {
    let computer = Computer::new();
    let versions = json!({ "1.1.0": { "confirmed": true }, "1.2.0": {} });
    computer.has_with(&versions, &json!({ "autoUpdate": false }));
    assert_eq!(computer.chooses().as_deref(), Some("1.1.0"));
    let chosen = json!({ "autoUpdate": false, "selectedVersion": "1.2.0" });
    computer.has_with(&versions, &chosen);
    assert_eq!(computer.chooses().as_deref(), Some("1.2.0"));
}

/// Somebody can install an older package over it. The Electron app's record names another program, and goes the same way.
#[test]
fn another_package_forgets_every_version() {
    let computer = Computer::new();
    let versions = json!({ "1.1.0": { "confirmed": true } });
    computer.has_with(&versions, &json!({ "autoUpdate": false }));
    computer.installs("0.9.0");
    assert_eq!(computer.launch(), Next::Opens);
    let record = Record::load(&computer.root).unwrap();
    assert_eq!(record.auto_update, Some(false));
    assert_eq!(record.base.as_ref().unwrap().version, "0.9.0");
    assert_eq!(record.listed().count(), 0);
}

#[test]
fn the_note_of_the_launcher_drops_every_version_once() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true } }));
    fs::write(computer.root.join("discard"), "").unwrap();
    assert_eq!(computer.launch(), Next::Opens);
    assert!(!computer.root.join("discard").exists());
    assert_eq!(computer.launch(), Next::Opens);

    // Without the record the note stays, so that the next launch does it again.
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true } }));
    fs::write(computer.root.join("discard"), "").unwrap();
    computer.is_full();
    assert_eq!(computer.launch(), Next::Opens);
    assert!(computer.root.join("discard").exists());
    assert!(computer.state("1.1.0").is_some());
}

#[test]
// runs-here: the computer is a stand-in that starts nothing
fn a_version_and_a_package_that_cannot_start_one_open_themselves() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": {} }));
    let version = computer.of("1.1.0");
    let of_version = open_newest(&computer, &version, &computer.root, None, &[]);
    assert_eq!(of_version, Next::Opens);
    let [inside, name] = MANIFEST;
    let folder = computer.program.parent().unwrap();
    fs::remove_file(folder.join(inside).join(name)).unwrap();
    assert_eq!(computer.launch(), Next::Opens);
    assert!(computer.started().is_empty());
}

#[test]
fn a_start_that_is_not_written_down_happens_only_with_a_version_that_has_run() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": {} }));
    computer.is_full();
    assert_eq!(computer.launch(), Next::Opens);
    assert!(computer.started().is_empty());

    // The package may be many releases behind its databases.
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true } }));
    computer.is_full();
    // A start over would never end, because nothing says that this one crashed.
    computer.plays([ends(End::Code(1))]);
    assert_eq!(computer.launch(), Next::Ends);
    assert_eq!(computer.started(), [computer.of("1.1.0")]);
}

#[test]
fn a_torn_record_begins_anew_and_one_that_cannot_be_read_stays() {
    let computer = Computer::new();
    fs::create_dir_all(computer.root.join("1.1.0")).unwrap();
    let state = computer.root.join("state.json");
    fs::write(&state, "{\"versions\": {\"1.1").unwrap();
    assert_eq!(computer.launch(), Next::Opens);
    let record = Record::load(&computer.root).unwrap();
    assert!(record.is_of(&computer.base()) && record.listed().count() == 0);

    fs::remove_file(&state).unwrap();
    fs::create_dir(&state).unwrap();
    fs::write(state.join("inside"), "").unwrap();
    assert_eq!(computer.launch(), Next::Opens);
    assert!(state.join("inside").exists());
}

#[test]
fn a_version_gets_the_helper_of_the_package_only_when_that_runs_as_root() {
    for has_helper in [false, true] {
        let computer = Computer::new();
        computer.has(&json!({ "1.1.0": {} }));
        computer.has_helper.set(has_helper);
        computer.plays([opens("1.1.0")]);
        assert_eq!(computer.launch(), Next::Ends);
        let folder = computer.program.parent().unwrap();
        let helper = folder.join("chromium").join("chrome-sandbox");
        let named = computer.started.borrow()[0].helper.clone();
        assert_eq!(named, has_helper.then_some(helper));
    }
}

#[test]
fn a_second_start_and_a_logout_are_no_fault_of_the_version() {
    for end in [End::Code(0), End::Asked] {
        let computer = Computer::new();
        computer.has(&json!({ "1.1.0": { "confirmed": true } }));
        computer.plays([ends(end)]);
        assert_eq!(computer.launch(), Next::Ends);
        let state = computer.state("1.1.0").unwrap();
        assert_eq!((state.unconfirmed_starts, state.confirmed), (Some(0), true));
        assert!(!state.crashed_last_start);
    }
}

/// The first one still waits for the window then, and 0 would say that it is there.
#[test]
fn a_second_start_takes_back_its_own_start_only() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": {} }));
    assert_eq!(computer.chooses().as_deref(), Some("1.1.0"));
    computer.plays([ends(End::Code(0))]);
    assert_eq!(computer.launch(), Next::Ends);
    assert_eq!(starts(computer.state("1.1.0")), 1);
}

#[test]
fn a_new_version_that_breaks_gives_way_in_the_same_launch() {
    for breaks in [|| ends(End::Code(1)), || ends(End::Signal(5)), || None] {
        let computer = Computer::new();
        computer.has(&json!({ "1.1.0": { "confirmed": true }, "1.2.0": {} }));
        computer.plays([breaks(), opens("1.1.0")]);
        assert_eq!(computer.launch(), Next::Ends);
        assert_eq!(
            computer.started(),
            [computer.of("1.2.0"), computer.of("1.1.0")]
        );
        assert!(computer.state("1.2.0").unwrap().failed);
        assert_eq!(computer.chooses().as_deref(), Some("1.1.0"));
    }
}

/// The computer may be what broke it, and the package can be far behind its databases.
#[test]
fn a_version_that_has_run_is_left_out_for_one_launch_up_to_the_limit() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true } }));
    for _ in 0..3 {
        computer.plays([ends(End::Code(1))]);
        assert_eq!(computer.launch(), Next::Opens);
        assert_eq!(computer.started(), [computer.of("1.1.0")]);
        assert!(!computer.state("1.1.0").unwrap().crashed_last_start);
    }
    assert_eq!(computer.launch(), Next::Opens);
    assert!(computer.started().is_empty());
}

#[test]
fn a_version_that_neither_opens_nor_ends_is_left_alone_after_a_while() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": {} }));
    computer.plays([Some(Box::new(|_: &Path, _| None) as Does)]);
    assert_eq!(computer.launch(), Next::Ends);
    assert_eq!(computer.waited.get(), WAITS_FOR);
    assert_eq!(starts(computer.state("1.1.0")), 1);
}

/// A second version beside it could be the worse end.
#[test]
fn a_version_that_nobody_can_ask_about_counts_as_started() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true }, "1.2.0": {} }));
    computer.says_nothing.set(true);
    computer.plays([opens("1.2.0")]);
    assert_eq!(computer.launch(), Next::Ends);
    assert_eq!(computer.started(), [computer.of("1.2.0")]);
    assert_eq!(starts(computer.state("1.2.0")), 1);
}

/// `npx kangentic` can do that while a version starts.
#[test]
fn a_version_that_was_forgotten_while_it_started_is_not_listed_again() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": {} }));
    computer.plays([Some(Box::new(|root: &Path, _| {
        let mut record = Record::load(root).unwrap();
        record.keep_only(|_, _| false);
        record.save(root).unwrap();
        Some(End::Code(1))
    }) as Does)]);
    assert_eq!(computer.launch(), Next::Opens);
    assert_eq!(computer.state("1.1.0"), None);
}

/// The window was closed and the core works on with its agents. Another version would end it.
#[test]
fn the_app_opens_with_the_version_whose_core_runs() {
    let computer = Computer::new();
    computer.has(&json!({ "1.1.0": { "confirmed": true }, "1.2.0": {} }));
    let before = fs::read(computer.root.join("state.json")).unwrap();

    // A core of the package, with a newer version waiting.
    let helper = computer.program.with_file_name("agent-hook");
    for core in [&computer.program, &helper] {
        assert_eq!(computer.launch_beside(Some(core)), Next::Opens);
    }
    assert!(computer.started().is_empty());
    let after = fs::read(computer.root.join("state.json")).unwrap();
    assert!(before == after, "nothing is chosen");

    // One from the home folder, older than what the record would choose. Only after that fails does the record decide.
    computer.plays([opens("1.2.0")]);
    let core = computer.of("1.1.0");
    assert_eq!(computer.launch_beside(Some(&core)), Next::Ends);
    let became = computer.became.take();
    assert_eq!(became.len(), 1);
    assert_eq!(became[0].program, core);
    assert_eq!(became[0].arguments, ["--cwd=/work"]);
    assert_eq!(computer.started(), [computer.of("1.2.0")]);

    // One whose folder is gone, and one of somebody else.
    fs::remove_dir_all(computer.root.join("1.1.0")).unwrap();
    for core in [core, PathBuf::from("/elsewhere/app")] {
        computer.plays([opens("1.2.0")]);
        assert_eq!(computer.launch_beside(Some(&core)), Next::Ends);
        assert_eq!(computer.started(), [computer.of("1.2.0")]);
    }
    assert!(computer.became.take().is_empty());
}

/// The real programs, with a script in the place of a version.
// runs-here: each script only writes a file and ends by itself.
#[cfg(target_os = "linux")]
#[test]
fn a_program_starts_with_the_helper_and_in_a_session_of_its_own() {
    use std::os::unix::fs::PermissionsExt as _;

    let folder = tempfile::tempdir().unwrap();
    let script = |name: &str, text: &str| {
        let file = folder.path().join(name);
        fs::write(&file, format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        file
    };
    let wait = |mut started: Box<dyn Started>| loop {
        if let Some(end) = started.ended().unwrap() {
            return end;
        }
        ThisSystem.sleep(Duration::from_millis(5));
    };
    let said = folder.path().join("said");
    let start = |program, helper: Option<&str>| Start {
        program,
        arguments: vec![said.clone().into()],
        helper: helper.map(PathBuf::from),
    };
    let says = script(
        "says",
        "echo \"$CHROME_DEVEL_SANDBOX $(cut -d' ' -f6 /proc/$$/stat) $$\" > \"$1\"; exit 3",
    );
    let started = ThisSystem.start(&start(says, Some("/helper"))).unwrap();
    assert_eq!(wait(started), End::Code(3));
    let said = fs::read_to_string(&said).unwrap();
    let words: Vec<_> = said.split_whitespace().collect();
    assert_eq!(words[0], "/helper");
    assert_eq!(words[1], words[2], "it leads its own session");

    for (signal, end) in [
        ("TERM", End::Asked),
        ("HUP", End::Asked),
        ("ABRT", End::Signal(6)),
    ] {
        let ends = script(signal, &format!("kill -{signal} $$"));
        assert_eq!(wait(ThisSystem.start(&start(ends, None)).unwrap()), end);
    }
    let missing = folder.path().join("missing");
    assert!(ThisSystem.start(&start(missing.clone(), None)).is_err());
    let error = ThisSystem.become_program(&start(missing.clone(), None));
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    for file in [missing, folder.path().join("says")] {
        assert!(!ThisSystem.runs_as_root(&file));
    }
}

/// The helper of a package that is gone would keep a version's page from starting. One that the user named is theirs.
// runs-here: it builds the command and reads it, and starts nothing.
#[cfg(target_os = "linux")]
#[test]
fn a_version_without_the_helper_forgets_only_the_apps_own() {
    let start = Start {
        program: "/versions/1.1.0/app".into(),
        arguments: Vec::new(),
        helper: None,
    };
    for (named, is_removed) in [
        ("/usr/lib/Kangentic/chromium/chrome-sandbox", true),
        ("/opt/browser/chrome-sandbox", false),
        ("", false),
    ] {
        let command = super::linux::command(&start, named);
        let removed: Vec<_> = command.get_envs().collect();
        let expected: &[_] = if is_removed {
            &[("CHROME_DEVEL_SANDBOX".as_ref(), None)]
        } else {
            &[]
        };
        assert_eq!(removed, expected, "{named}");
    }
}

/// `npx kangentic` reads the record before it opens the app. Another answer there would undo an update, or install it again.
#[test]
fn the_package_opens_the_version_that_the_launcher_expects() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("launcher-cases.json")).unwrap();
    assert!(cases.len() > 10);
    for case in cases {
        let computer = Computer::new();
        let state_file = computer.root.join("state.json");
        fs::create_dir_all(&computer.root).unwrap();
        computer.has(&json!({}));
        let mut state: Value = serde_json::from_slice(&fs::read(&state_file).unwrap()).unwrap();
        for (name, value) in case["record"].as_object().unwrap() {
            match (name.as_str(), value.as_object()) {
                ("base", Some(other)) => {
                    for (name, value) in other {
                        state["base"][name] = value.clone();
                    }
                }
                ("versions", Some(versions)) => {
                    for version in versions.keys() {
                        let gone = case["gone"].as_array();
                        if gone.is_none_or(|gone| !gone.contains(&json!(version))) {
                            fs::create_dir(computer.root.join(version)).unwrap();
                        }
                    }
                    state["versions"] = value.clone();
                }
                _ => state[name] = value.clone(),
            }
        }
        fs::write(&state_file, state.to_string()).unwrap();
        if case["isDiscarded"] == true {
            fs::write(computer.root.join(DISCARD_NOTE), "").unwrap();
        }
        let base = computer.base();
        let opens = choose(&computer.root, &base).unwrap();
        let opens = opens.unwrap_or(base.version);
        assert_eq!(case["opens"], opens, "{}", case["name"]);
    }
}
