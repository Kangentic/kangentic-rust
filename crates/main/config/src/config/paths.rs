//! Where the app keeps its data (`paths.ts`).
//!
//! The port keeps its own in a folder with another name than the daily app's, and every path here comes from a
//! [`RunGuard`]. The folder of the downloaded models is the one difference from the original: there it is in
//! the daily app's data folder whatever `--data-dir` says, and the port never writes there.

use std::env;
use std::path::{Path, PathBuf};

use kangentic_run_guard::{RunGuard, RunRefused};

use super::data_folder::{DataFolderError, DataFolderKind, DataFolderOrigin, make_data_folder};
use crate::disk::Disk;

/// The port's folder below the system's folder for settings. The daily app's is `kangentic`.
const PORT_FOLDER: &str = "kangentic-rust";

/// What the app was started with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchEnvironment {
    pub arguments: Vec<String>,
    /// `KANGENTIC_DATA_DIR`.
    pub data_dir: Option<String>,
    /// `%APPDATA%` on Windows, `$XDG_CONFIG_HOME` on Linux. macOS has none.
    pub app_data: Option<String>,
    pub home: String,
}

impl LaunchEnvironment {
    /// Of this process.
    #[must_use]
    pub fn of_this_process() -> Self {
        let app_data = if cfg!(windows) {
            env::var("APPDATA").ok()
        } else if cfg!(target_os = "macos") {
            None
        } else {
            env::var("XDG_CONFIG_HOME").ok()
        };
        Self {
            arguments: env::args_os()
                .map(|argument| argument.to_string_lossy().into_owned())
                .collect(),
            data_dir: env::var("KANGENTIC_DATA_DIR").ok(),
            app_data,
            home: env::home_dir()
                .map(|home| home.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }
}

/// A folder and what decided it, read together so the two cannot disagree.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedFolder {
    folder: PathBuf,
    origin: DataFolderOrigin,
}

/// The value of `--data-dir`. A bare one takes no value that looks like another option.
fn data_dir_argument(arguments: &[String]) -> Option<&str> {
    arguments.iter().enumerate().find_map(|(index, argument)| {
        if let Some(value) = argument.strip_prefix("--data-dir=") {
            return Some(value);
        }
        if argument != "--data-dir" {
            return None;
        }
        arguments
            .get(index + 1)
            .map(String::as_str)
            .filter(|value| !value.starts_with('-'))
    })
}

/// The system's folder for the app's settings, whatever else was asked for.
fn platform_folder(environment: &LaunchEnvironment, name: &str) -> ResolvedFolder {
    let set = environment
        .app_data
        .as_deref()
        .filter(|value| !value.is_empty());
    let home = Path::new(&environment.home);
    let (base, origin) = match set {
        Some(folder) => (PathBuf::from(folder), DataFolderOrigin::AppData),
        None if cfg!(windows) => (home.join("AppData").join("Roaming"), DataFolderOrigin::Home),
        None if cfg!(target_os = "macos") => (
            home.join("Library").join("Application Support"),
            DataFolderOrigin::Home,
        ),
        None => (home.join(".config"), DataFolderOrigin::Home),
    };
    ResolvedFolder {
        folder: base.join(name),
        origin,
    }
}

fn data_folder(environment: &LaunchEnvironment, name: &str) -> ResolvedFolder {
    if let Some(folder) = environment
        .data_dir
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        return ResolvedFolder {
            folder: PathBuf::from(folder),
            origin: DataFolderOrigin::Environment,
        };
    }
    // An empty `--data-dir=` counts as none, and ends the search all the same.
    match data_dir_argument(&environment.arguments).filter(|value| !value.is_empty()) {
        Some(folder) => ResolvedFolder {
            folder: PathBuf::from(folder),
            origin: DataFolderOrigin::Flag,
        },
        None => platform_folder(environment, name),
    }
}

/// Every place the app keeps something of its own (`PATHS`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    guard: RunGuard,
    config: ResolvedFolder,
    models: ResolvedFolder,
}

