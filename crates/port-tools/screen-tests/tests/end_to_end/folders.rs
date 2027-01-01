//! The folders of a test: the data of the program and the projects it opens. Each is new, and goes with its test.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};

use crate::steps::root;

/// Runs of this program can go on side by side in one checkout.
fn own(folder: &str, name: &str) -> PathBuf {
    root()
        .join("tests")
        .join(folder)
        .join(format!("worker-{}", std::process::id()))
        .join(name)
}

fn clear(folder: &Path) {
    // There is one only when a run before had the same number and ended halfway.
    let _ = fs::remove_dir_all(folder);
}

/// The data folder of a program.
pub struct Data(PathBuf);

impl Data {
    pub fn new(name: &str) -> Self {
        Self::in_folder(&own(".test-data", name))
    }

    pub fn in_folder(folder: &Path) -> Self {
        clear(folder);
        fs::create_dir_all(folder).expect("a data folder");
        Self(folder.to_owned())
    }

    /// A home folder for the user of the program. It lies beside the data, because the port refuses to start when its data is around the
    /// place where the real app of that user would have its own.
    pub fn home(name: &str) -> Self {
        let folder = format!("{name}-home-{}", std::process::id());
        Self::in_folder(&std::env::temp_dir().join(folder))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The settings that the program finds.
    pub fn write_settings(&self, settings: &Value) {
        fs::write(self.0.join("config.json"), settings.to_string()).expect("the settings");
    }

    /// Adds what each test wants and did not say: a program that has been used before, in English, that notifies nobody and has shown the
    /// news of this version.
    pub fn fill_settings(&self, version: &Value) {
        let file = self.0.join("config.json");
        let text = fs::read_to_string(&file).unwrap_or_default();
        // A test can write one that no program can read, to see what comes of it.
        let Ok(mut settings) = (if text.is_empty() {
            Ok(Map::new())
        } else {
            serde_json::from_str::<Map<String, Value>>(&text)
        }) else {
            return;
        };
        let silent =
            json!({ "onAgentIdle": false, "onAgentCrash": false, "onPlanComplete": false });
        let toasts = json!({
            "onAgentIdle": false, "onAgentCrash": false, "onPlanComplete": false, "durationSeconds": 5, "maxCount": 5,
        });
        let usual = [
            ("hasCompletedFirstRun", json!(true)),
            (
                "notifications",
                json!({ "desktop": silent, "toasts": toasts, "cooldownSeconds": 60 }),
            ),
            ("displayLanguage", json!("en")),
            ("hasAnsweredLanguageSuggestion", json!(true)),
        ];
        for (name, value) in usual {
            settings.entry(name).or_insert(value);
        }
        settings.insert("lastWhatsNewShownVersion".to_owned(), version.clone());
        self.write_settings(&Value::Object(settings));
        fs::create_dir_all(self.0.join("claude-home")).expect("a home for Claude");
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        clear(&self.0);
    }
}

/// A repository with one empty commit on `main`.
pub struct Project(PathBuf);

impl Project {
    pub fn new(name: &str) -> Self {
        let folder = own(".tmp", name);
        clear(&folder);
        fs::create_dir_all(&folder).expect("a project folder");
        git(&folder, &["init", "-b", "main"]);
        let who = [
            "-c",
            "user.email=ci@kangentic.test",
            "-c",
            "user.name=kangentic",
        ];
        git(
            &folder,
            &[&who[..], &["commit", "--allow-empty", "-m", "init"]].concat(),
        );
        Self(folder)
    }

    /// One that lies where the port opens it, with no link to it. For a folder that is moved, or that an agent names.
    pub fn inside(name: &str, data: &Data) -> Self {
        let Self(ref made) = Self::new(name);
        let place = data.path().join("test-projects");
        fs::create_dir_all(&place).expect("the place of the projects");
        let folder = place.join(name);
        fs::rename(made, &folder).expect("a project that moves");
        Self(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The name of the folder where Claude keeps the conversations of this project: its path, where each other sign is a dash.
    pub fn claude_folder(&self) -> String {
        let path = self.0.display().to_string();
        path.replace(|sign: char| !sign.is_ascii_alphanumeric(), "-")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        clear(&self.0);
    }
}

/// Makes a folder with one file that is a day old. The program leaves a young one alone.
pub fn old_folder(folder: PathBuf, file: &str) -> PathBuf {
    fs::create_dir_all(&folder).expect("a folder");
    fs::write(folder.join(file), "real data").expect("a file in it");
    let yesterday = SystemTime::now() - Duration::from_secs(24 * 60 * 60);
    fs::File::open(&folder)
        .and_then(|folder| folder.set_modified(yesterday))
        .expect("an old folder");
    folder
}

/// Runs git in a folder, and gives back what it printed.
pub fn git(folder: &Path, arguments: &[&str]) -> String {
    let done = Command::new("git")
        .args(arguments)
        .current_dir(folder)
        .output()
        .expect("git runs");
    assert!(
        done.status.success(),
        "git {}: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8_lossy(&done.stdout).into_owned()
}

/// The port opens only a project inside `test-projects` of its data folder (`crates/shared/run-guard`), and a test makes its own in
/// `tests/.tmp`. So the folder moves in there, and a link stays where it was. Only a folder of the tests is ever moved.
pub fn put_inside_test_projects(folder: &Path, data: &Path) {
    let is_folder = fs::symlink_metadata(folder).is_ok_and(|about| about.is_dir());
    let made_by_tests = root().join("tests").join(".tmp");
    if !is_folder || !folder.starts_with(made_by_tests) {
        return;
    }
    let inside = data
        .join("test-projects")
        .join(folder.file_name().expect("a folder with a name"));
    fs::create_dir_all(data.join("test-projects")).expect("the place of the projects");
    clear(&inside);
    fs::rename(folder, &inside).expect("a project that moves");
    link(&inside, folder);
}

#[cfg(unix)]
fn link(to: &Path, from: &Path) {
    std::os::unix::fs::symlink(to, from).expect("a link to the project");
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) {
    unreachable!("a program starts only in the test container, which is Linux");
}

/// The program that stands in for an agent, such as `mock-claude`.
pub fn mock(name: &str) -> String {
    let file = root()
        .join("tests")
        .join("fixtures")
        .join(format!("{name}.js"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755))
            .expect("a program that may run");
    }
    file.display().to_string()
}