impl AppPaths {
    /// # Errors
    /// When the folder the launch asks for is one the port may not use.
    pub fn new(environment: &LaunchEnvironment) -> Result<Self, RunRefused> {
        let config = data_folder(environment, PORT_FOLDER);
        let guard = RunGuard::new(&config.folder)?;
        let platform = platform_folder(environment, PORT_FOLDER);
        let models = RunGuard::new(&platform.folder)?;
        Ok(Self {
            config: ResolvedFolder {
                folder: short(guard.data_dir()),
                origin: config.origin,
            },
            models: ResolvedFolder {
                folder: short(models.data_dir()).join("models"),
                origin: platform.origin,
            },
            guard,
        })
    }

    #[must_use]
    pub fn guard(&self) -> &RunGuard {
        &self.guard
    }

    /// The folder everything below is in, except the models.
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config.folder
    }

    #[must_use]
    pub fn global_database(&self) -> PathBuf {
        self.config_dir().join("index.db")
    }

    /// The user's settings.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config_dir().join("config.json")
    }

    #[must_use]
    pub fn projects_dir(&self) -> PathBuf {
        self.config_dir().join("projects")
    }

    #[must_use]
    pub fn project_database(&self, project_id: &str) -> PathBuf {
        self.projects_dir().join(format!("{project_id}.db"))
    }

    /// The folder that stands in for a project on another computer: its settings, logs and session files.
    #[must_use]
    pub fn remote_project_shell(&self, project_id: &str) -> PathBuf {
        self.config_dir().join("remote-projects").join(project_id)
    }

    /// The folder of a project, once the port may open it: a test project, or the stand-in for a project on
    /// another computer. Ask before every read and write in a project's own `.kangentic`.
    ///
    /// # Errors
    /// When it is neither.
    pub fn check_project(&self, project: &Path) -> Result<PathBuf, RunRefused> {
        match self.guard.check_project(project) {
            Ok(folder) => Ok(short(&folder)),
            Err(refused) => {
                // The guard follows links, and refuses the daily app's folder.
                let folder = RunGuard::new(project)?;
                let shells = RunGuard::new(&self.config_dir().join("remote-projects"))?;
                let inside = folder.data_dir() != shells.data_dir()
                    && folder.data_dir().starts_with(shells.data_dir())
                    && shells.data_dir().starts_with(self.guard.data_dir());
                if inside {
                    Ok(short(folder.data_dir()))
                } else {
                    Err(refused)
                }
            }
        }
    }

    /// This computer's copy of a host's home folder. It proves nothing about what is missing on the host.
    #[must_use]
    pub fn remote_home_mirror(&self, host_id: &str) -> PathBuf {
        self.config_dir().join("remote-homes").join(host_id)
    }

    /// Downloaded models. The same folder for every data folder, so that none is downloaded twice.
    #[must_use]
    pub fn models_dir(&self) -> &Path {
        &self.models.folder
    }

    #[must_use]
    pub fn model_dir(&self, model_id: &str) -> PathBuf {
        self.models_dir().join(model_id)
    }

    #[must_use]
    pub fn embedding_models_dir(&self) -> PathBuf {
        self.models_dir().join("embeddings")
    }

    /// Makes the three folders of the app.
    ///
    /// # Errors
    /// The first one that could not be made, and what is wrong with its path.
    pub fn ensure_folders(&self, disk: &dyn Disk) -> Result<(), DataFolderError> {
        let config = self.config.origin;
        make_data_folder(disk, self.config_dir(), DataFolderKind::Config, config)?;
        make_data_folder(disk, &self.projects_dir(), DataFolderKind::Projects, config)?;
        make_data_folder(
            disk,
            self.models_dir(),
            DataFolderKind::Models,
            self.models.origin,
        )
    }
}

/// The path without the long form the guard gives it on Windows. The user reads it, and other programs do too.
fn short(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{share}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(plain) => PathBuf::from(plain),
        None => path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::LocalDisk;
    use kangentic_port_fixtures::{Case, load};

    /// The guard gives Windows folders in their long form, which many programs do not take.
    #[test]
    fn a_folder_is_shown_without_the_long_form_of_windows() {
        for (long, plain) in [
            (r"\\?\C:\Users\dev\data", r"C:\Users\dev\data"),
            (r"\\?\UNC\server\share\data", r"\\server\share\data"),
            (r"C:\data", r"C:\data"),
        ] {
            assert_eq!(short(Path::new(long)), Path::new(plain));
        }
    }
    use serde_json::json;

    /// A recording holds for one system, because the separators and the folders differ.
    fn recording() -> &'static str {
        if cfg!(windows) {
            "data-folder-windows"
        } else if cfg!(target_os = "macos") {
            "data-folder-macos"
        } else {
            "data-folder-linux"
        }
    }

    fn environment(case: &Case) -> LaunchEnvironment {
        LaunchEnvironment {
            arguments: case.argument(0),
            data_dir: case.argument(1),
            app_data: case
                .argument::<Option<String>>(2)
                .filter(|_| !cfg!(target_os = "macos")),
            home: case.argument(3),
        }
    }

    #[test]
    fn finds_the_folder_the_original_finds() {
        for case in load(env!("CARGO_MANIFEST_DIR"), recording()) {
            let environment = environment(&case);
            let shown = |resolved: ResolvedFolder| json!({ "dir": resolved.folder, "origin": resolved.origin.word() });
            case.assert_returns(&json!([
                shown(data_folder(&environment, "kangentic")),
                shown(platform_folder(&environment, "kangentic")),
            ]));
        }
    }

    #[test]
    fn makes_its_folders_and_names_the_one_that_fails() {
        let root = tempfile::tempdir().unwrap();
        let settings = root.path().join("settings");
        let data = root.path().join("data");
        let environment = LaunchEnvironment {
            data_dir: Some(data.to_string_lossy().into_owned()),
            app_data: Some(settings.to_string_lossy().into_owned()),
            home: root.path().to_string_lossy().into_owned(),
            ..LaunchEnvironment::default()
        };
        let paths = AppPaths::new(&environment).unwrap();
        assert!(!paths.config_dir().to_string_lossy().starts_with(r"\\?\"));
        std::fs::create_dir(&data).unwrap();
        std::fs::write(paths.projects_dir(), "in the way").unwrap();
        let failure = paths.ensure_folders(&LocalDisk).unwrap_err().failure;
        assert_eq!(
            (failure.kind, failure.origin),
            (DataFolderKind::Projects, DataFolderOrigin::Environment)
        );
        assert_eq!(failure.path, paths.projects_dir());

        std::fs::remove_file(paths.projects_dir()).unwrap();
        paths.ensure_folders(&LocalDisk).unwrap();
        assert!(
            paths
                .models_dir()
                .ends_with(Path::new(PORT_FOLDER).join("models"))
        );
        assert!(paths.projects_dir().is_dir() && paths.models_dir().is_dir());
    }

    #[test]
    fn opens_only_test_projects_and_stand_ins() {
        let root = tempfile::tempdir().unwrap();
        let text = |path: PathBuf| Some(path.to_string_lossy().into_owned());
        let paths = AppPaths::new(&LaunchEnvironment {
            data_dir: text(root.path().join("data")),
            app_data: text(root.path().join("settings")),
            ..LaunchEnvironment::default()
        })
        .unwrap();
        let data = paths.config_dir().to_path_buf();
        for (folder, allowed) in [
            (data.join("test-projects").join("one"), true),
            (paths.remote_project_shell("id"), true),
            (data.join("remote-projects"), false),
            (
                data.join("remote-projects").join("..").join("projects"),
                false,
            ),
            (data.join("projects"), false),
            (root.path().join("one"), false),
            (PathBuf::from("one"), false),
        ] {
            let checked = paths.check_project(&folder);
            assert_eq!(checked.is_ok(), allowed, "{}", folder.display());
            if let Ok(checked) = checked {
                assert_eq!(checked, folder);
            }
        }
    }

    #[test]
    fn refuses_the_daily_apps_folder() {
        let mut environment = LaunchEnvironment::of_this_process();
        environment.data_dir = None;
        environment.arguments = Vec::new();
        let live = platform_folder(&environment, "kangentic").folder;
        environment.data_dir = Some(live.to_string_lossy().into_owned());
        assert!(matches!(
            AppPaths::new(&environment),
            Err(RunRefused::LiveDataDir { .. })
        ));
    }
}
